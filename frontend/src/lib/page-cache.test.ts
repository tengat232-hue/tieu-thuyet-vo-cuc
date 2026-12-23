/** Tests of M0-17a beside the acceptance pack: damage, full disks, clocks that jump, and the limit. */
// @vitest-environment node
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

interface Handler {
  get(key: string, ctx?: object): Promise<{ value: { html: string }; lastModified: number } | null>;
  set(key: string, data: object | null, ctx?: object): Promise<void>;
  revalidateTag(tags: string | string[], durations?: object): Promise<void>;
  resetRequestCache(): void;
}
type HandlerClass = new (options?: object) => Handler;

const MB = 1024 * 1024;
const HOUR = 3_600_000;
const FOLDER = "build-1-noindex";

let work = "";
let root = "";
let folder = "";
let journal = "";
let warn: ReturnType<typeof vi.spyOn>;

/** Loads the module again: what a restart of the process does. */
async function start(env: Record<string, string | undefined> = {}, options: object = { dev: false }) {
  vi.stubEnv("VOCUC_PAGE_CACHE_DIR", root);
  vi.stubEnv("VOCUC_PAGE_CACHE_MB", "10");
  vi.stubEnv("VOCUC_PUBLIC_INDEXABLE", undefined);
  for (const [name, value] of Object.entries(env)) vi.stubEnv(name, value);
  vi.resetModules();
  const loaded: unknown = await import("../../cache-handler.mjs");
  const CacheHandler = (loaded as { default: HandlerClass }).default;
  return () => new CacheHandler(options);
}

const page = (html: string, tags = "latest", bytes = 0) => ({
  kind: "APP_PAGE",
  html,
  rscData: Buffer.alloc(bytes, 7),
  headers: { "x-next-cache-tags": tags },
});

function filesIn(dir: string): string[] {
  return fs
    .readdirSync(dir, { recursive: true, withFileTypes: true })
    .filter((f) => f.isFile())
    .map((f) => path.join(f.parentPath, f.name));
}
const sizeOf = (dir: string) => filesIn(dir).reduce((sum, file) => sum + fs.statSync(file).size, 0);
const entries = () => fs.readdirSync(folder).filter((name) => name !== "tags.log");
const fail = (code: string) => Object.assign(new Error(`${code}: secret text`), { code });

/** Moves the clock of the handler; the time of day in the file system does not change. */
function shiftClock(ms: number) {
  const real = performance.now.bind(performance);
  return vi.spyOn(performance, "now").mockImplementation(() => real() + ms);
}

beforeEach(() => {
  work = fs.mkdtempSync(path.join(os.tmpdir(), "vocuc-page-cache-"));
  root = path.join(work, "pages");
  folder = path.join(root, FOLDER);
  journal = path.join(folder, "tags.log");
  fs.mkdirSync(path.join(work, ".next"));
  fs.writeFileSync(path.join(work, ".next/BUILD_ID"), "build-1\n");
  vi.spyOn(process, "cwd").mockReturnValue(work);
  warn = vi.spyOn(console, "warn").mockImplementation(() => {});
});

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllEnvs();
  fs.rmSync(work, { recursive: true, force: true });
});

