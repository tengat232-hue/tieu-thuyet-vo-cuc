/**
 * Acceptance tests for M0-17a: the page cache on disk.
 * Written by the chief engineer (ADR-048). PROTECTED: a module branch must not change it.
 */
// @vitest-environment node
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const MB = 1024 * 1024;
const FOLDER = "build-1-noindex";

interface Entry {
  value: { kind: string; html?: string; rscData?: Buffer; headers?: Record<string, string>; segmentData?: Map<string, Buffer> };
  lastModified: number;
  cacheControl?: { revalidate: number | false; expire?: number };
}

interface Handler {
  get(key: string, ctx: object): Promise<Entry | null>;
  set(key: string, data: object | null, ctx: object): Promise<void>;
  revalidateTag(tags: string | string[], durations?: object): Promise<void>;
  resetRequestCache(): void;
}

type HandlerClass = new (options: object) => Handler;

function sizeOf(dir: string): number {
  if (!fs.existsSync(dir)) return 0;
  return fs
    .readdirSync(dir, { recursive: true, withFileTypes: true })
    .filter((f) => f.isFile())
    .reduce((sum, f) => sum + fs.statSync(path.join(f.parentPath, f.name)).size, 0);
}

describe("handler", () => {
  let work = "";
  let dir = "";
  let cwd: ReturnType<typeof vi.spyOn>;

  /** Loads the module again: what a restart of the process does. */
  async function start(build = "build-1", limitMb = 10, indexable?: string): Promise<() => Handler> {
    fs.mkdirSync(path.join(work, ".next"), { recursive: true });
    fs.writeFileSync(path.join(work, ".next/BUILD_ID"), build);
    vi.stubEnv("VOCUC_PAGE_CACHE_DIR", dir);
    vi.stubEnv("VOCUC_PAGE_CACHE_MB", String(limitMb));
    vi.stubEnv("VOCUC_PUBLIC_INDEXABLE", indexable);
    vi.resetModules();
    // A literal path, so the mutation tool knows that these tests cover the file.
    const loaded: unknown = await import("../../cache-handler.mjs");
    const CacheHandler = (loaded as { default: HandlerClass }).default;
    return () => new CacheHandler({ dev: false, flushToDisk: true, serverDistDir: path.join(work, ".next/server") });
  }

  const page = (html: string, tags = "latest", bytes = 0) => ({
    kind: "APP_PAGE",
    html,
    rscData: Buffer.alloc(bytes, 7),
    headers: { "x-next-cache-tags": tags },
    status: 200,
    segmentData: new Map([["/_tree", Buffer.from("cây")]]),
  });
  const PAGE = { kind: "APP_PAGE", isFallback: false };
  const saved = { ...PAGE, cacheControl: { revalidate: false } };

  beforeEach(() => {
    work = fs.mkdtempSync(path.join(os.tmpdir(), "vocuc-cache-"));
    dir = path.join(work, "pages");
    cwd = vi.spyOn(process, "cwd").mockReturnValue(work);
  });

  afterEach(() => {
    cwd.mockRestore();
    vi.unstubAllEnvs();
    vi.restoreAllMocks();
    fs.rmSync(work, { recursive: true, force: true });
  });

  it("keeps_buffers_and_maps", async () => {
    const cache = await start();
    const before = Date.now();
    await cache().set("/truyen/a", page("<p>ấ</p>", "latest", 10), {
      ...PAGE,
      cacheControl: { revalidate: 300, expire: 900 },
    });
    for (const read of [cache(), (await start())()]) {
      const entry = await read.get("/truyen/a", PAGE);
      expect(entry?.value.html).toBe("<p>ấ</p>");
      expect(Buffer.isBuffer(entry?.value.rscData)).toBe(true);
      expect(entry?.value.rscData?.equals(Buffer.alloc(10, 7))).toBe(true);
      expect(entry?.value.segmentData?.get("/_tree")?.toString()).toBe("cây");
      expect(Buffer.isBuffer(entry?.value.segmentData?.get("/_tree"))).toBe(true);
      expect(entry?.cacheControl).toEqual({ revalidate: 300, expire: 900 });
      expect(entry?.lastModified).toBeGreaterThanOrEqual(before - 5);
      expect(entry?.lastModified).toBeLessThanOrEqual(Date.now() + 5);
    }
    expect(await cache().get("/truyen/b", PAGE)).toBeNull();
  });

  it("set_replaces_and_null_removes", async () => {
    const cache = await start();
    await cache().set("/a", page("1", "latest", 1000), saved);
    const once = sizeOf(dir);
    await cache().set("/a", page("2", "latest", 1000), saved);
    expect((await cache().get("/a", PAGE))?.value.html).toBe("2");
    expect(sizeOf(dir), "the old copy is gone").toBe(once);
    await cache().set("/a", null, saved);
    expect(await cache().get("/a", PAGE)).toBeNull();
  });

  it("keys_cannot_leave_the_directory", async () => {
    const cache = await start();
    const keys = ["/../../outside", "/a/%2e%2e/b", `/${"x".repeat(2000)}`, "/a\u0000b", "/ấ"];
    for (const key of keys) await cache().set(key, page(key), saved);
    for (const key of keys) expect((await cache().get(key, PAGE))?.value.html).toBe(key);
    expect(fs.readdirSync(work).sort()).toEqual([".next", "pages"]);
  });

  it("revalidated_tag_hides_page_even_after_restart", async () => {
    let cache = await start();
    await cache().set("/one", page("one", "story:1,chapter:9"), saved);
    await cache().set("/two", page("two", "story:2,chapter:10"), saved);
    await sleep(5);
    await cache().revalidateTag(["home", "chapter:9"], { expire: 0 });
    for (let run = 0; run < 3; run++) {
      expect(await cache().get("/one", PAGE), `run ${run}`).toBeNull();
      expect((await cache().get("/two", PAGE))?.value.html, `run ${run}`).toBe("two");
      cache = await start();
    }
    await sleep(5);
    await cache().set("/one", page("one again", "story:1,chapter:9"), saved);
    expect((await cache().get("/one", PAGE))?.value.html).toBe("one again");
    await sleep(5);
    await cache().revalidateTag("story:2");
    expect(await cache().get("/two", PAGE), "a single tag as a string").toBeNull();
  });

  it("render_started_before_a_revalidation_is_not_fresh", async () => {
    const cache = await start();
    const old = page("old", "chapter:9");
    // What the request does before its render: nothing found, an old copy found, or no look at all.
    for (const [key, before] of [["/miss", "get"], ["/hit", "hit"], ["/none", "nothing"]] as const) {
      if (before === "hit") await cache().set(key, old, saved);
      const request = cache();
      if (before !== "nothing") expect((await request.get(key, PAGE))?.value.html).toBe(before === "hit" ? "old" : undefined);
      await sleep(5);
      await cache().revalidateTag("chapter:9");
      await sleep(5);
      await request.set(key, old, saved);
      expect(await cache().get(key, PAGE), before).toBeNull();
      const next = cache();
      await next.get(key, PAGE);
      await sleep(5);
      await next.set(key, page("new", "chapter:9"), saved);
      expect((await cache().get(key, PAGE))?.value.html, `${before}, rendered again`).toBe("new");
    }
  });

  it("overlapping_renders_never_make_an_old_page_fresh", async () => {
    const cache = await start();
    for (const last of ["old", "new"]) {
      const first = cache();
      expect(await first.get(last, PAGE)).toBeNull();
      await sleep(5);
      await cache().revalidateTag("chapter:9");
      await sleep(5);
      const second = cache(); // Next.js lets a prefetch render beside the first request
      expect(await second.get(last, PAGE)).toBeNull();
      if (last === "new") await first.set(last, page("old", "chapter:9"), saved);
      await second.set(last, page("new", "chapter:9"), saved);
      if (last === "old") await first.set(last, page("old", "chapter:9"), saved);
      const html = (await cache().get(last, PAGE))?.value.html;
      if (last === "new") expect(html).toBe("new");
      else expect(html, "a miss is fine, the old page is not").not.toBe("old");
    }
  });

  it("file_time_is_the_start_of_the_render", async () => {
    let cache = await start();
    const request = cache();
    await request.get("/slow", PAGE);
    await sleep(50);
    const revalidated = Date.now();
    await cache().revalidateTag("chapter:9");
    await sleep(50);
    await request.set("/slow", page("old", "chapter:9"), saved);
    const folder = path.join(dir, FOLDER);
    const [file, ...more] = fs.readdirSync(folder).filter((name) => name !== "tags.log");
    expect(more).toEqual([]);
    // At a restart, tags older than every file are forgotten. A file dated by its write would lose this one.
    expect(fs.statSync(path.join(folder, file ?? "")).mtimeMs).toBeLessThan(revalidated);
    cache = await start();
    expect(await cache().get("/slow", PAGE)).toBeNull();
  });

  it("first_call_after_a_restart_can_be_a_tag", async () => {
    let cache = await start();
    await cache().set("/one", page("one", "chapter:9"), saved);
    await sleep(5);
    cache = await start();
    await cache().revalidateTag("chapter:9"); // nothing has read the directory yet
    expect(await cache().get("/one", PAGE)).toBeNull();
    cache = await start();
    expect(await cache().get("/one", PAGE), "after another restart").toBeNull();
  });

  it("tags_are_saved_at_once_and_stay_few", async () => {
    let cache = await start();
    await cache().set("/one", page("one", "chapter:1"), saved);
    await sleep(5);
    const all = () => fs.readdirSync(path.join(dir, FOLDER)).map((name) => path.join(dir, FOLDER, name));
    const journal = () => all().filter((file) => fs.readFileSync(file).includes("chapter:") && !fs.readFileSync(file).includes("APP_PAGE"));
    void cache().revalidateTag("chapter:1");
    expect(journal().map((file) => fs.readFileSync(file, "utf8")).join(), "written before the first await").toContain("chapter:1");
    for (let i = 0; i < 500; i++) await cache().revalidateTag(["chapter:1", "latest"]);
    await cache().revalidateTag(`chapter:${"9".repeat(12)}`);
    const before = sizeOf(dir);
    cache = await start();
    expect(await cache().get("/one", PAGE)).toBeNull();
    expect(sizeOf(dir), "one line per tag after a restart").toBeLessThan(before / 5);
    await sleep(5);
    await cache().set("/one", null, saved);
    await cache().set("/two", page("two", "chapter:2"), saved);
    const later = Date.now() / 1000 + 3600; // as if /two had been written an hour after the tag
    for (const file of all()) fs.utimesSync(file, later, later);
    cache = await start();
    await cache().get("/two", PAGE);
    expect(journal().map((file) => fs.readFileSync(file, "utf8")).join(), "older than every entry").not.toContain("chapter:1");
    expect((await cache().get("/two", PAGE))?.value.html).toBe("two");
  });

  it("fetch_entries_use_context_tags", async () => {
    const cache = await start();
    const data = { kind: "FETCH", data: { headers: {}, body: "1", status: 200, url: "" }, revalidate: 60 };
    const set = { fetchCache: true, tags: ["story:7"] };
    const read = (tags: string[] = [], softTags: string[] = []) => cache().get("k", { kind: "FETCH", tags, softTags });
    await cache().set("k", data, set);
    expect((await read(["story:7"]))?.value).toMatchObject(data);
    await sleep(5);
    await cache().revalidateTag("soft");
    expect(await read([], ["soft"]), "tags given when reading count too").toBeNull();
    expect(await read()).not.toBeNull();
    await cache().revalidateTag("story:7");
    expect(await read(), "tags given when writing").toBeNull();
  });

  it("size_never_stays_above_limit", async () => {
    let cache = await start("build-1", 2);
    for (let i = 0; i < 120; i++) {
      await cache().set(`/made-up-${i}`, page("x", "latest", 50_000), saved);
      expect(sizeOf(dir)).toBeLessThanOrEqual(2 * MB);
    }
    expect(sizeOf(dir), "the space is used").toBeGreaterThan(1.8 * MB);
    expect(await cache().get("/made-up-0", PAGE)).toBeNull();
    expect(await cache().get("/made-up-119", PAGE)).not.toBeNull();
    cache = await start("build-1", 1);
    await cache().set("/after", page("x", "latest", 50_000), saved);
    expect(sizeOf(dir), "files from before the restart count").toBeLessThanOrEqual(MB);
    await cache().set("/huge", page("x", "latest", 3 * MB), saved);
    expect(sizeOf(dir)).toBeLessThanOrEqual(MB);
  });

  it("popular_pages_survive_a_scan", async () => {
    const cache = await start("build-1", 2);
    const popular = Array.from({ length: 10 }, (_, i) => `/popular-${i}`);
    for (const key of popular) await cache().set(key, page(key, "latest", 50_000), saved);
    for (const key of popular) await cache().get(key, PAGE);
    for (let i = 0; i < 500; i++) await cache().set(`/made-up-${i}`, page("x", "latest", 50_000), saved);
    for (const key of popular) expect((await cache().get(key, PAGE))?.value.html, key).toBe(key);
  });

  it("protected_pages_can_age_out", async () => {
    const cache = await start("build-1", 2);
    const visit = async (key: string) => {
      await cache().set(key, page(key, "latest", 50_000), saved);
      await cache().get(key, PAGE);
      await cache().get(key, PAGE);
    };
    for (let i = 0; i < 100; i++) await visit(`/hot-${i}`);
    expect(await cache().get("/hot-0", PAGE), "yesterday's favourites make room").toBeNull();
    expect(await cache().get("/hot-99", PAGE)).not.toBeNull();
    await cache().set("/new", page("new", "latest", 50_000), saved);
    await cache().set("/newer", page("newer", "latest", 50_000), saved);
    expect((await cache().get("/new", PAGE))?.value.html, "a fifth of the space stays open to new pages").toBe("new");
  });

  it("damaged_file_is_a_miss", async () => {
    const cache = await start();
    await cache().set("/a", page("a", "latest", 1000), saved);
    const files = fs.readdirSync(dir, { recursive: true, withFileTypes: true }).filter((f) => f.isFile());
    for (const f of files) fs.truncateSync(path.join(f.parentPath, f.name), 20);
    const again = await start();
    expect(await again().get("/a", PAGE)).toBeNull();
    expect(sizeOf(dir), "the damaged file is deleted").toBe(0);
    await again().set("/a", page("b"), saved);
    expect((await again().get("/a", PAGE))?.value.html).toBe("b");
  });

  it("restart_keeps_order_and_drops_temporary_files", async () => {
    const cache = await start("build-1", 2);
    const keys = Array.from({ length: 20 }, (_, i) => `/page-${i}`);
    const files: string[] = [];
    for (const key of keys) {
      const known = new Set([...files, "tags.log"]);
      await cache().set(key, page(key, "latest", 50_000), saved);
      const all = fs.readdirSync(path.join(dir, FOLDER)).filter((name) => !known.has(name));
      files.push(...all);
    }
    expect(files, "one file per entry").toHaveLength(20);
    // The names are hashes, so only the file times can tell the order: here the last page is the oldest.
    files.forEach((name, i) => fs.utimesSync(path.join(dir, FOLDER, name), 2_000_000_000 - i, 2_000_000_000 - i));
    fs.writeFileSync(path.join(dir, FOLDER, "crashed.tmp"), Buffer.alloc(100_000));
    fs.utimesSync(path.join(dir, FOLDER, "crashed.tmp"), 2_000_000_001, 2_000_000_001);
    const again = await start("build-1", 2);
    for (let i = 0; i < 25; i++) await again().set(`/new-${i}`, page("x", "latest", 50_000), saved);
    expect(fs.existsSync(path.join(dir, FOLDER, "crashed.tmp"))).toBe(false);
    expect(await again().get("/page-19", PAGE), "the oldest file went first").toBeNull();
    expect(await again().get("/page-0", PAGE), "the newest file stayed").not.toBeNull();
  });

  it("old_builds_are_deleted", async () => {
    const old = await start("build-1");
    await old().set("/a", page("old"), saved);
    const cache = await start("build-2");
    expect(await cache().get("/a", PAGE)).toBeNull();
    await cache().set("/b", page("new"), saved);
    expect(fs.readdirSync(dir)).toEqual(["build-2-noindex"]);
  });

  it("indexable_setting_has_its_own_pages", async () => {
    const hidden = await start();
    await hidden().set("/a", page("noindex"), saved);
    for (const other of ["false", "", "TRUE", "1"]) {
      const same = await start("build-1", 10, other);
      expect((await same().get("/a", PAGE))?.value.html, `only "true" means indexable, not "${other}"`).toBe("noindex");
    }
    const open = await start("build-1", 10, "true");
    expect(await open().get("/a", PAGE)).toBeNull();
    await open().set("/a", page("index"), saved);
    expect(fs.readdirSync(dir)).toEqual(["build-1-index"]);
    const again = await start();
    expect(await again().get("/a", PAGE)).toBeNull();
  });

  it("failed_write_never_breaks_a_page", async () => {
    const logged = [vi.spyOn(console, "warn"), vi.spyOn(console, "error"), vi.spyOn(console, "log")].map((s) =>
      s.mockImplementation(() => {}),
    );
    fs.writeFileSync(dir, "a file where the directory should be");
    const cache = await start();
    for (let i = 0; i < 50; i++) await expect(cache().set(`/a-${i}`, page("a"), saved)).resolves.toBeUndefined();
    await expect(cache().get("/a-1", PAGE)).resolves.toBeNull();
    await expect(cache().revalidateTag("latest")).resolves.toBeUndefined();
    expect(logged.reduce((sum, s) => sum + s.mock.calls.length, 0), "once per minute, not per page").toBe(1);
  });

  it("concurrent_writes_leave_one_entry", async () => {
    const cache = await start();
    await Promise.all(Array.from({ length: 30 }, (_, i) => cache().set("/a", page(`v${i}`, "latest", 20_000), saved)));
    expect((await cache().get("/a", PAGE))?.value.html).toMatch(/^v\d+$/);
    expect(sizeOf(dir), "no temporary file is left").toBeLessThan(40_000);
  });
});