describe("when the cache is used", () => {
  it("is off during a build and in development", async () => {
    for (const [env, options] of [
      [{ NEXT_PHASE: "phase-production-build" }, { dev: false }],
      [{ NEXT_PHASE: undefined }, { dev: true }],
    ] as const) {
      const cache = await start(env, options);
      await cache().set("/a", page("a"));
      await cache().revalidateTag("latest");
      expect(await cache().get("/a")).toBeNull();
      expect(fs.existsSync(root)).toBe(false);
    }
    const cache = await start({ NEXT_PHASE: "phase-production-server" });
    await cache().set("/a", page("a"));
    expect(await cache().get("/a")).not.toBeNull();
    expect(cache().resetRequestCache()).toBeUndefined();
  });

  it("uses .next/cache/pages when no directory is named", async () => {
    for (const none of [undefined, ""]) {
      const cache = await start({ VOCUC_PAGE_CACHE_DIR: none });
      await cache().set("/a", page("a"));
      expect(fs.readdirSync(path.join(work, ".next/cache/pages"))).toEqual([FOLDER]);
    }
  });

  it("reads the limit, and uses the default for nonsense", async () => {
    for (const [value, stored] of [["0", false], ["1", false], ["4", true], [undefined, true], ["", true], ["much", true], ["-1", true]] as const) {
      const cache = await start({ VOCUC_PAGE_CACHE_MB: value });
      await cache().set("/a", page("a", "latest", 3 * MB));
      expect((await cache().get("/a")) !== null, String(value)).toBe(stored);
    }
  });

  it("does without a cache when there is no build id", async () => {
    fs.rmSync(path.join(work, ".next/BUILD_ID"));
    const cache = await start();
    await cache().set("/a", page("a"));
    expect(await cache().get("/a")).toBeNull();
    expect(fs.existsSync(root)).toBe(false);
    expect(warn).toHaveBeenCalledTimes(1);
    expect(warn.mock.calls[0]?.[0]).toMatch(/ENOENT.*rendered again/);
  });
});

describe("in doubt, a page is missing", () => {
  it("one changed byte hides the page and deletes the file", async () => {
    let cache = await start();
    await cache().set("/a", page("a".repeat(100)));
    await cache().set("/b", page("b"));
    const damaged = filesIn(folder).find((file) => fs.readFileSync(file).includes("aaaa")) ?? "";
    const bytes = fs.readFileSync(damaged);
    bytes[bytes.indexOf("aaaa")] = 98;
    fs.writeFileSync(damaged, bytes);
    cache = await start();
    expect(await cache().get("/a")).toBeNull();
    expect(fs.existsSync(damaged)).toBe(false);
    expect((await cache().get("/b"))?.value.html).toBe("b");
  });

  it("without a usable journal, no page is trusted", async () => {
    const damage: Array<[string, () => void]> = [
      ["deleted", () => fs.rmSync(journal)],
      ["cut off", () => fs.truncateSync(journal, fs.statSync(journal).size - 1)],
      ["zeros after a power cut", () => fs.appendFileSync(journal, Buffer.alloc(20))],
      ["not JSON", () => fs.appendFileSync(journal, "x\n")],
      ["no time", () => fs.appendFileSync(journal, '["x"]\n')],
      ["no list", () => fs.appendFileSync(journal, "{}\n")],
      ["time zero", () => fs.appendFileSync(journal, '[0,"x"]\n')],
    ];
    for (const [why, harm] of damage) {
      let cache = await start();
      await cache().revalidateTag("chapter:1");
      await sleep(2);
      await cache().set("/a", page("a"));
      cache = await start();
      expect(await cache().get("/a"), `${why}: fine before`).not.toBeNull();
      harm();
      cache = await start();
      expect(await cache().get("/a"), why).toBeNull();
      expect(entries(), why).toEqual([]);
      expect(String(warn.mock.lastCall?.[0]), why).toContain("deleted");
      await cache().set("/a", page("a"));
      cache = await start();
      expect(await cache().get("/a"), `${why}: works again`).not.toBeNull();
    }
  });

  it("a journal deleted while the server runs is written again with every tag", async () => {
    let cache = await start();
    await cache().set("/a", page("a", "chapter:1"));
    await cache().set("/b", page("b", "chapter:2"));
    await sleep(2);
    await cache().revalidateTag("chapter:1");
    fs.rmSync(journal);
    await cache().revalidateTag("chapter:3");
    const text = fs.readFileSync(journal, "utf8");
    expect(text).toContain('"chapter:1"');
    expect(text).toContain('"chapter:3"');
    cache = await start();
    expect(await cache().get("/a")).toBeNull();
    expect(await cache().get("/b")).not.toBeNull();
  });

  it("a journal that cannot be written is removed, and written again as soon as possible", async () => {
    let cache = await start();
    await cache().set("/a", page("a", "chapter:1"));
    await sleep(2);
    vi.spyOn(fs, "appendFileSync").mockImplementationOnce(() => {
      throw fail("ENOSPC");
    });
    const write = vi.spyOn(fs, "writeFileSync").mockImplementation(() => {
      throw fail("ENOSPC");
    });
    await cache().revalidateTag("chapter:1");
    expect(fs.existsSync(journal)).toBe(false);
    expect(warn).toHaveBeenCalledTimes(1);
    write.mockRestore();
    // A crash now: the tag is on no disk, so the pages of this run are worth nothing.
    cache = await start();
    expect(await cache().get("/a")).toBeNull();

    await cache().set("/a", page("a", "chapter:1"));
    await sleep(2);
    // The file cannot even be deleted: it is incomplete, and a later line must not hide that.
    vi.spyOn(fs, "appendFileSync").mockImplementationOnce(() => {
      throw fail("EROFS");
    });
    const readOnly = [vi.spyOn(fs, "writeFileSync"), vi.spyOn(fs, "rmSync")].map((spy) =>
      spy.mockImplementation(() => {
        throw fail("EROFS");
      }),
    );
    await cache().revalidateTag("chapter:1");
    readOnly.forEach((spy) => spy.mockRestore());
    expect(fs.readFileSync(journal, "utf8")).not.toContain("chapter:1");
    await cache().revalidateTag("chapter:2");
    expect(fs.readFileSync(journal, "utf8")).toContain('"chapter:1"');
    cache = await start();
    expect(await cache().get("/a")).toBeNull();
  });

  it("the next stored page also repairs the journal", async () => {
    let cache = await start();
    await cache().set("/a", page("a"));
    fs.rmSync(journal);
    const write = vi.spyOn(fs, "writeFileSync").mockImplementation(() => {
      throw fail("ENOSPC");
    });
    await cache().revalidateTag("chapter:1");
    write.mockRestore();
    expect(fs.existsSync(journal)).toBe(false);
    await cache().set("/b", page("b"));
    expect(fs.readFileSync(journal, "utf8")).toContain('"chapter:1"');
    cache = await start();
    expect(await cache().get("/a")).not.toBeNull();
    expect(await cache().get("/b")).not.toBeNull();
  });

  it("a file with a wrong time cannot bring back a page whose tag is forgotten", async () => {
    let cache = await start();
    await cache().set("/a", page("a", "chapter:1"));
    await cache().set("/b", page("b", "chapter:2"));
    await sleep(2);
    await cache().revalidateTag("chapter:1");
    // A volume copied without its file times.
    const later = Date.now() / 1000 + 3600;
    for (const name of entries()) fs.utimesSync(path.join(folder, name), later, later);
    cache = await start();
    expect(await cache().get("/b"), "older than the forgotten tag, so in doubt").toBeNull();
    const lines = fs.readFileSync(journal, "utf8");
    expect(lines).not.toContain("chapter:1");
    expect(lines).toMatch(/^\[\d+\]\n$/);
    cache = await start();
    expect(await cache().get("/a")).toBeNull();
    await cache().set("/a", page("new", "chapter:1"));
    expect(await cache().get("/a")).not.toBeNull();
  });

  it("tags stay in the journal while a page from before them, or just after them, exists", async () => {
    let cache = await start();
    await cache().revalidateTag("chapter:1");
    await cache().set("/a", page("a"));
    const seconds = (ms: number) => (Date.now() + ms) / 1000;
    const [name = ""] = entries();
    fs.utimesSync(path.join(folder, name), seconds(3000), seconds(3000));
    cache = await start();
    await cache().get("/a");
    expect(fs.readFileSync(journal, "utf8")).toContain("chapter:1");
    fs.utimesSync(path.join(folder, name), seconds(9000), seconds(9000));
    cache = await start();
    await cache().get("/a");
    expect(fs.readFileSync(journal, "utf8")).not.toContain("chapter:1");
  });

  it("a page from the future is missing, also after the clock has passed it", async () => {
    let cache = await start();
    const clock = shiftClock(HOUR);
    await cache().set("/read", page("read", "chapter:1"));
    await cache().set("/unread", page("unread", "chapter:1"));
    await cache().get("/unread"); // in the protected segment
    await cache().set("/scan", page("scan", "chapter:1"));
    clock.mockRestore();
    cache = await start();
    expect(await cache().get("/read")).toBeNull();
    await cache().set("/now", page("now", "chapter:2"));
    await sleep(2);
    await cache().revalidateTag("chapter:1");
    shiftClock(2 * HOUR);
    expect(await cache().get("/unread")).toBeNull();
    expect(await cache().get("/scan")).toBeNull();
    expect(await cache().get("/now"), "a page with a sane time stays").not.toBeNull();
  });

  it("one page from the future is enough, and a tag from the future harms no new page", async () => {
    let cache = await start();
    const clock = shiftClock(HOUR);
    await cache().set("/only", page("only", "chapter:1"));
    await cache().revalidateTag("chapter:2");
    clock.mockRestore();
    cache = await start();
    await cache().revalidateTag("chapter:1");
    expect(entries()).toEqual([]);
    cache = await start(); // no pages, so nothing depends on the forgotten tags
    await cache().set("/new", page("new", "chapter:1"));
    await cache().set("/new", page("new", "chapter:2"));
    expect(await cache().get("/new")).not.toBeNull();
  });

  it("a tag revalidated while the file is read counts", async () => {
    const cache = await start();
    await cache().set("/a", page("a", "chapter:1"));
    await sleep(2);
    const reading = cache().get("/a");
    void cache().revalidateTag("chapter:1");
    expect(await reading).toBeNull();
  });

  it("a revalidation in the same millisecond counts", async () => {
    const cache = await start();
    vi.spyOn(performance, "now").mockReturnValue(1000);
    await cache().set("/a", page("a", "chapter:1"));
    expect(await cache().get("/a")).not.toBeNull();
    await cache().revalidateTag("chapter:1");
    expect(await cache().get("/a")).toBeNull();
  });

  it("the tags of both the page and the request count", async () => {
    const cache = await start();
    await cache().set("/a", { ...page("a"), headers: undefined }, { tags: ["set"] });
    await sleep(2);
    await cache().revalidateTag("read");
    expect(await cache().get("/a", { tags: ["read"] })).toBeNull();
    expect(await cache().get("/a", { softTags: ["read"] })).toBeNull();
    expect(await cache().get("/a", { tags: ["other"], softTags: ["other"] })).not.toBeNull();
    await cache().revalidateTag("set");
    expect(await cache().get("/a")).toBeNull();
    expect(entries(), "a page that can never be shown again is deleted").toEqual([]);
  });

  it("a page read while a new version arrives does not remove the new version", async () => {
    const cache = await start();
    await cache().set("/a", page("old", "chapter:1"));
    await sleep(2);
    await cache().revalidateTag("chapter:1");
    await sleep(2);
    const read = fs.promises.readFile.bind(fs.promises);
    vi.spyOn(fs.promises, "readFile").mockImplementationOnce(async (...args) => {
      const old = await read(...(args as Parameters<typeof read>));
      await cache().set("/a", page("new", "chapter:1"));
      return old;
    });
    expect(await cache().get("/a")).toBeNull();
    expect((await cache().get("/a"))?.value.html).toBe("new");
  });
});

describe("an entry", () => {
  it("keeps its text, and needs one byte for a plain letter and three for a Vietnamese one", async () => {
    const cache = await start();
    const html = "Tiểu thuyết ".repeat(5000); // 12 letters, 2 of them with three bytes
    await cache().set("/a", page(html));
    await cache().set("/empty", page(""));
    expect((await cache().get("/a"))?.value.html).toBe(html);
    expect((await cache().get("/empty"))?.value.html).toBe("");
    expect(sizeOf(folder)).toBeLessThan(5000 * 16 + 1000);
  });
});

describe("the folder", () => {
  it("only folders of this cache are deleted, and an interrupted deletion is finished", async () => {
    fs.mkdirSync(path.join(root, "lost+found"), { recursive: true });
    fs.mkdirSync(path.join(root, "my-index-backup"));
    fs.writeFileSync(path.join(root, "lost+found/file"), "x");
    for (const old of ["build-0-index", "build-0-noindex", `${FOLDER}/build-9-index.1.old`]) {
      fs.mkdirSync(path.join(root, old), { recursive: true });
      fs.writeFileSync(path.join(root, old, "tags.log"), "");
    }
    const cache = await start();
    const waited = vi.spyOn(fs, "rmSync");
    expect(await cache().get("/a")).toBeNull();
    expect(fs.readdirSync(root).sort(), "at once").toEqual([FOLDER, "lost+found", "my-index-backup"]);
    expect(waited, "no request waits for the deletion").not.toHaveBeenCalled();
    await vi.waitFor(() => expect(fs.readdirSync(folder)).toEqual(["tags.log"]));
    expect(fs.readdirSync(path.join(root, "lost+found"))).toEqual(["file"]);
    expect(warn).not.toHaveBeenCalled();
  });

  it("things that do not belong there are deleted, and cost no page", async () => {
    let cache = await start();
    await cache().set("/a", page("a"));
    fs.mkdirSync(path.join(folder, "directory/deep"), { recursive: true });
    for (const name of [`x${"a".repeat(64)}`, `${"a".repeat(64)}x`, "note.txt"]) fs.writeFileSync(path.join(folder, name), "x");
    cache = await start();
    expect((await cache().get("/a"))?.value.html).toBe("a");
    expect(entries()).toHaveLength(1);
  });

  it("is not used while an older folder cannot be moved away", async () => {
    fs.mkdirSync(path.join(root, "build-1-index"), { recursive: true });
    const cache = await start();
    const rename = fs.renameSync.bind(fs);
    const spy = vi.spyOn(fs, "renameSync").mockImplementation((from, to) => {
      if (String(from).endsWith("build-1-index")) throw fail("EACCES");
      rename(from, to);
    });
    await cache().set("/a", page("a"));
    expect(await cache().get("/a")).toBeNull();
    spy.mockRestore();
    shiftClock(61_000);
    await cache().set("/a", page("a"));
    expect(await cache().get("/a"), "tried again after a minute").not.toBeNull();
    expect(fs.readdirSync(root)).toEqual([FOLDER]);
    // Only once: with two servers during a deployment, the old one must not come back and delete.
    fs.mkdirSync(path.join(root, "build-2-noindex"));
    fs.rmSync(folder, { recursive: true });
    await cache().revalidateTag("latest");
    await cache().set("/b", page("b"));
    expect(fs.readdirSync(root).sort()).toEqual([FOLDER, "build-2-noindex"]);
  });

  it("a revalidation while the folder cannot be used is not forgotten", async () => {
    let cache = await start();
    await cache().set("/a", page("a", "chapter:1"));
    await cache().set("/b", page("b", "chapter:2"));
    await sleep(2);
    fs.renameSync(root, `${root}-away`);
    fs.writeFileSync(root, "no volume yet");
    cache = await start();
    await cache().revalidateTag("chapter:1");
    fs.rmSync(root);
    fs.renameSync(`${root}-away`, root);
    expect(await cache().get("/b"), "not tried again at once").toBeNull();
    shiftClock(61_000);
    expect(await cache().get("/a")).toBeNull();
    expect((await cache().get("/b"))?.value.html).toBe("b");
    expect(fs.readFileSync(journal, "utf8")).toContain('"chapter:1"');
  });

  it("may be deleted while the server runs", async () => {
    let cache = await start();
    await cache().set("/a", page("a"));
    await cache().revalidateTag("chapter:1");
    fs.rmSync(root, { recursive: true });
    expect(await cache().get("/a")).toBeNull();
    await cache().set("/a", page("a"));
    await cache().set("/a", page("a"));
    expect((await cache().get("/a"))?.value.html).toBe("a");
    expect(fs.readFileSync(journal, "utf8"), "renders may still run that began before the tag").toContain("chapter:1");
    cache = await start();
    expect((await cache().get("/a"))?.value.html).toBe("a");
  });

  it("is written again from nothing when the disk was full at the start", async () => {
    let cache = await start();
    await cache().set("/a", page("a"));
    const real = fs.writeFileSync.bind(fs);
    vi.spyOn(fs, "writeFileSync").mockImplementation((file, ...rest) => {
      if (entries().some((name) => !name.endsWith(".tmp"))) throw fail("ENOSPC");
      real(file, ...rest);
    });
    cache = await start();
    expect(await cache().get("/a")).toBeNull();
    await cache().set("/b", page("b"));
    expect(await cache().get("/b")).not.toBeNull();
  });
});

describe("failures", () => {
  it("a full disk leaves neither the old version nor half a new one", async () => {
    const cache = await start();
    await cache().set("/a", page("old"));
    for (const step of ["writeFile", "utimes"] as const) {
      vi.spyOn(fs.promises, step).mockRejectedValueOnce(fail("ENOSPC"));
      await cache().set("/a", page("new"));
      expect(await cache().get("/a"), step).toBeNull();
      expect(entries(), step).toEqual([]);
      await cache().set("/a", page("old"));
      expect(await cache().get("/a"), step).not.toBeNull();
    }
    expect(warn).toHaveBeenCalledTimes(1);
    expect(warn.mock.calls[0]?.[0]).toContain("ENOSPC");
    shiftClock(61_000);
    vi.spyOn(fs.promises, "writeFile").mockRejectedValueOnce(fail("EIO"));
    await cache().set("/a", page("new"));
    expect(warn, "once a minute").toHaveBeenCalledTimes(2);
  });

  it("a value that cannot be saved replaces nothing by the old version, and the log does not quote it", async () => {
    const cache = await start();
    await cache().set("/a", page("old"));
    await cache().set("/a", { ...page("new"), extra: () => "secret text" });
    expect(await cache().get("/a")).toBeNull();
    expect(warn).toHaveBeenCalledTimes(1);
    expect(warn.mock.calls.flat().join()).not.toContain("secret");
  });

  it("a file that cannot be deleted breaks nothing", async () => {
    const cache = await start();
    await cache().set("/a", page("a"));
    vi.spyOn(fs, "rmSync").mockImplementationOnce(() => {
      throw fail("EACCES");
    });
    await cache().set("/a", null);
    expect(await cache().get("/a")).toBeNull();
    expect(warn).toHaveBeenCalledTimes(1);
  });

  it("every revalidation is flushed to the disk, also one during a flush", async () => {
    const cache = await start();
    const written = vi.spyOn(fs, "writeFileSync");
    await cache().get("/a");
    expect(written.mock.calls.map((call) => call[2]), "the journal of the start").toEqual([{ flush: true }]);
    await cache().set("/a", page("a"));
    expect(written, "a page does not write the journal again").toHaveBeenCalledTimes(1);
    let opened = 0;
    let closed = 0;
    const synced: string[] = [];
    const open = fs.promises.open.bind(fs.promises);
    const spy = vi.spyOn(fs.promises, "open").mockImplementation(async (...args) => {
      const file = await open(...args);
      opened++;
      const [sync, close] = [file.sync.bind(file), file.close.bind(file)];
      file.close = async () => {
        await close();
        closed++;
      };
      file.sync = async () => {
        synced.push(fs.readFileSync(journal, "utf8"));
        await sleep(20);
        await sync();
      };
      return file;
    });
    await cache().revalidateTag("chapter:1");
    await vi.waitFor(() => expect(synced.join()).toContain("chapter:1"));
    await cache().revalidateTag("chapter:2");
    await vi.waitFor(() => expect(synced.join()).toContain("chapter:2"));
    spy.mockRejectedValueOnce(fail("EIO"));
    await cache().revalidateTag("chapter:3");
    await sleep(5);
    await cache().revalidateTag("chapter:4");
    await vi.waitFor(() => expect(synced.join()).toContain("chapter:4"));
    for (let i = 0; i < 50; i++) void cache().revalidateTag(`burst:${i}`);
    const before = spy.mock.calls.length;
    await vi.waitFor(() => expect(synced.join()).toContain("burst:49"));
    expect(spy.mock.calls.length - before, "one flush for many lines").toBeLessThan(5);
    await vi.waitFor(() => expect(closed).toBe(opened));
  });
});

describe("the limit", () => {
  const limited = (mb = "2") => start({ VOCUC_PAGE_CACHE_MB: mb });
  const scan = async (cache: () => Handler, count = 100) => {
    for (let i = 0; i < count; i++) await cache().set(`/made-up-${i}`, page("x", "latest", 50_000));
  };

  it("holds while many pages are written at the same time", async () => {
    const cache = await limited();
    const sizes: number[] = [];
    const utimes = fs.promises.utimes.bind(fs.promises);
    vi.spyOn(fs.promises, "utimes").mockImplementation(async (...args) => {
      sizes.push(sizeOf(folder));
      await utimes(...args);
    });
    await Promise.all(Array.from({ length: 100 }, (_, i) => cache().set(`/${i}`, page("x", "latest", 50_000))));
    await scan(cache, 50);
    expect(Math.max(...sizes)).toBeLessThanOrEqual(2 * MB);
    expect(sizeOf(folder)).toBeGreaterThan(1.8 * MB);
  });

  it("counts the journal", async () => {
    const cache = await limited("1");
    await scan(cache, 30);
    for (let i = 0; i < 100; i++) await cache().revalidateTag(`tag:${"x".repeat(3000)}`);
    await cache().set("/a", page("a"));
    expect(sizeOf(folder)).toBeLessThanOrEqual(MB);
    expect(await cache().get("/a"), "the page just written is not the one removed").not.toBeNull();
    // A journal that grows during a write counts too.
    const utimes = fs.promises.utimes.bind(fs.promises);
    vi.spyOn(fs.promises, "utimes").mockImplementationOnce(async (...args) => {
      await cache().revalidateTag("y".repeat(200_000));
      await utimes(...args);
    });
    await cache().set("/b", page("b"));
    expect(sizeOf(folder)).toBeLessThanOrEqual(MB);
    // More journal than limit: nothing is stored, and nothing breaks.
    vi.spyOn(fs.promises, "utimes").mockImplementationOnce(async (...args) => {
      await cache().revalidateTag("z".repeat(MB));
      await utimes(...args);
    });
    await expect(cache().set("/c", page("c"))).resolves.toBeUndefined();
    expect(entries()).toEqual([]);
    await cache().set("/b", page("b"));
    expect(entries().length).toBeLessThanOrEqual(30);
    expect(await cache().get("/b")).toBeNull();
  });

  it("a lower limit after a restart removes the oldest pages, in steps", async () => {
    let cache = await start();
    for (let i = 0; i < 250; i++) await cache().set(`/${i}`, page("x", "latest", 5_000));
    for (const [i, name] of entries().entries()) fs.utimesSync(path.join(folder, name), 1000 + i, 1000 + i);
    cache = await limited("0.1");
    const steps = new Set<number>();
    const watch = setInterval(() => steps.add(entries().length), 0);
    await cache().set("/new", page("new", "latest", 5_000));
    clearInterval(watch);
    expect([...steps].some((left) => left > 30 && left < 250), "other requests had their turn").toBe(true);
    expect(sizeOf(folder)).toBeLessThanOrEqual(0.1 * MB);
    expect(sizeOf(folder)).toBeGreaterThan(0.09 * MB);
    expect((await cache().get("/new"))?.value.html).toBe("new");
  });

  it("a page too large to store also removes its old version", async () => {
    const cache = await limited("1");
    await cache().set("/a", page("old"));
    await cache().set("/b", page("b"));
    await cache().set("/a", page("new", "latest", 2 * MB));
    expect(await cache().get("/a")).toBeNull();
    expect(await cache().get("/b"), "nothing else is thrown out for it").not.toBeNull();
  });

  it("a new version of a popular page stays popular", async () => {
    const cache = await limited();
    await cache().set("/popular", page("1", "latest", 50_000));
    await cache().get("/popular");
    await cache().set("/popular", page("2", "latest", 60_000));
    await scan(cache);
    expect((await cache().get("/popular"))?.value.html).toBe("2");
  });

  it("a page nobody asked for again is not popular, and neither is a new version of it", async () => {
    const cache = await limited();
    await cache().set("/once", page("1", "latest", 50_000));
    await cache().set("/once", page("2", "latest", 50_000));
    await scan(cache);
    expect(await cache().get("/once")).toBeNull();
  });

  it("among popular pages, the one used last stays longest", async () => {
    const cache = await limited();
    const visit = async (key: string) => {
      await cache().set(key, page(key, "latest", 100_000));
      await cache().get(key);
    };
    for (let i = 0; i < 16; i++) await visit(`/${i}`); // 80% of the limit
    for (let i = 0; i < 5; i++) await cache().get("/0");
    for (let i = 16; i < 31; i++) await visit(`/${i}`);
    await scan(cache);
    expect(await cache().get("/0"), "used again").not.toBeNull();
    expect(await cache().get("/1"), "not used again").toBeNull();
    expect(await cache().get("/30")).not.toBeNull();
  });

  it("a removed popular page leaves its room to others", async () => {
    const cache = await limited();
    for (let round = 0; round < 40; round++) {
      await cache().set(`/gone-${round}`, page("a", "latest", 100_000));
      await cache().get(`/gone-${round}`);
      await cache().set(`/gone-${round}`, null);
    }
    for (let i = 0; i < 15; i++) {
      await cache().set(`/${i}`, page("x", "latest", 100_000));
      await cache().get(`/${i}`);
    }
    await scan(cache);
    for (let i = 0; i < 15; i++) expect(await cache().get(`/${i}`), String(i)).not.toBeNull();
    expect(sizeOf(folder)).toBeLessThanOrEqual(2 * MB);
  });

  it("a page larger than the share of popular pages works", async () => {
    const cache = await limited("1");
    await cache().set("/a", page("a", "latest", 0.9 * MB));
    for (let i = 0; i < 3; i++) expect((await cache().get("/a"))?.value.html).toBe("a");
    await cache().set("/b", page("b", "latest", 0.9 * MB));
    expect(await cache().get("/a")).toBeNull();
    expect(await cache().get("/b")).not.toBeNull();
  });

  it("popular pages go last, and a page evicted while it is read is still served", async () => {
    const cache = await limited("1");
    await cache().set("/popular", page("p", "latest", 300_000));
    await cache().get("/popular");
    const read = fs.promises.readFile.bind(fs.promises);
    vi.spyOn(fs.promises, "readFile").mockImplementationOnce(async (...args) => {
      const file = await read(...(args as Parameters<typeof read>));
      await cache().set("/large", page("x", "latest", 0.9 * MB));
      return file;
    });
    expect((await cache().get("/popular"))?.value.html).toBe("p");
    expect(await cache().get("/popular")).toBeNull();
    expect(entries()).toHaveLength(1);
    expect(sizeOf(folder)).toBeLessThanOrEqual(MB);
  });
});
