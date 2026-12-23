/**
 * Acceptance tests for M0-17a in the real standalone server, with a read-only build.
 * Written by the chief engineer (ADR-048). PROTECTED: a module branch must not change it.
 * Needs `pnpm build` first; that is why these tests are not part of `pnpm test`.
 */
import { type ChildProcess, spawn } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import type { AddressInfo } from "node:net";
import os from "node:os";
import path from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { afterAll, afterEach, beforeAll, describe, expect, it } from "vitest";

const frontend = process.cwd();
const MB = 1024 * 1024;

function sizeOf(dir: string): number {
  if (!fs.existsSync(dir)) return 0;
  return fs
    .readdirSync(dir, { recursive: true, withFileTypes: true })
    .filter((f) => f.isFile())
    .reduce((sum, f) => sum + fs.statSync(path.join(f.parentPath, f.name)).size, 0);
}

describe("server", () => {
  const SECRET = "pack-secret";
  const STORY_ID = "0190b5a0-0000-7000-8000-00000000000c";
  const story = (slug: string) => ({
    id: STORY_ID,
    slug,
    title: `Truyện ${slug}`,
    synopsis: "Tóm tắt.",
    author: { userId: STORY_ID, penName: "Mộng Sinh" },
    progress: "ongoing",
    publishedChapterCount: 1,
    wordCount: 10,
    lastChapterAt: "2026-12-20T10:00:00Z",
    chapters: [{ number: 1, title: "Mở đầu", publishedAt: "2026-12-20T10:00:00Z" }],
  });
  const calls = new Map<string, number>();
  let hold: Promise<void> = Promise.resolve(); // the API answers after this
  let api: http.Server;
  let apiPort = 0;
  let app = "";
  let web: ChildProcess | undefined;
  let port = 0;
  let log = "";
  const pages = () => path.join(app, ".next/cache/pages");

  const chmod = (target: string, mode: "a-w" | "u+w") =>
    new Promise<void>((resolve, reject) => {
      spawn("chmod", ["-R", mode, target]).on("exit", (code) => (code === 0 ? resolve() : reject(new Error("chmod"))));
    });

  async function start(env: Record<string, string> = {}): Promise<void> {
    port = await new Promise<number>((resolve) => {
      const probe = http.createServer().listen(0, "127.0.0.1", () => {
        const free = (probe.address() as AddressInfo).port;
        probe.close(() => resolve(free));
      });
    });
    const child = spawn(process.execPath, ["server.js"], {
      cwd: app,
      env: {
        PATH: process.env.PATH,
        NODE_ENV: "production",
        HOSTNAME: "127.0.0.1",
        PORT: String(port),
        VOCUC_INTERNAL_API_URL: `http://127.0.0.1:${apiPort}`,
        REVALIDATE_SECRET: SECRET,
        ...env,
      } as unknown as NodeJS.ProcessEnv,
      stdio: ["ignore", "pipe", "pipe"],
    });
    web = child;
    log = "";
    for (const stream of [child.stdout, child.stderr]) stream?.on("data", (chunk) => (log += chunk));
    for (let i = 0; i < 100; i++) {
      if (await fetch(`http://127.0.0.1:${port}/`).then((r) => r.ok, () => false)) return;
      await sleep(100);
    }
    throw new Error(`the web server did not start: ${log}`);
  }

  async function stop(): Promise<void> {
    const child = web;
    web = undefined;
    if (!child || child.exitCode !== null) return;
    child.kill("SIGKILL"); // a crash, not a clean stop
    await new Promise((resolve) => child.once("exit", resolve));
  }

  const revalidate = async () => {
    const done = await fetch(`http://127.0.0.1:${port}/api/revalidate`, {
      method: "POST",
      headers: { authorization: `Bearer ${SECRET}`, "content-type": "application/json" },
      body: JSON.stringify({ tags: [`story:${STORY_ID}`] }),
    });
    expect(done.status).toBe(200);
  };

  const open = (slug: string) => fetch(`http://127.0.0.1:${port}/truyen/${slug}`);
  const apiCalls = (slug: string) => calls.get(`/api/v1/stories/${slug}`) ?? 0;

  beforeAll(async () => {
    const standalone = path.join(frontend, ".next/standalone");
    expect(fs.existsSync(path.join(standalone, "server.js")), "run `pnpm build` first").toBe(true);
    app = fs.mkdtempSync(path.join(os.tmpdir(), "vocuc-web-"));
    fs.cpSync(standalone, app, { recursive: true, verbatimSymlinks: true });
    // In a container only the copied files exist, so the build must bring the handler along.
    expect(fs.existsSync(path.join(app, "cache-handler.mjs")), "the handler is part of the standalone build").toBe(true);
    await chmod(path.join(app, ".next/server"), "a-w");
    api = http.createServer(async (req, res) => {
      const url = req.url ?? "";
      calls.set(url, (calls.get(url) ?? 0) + 1);
      await hold;
      const slug = url.replace("/api/v1/stories/", "");
      const found = slug.startsWith("co-");
      res.writeHead(found ? 200 : 404, { "content-type": "application/json" });
      const missing = { error: { code: "catalog.story_not_found", message: "x", requestId: "r" } };
      res.end(JSON.stringify(found ? story(slug) : missing));
    });
    await new Promise<void>((resolve) => api.listen(0, "127.0.0.1", resolve));
    apiPort = (api.address() as AddressInfo).port;
  }, 60_000);

  afterEach(stop);

  afterAll(async () => {
    await stop();
    await new Promise((resolve) => api.close(resolve));
    if (app) {
      await chmod(path.join(app, ".next/server"), "u+w");
      fs.rmSync(app, { recursive: true, force: true });
    }
  });

  it("read_only_build_keeps_pages_after_crash", async () => {
    await start();
    for (let i = 0; i < 3; i++) {
      const res = await open("co-mot");
      expect([res.status, (await res.text()).includes("Truyện co-mot")]).toEqual([200, true]);
    }
    expect(apiCalls("co-mot")).toBe(1);
    expect(log).not.toMatch(/EACCES|EROFS|Failed to update/);
    await stop();
    await start();
    const res = await open("co-mot");
    expect([res.status, (await res.text()).includes("Truyện co-mot")]).toEqual([200, true]);
    expect(apiCalls("co-mot"), "served from disk").toBe(1);
  }, 60_000);

  it("revalidated_before_restart_is_rendered_after", async () => {
    await start();
    await (await open("co-hai")).text();
    await revalidate();
    await stop();
    await start();
    expect((await open("co-hai")).status).toBe(200);
    expect(apiCalls("co-hai")).toBe(2);
  }, 60_000);

  it("revalidated_during_a_render_is_rendered_again", async () => {
    await start();
    let answer = () => {};
    hold = new Promise((resolve) => (answer = resolve));
    try {
      const first = open("co-nam");
      for (let i = 0; i < 100 && apiCalls("co-nam") === 0; i++) await sleep(20);
      expect(apiCalls("co-nam"), "the render waits for the API").toBe(1);
      await revalidate();
      answer();
      expect((await first).status).toBe(200);
      await (await first).text();
    } finally {
      answer();
      hold = Promise.resolve();
    }
    // If Next.js ever kept one handler for many requests, the last call would render again too.
    for (const why of ["the page of the old render is not used", "the page of the new render is"]) {
      expect((await open("co-nam")).status).toBe(200);
      expect(apiCalls("co-nam"), why).toBe(2);
    }
  }, 60_000);

  it("changed_indexable_setting_renders_again", async () => {
    const noindex = /<meta name="robots" content="noindex/;
    let rendered = 0;
    for (const indexable of ["false", "true", "false"]) {
      await start({ VOCUC_PUBLIC_INDEXABLE: indexable });
      rendered++;
      for (let i = 0; i < 2; i++) expect(noindex.test(await (await open("co-sau")).text()), indexable).toBe(indexable === "false");
      expect(apiCalls("co-sau"), "rendered once for each setting").toBe(rendered);
      await stop();
    }
  }, 60_000);

  it("made_up_urls_stay_within_limit", async () => {
    await start({ VOCUC_PAGE_CACHE_MB: "4" });
    for (let i = 0; i < 2; i++) await (await open("co-ba")).text();
    const known = apiCalls("co-ba");
    for (let round = 0; round < 40; round++) {
      const slugs = Array.from({ length: 10 }, (_, i) => `bia-${round}-${i}`);
      const answers = await Promise.all(slugs.map((slug) => open(slug)));
      expect(new Set(answers.map((r) => r.status))).toEqual(new Set([404]));
      await Promise.all(answers.map((r) => r.arrayBuffer()));
    }
    expect(sizeOf(pages())).toBeLessThanOrEqual(4 * MB);
    expect(sizeOf(pages())).toBeGreaterThan(0);
    expect((await open("co-ba")).status).toBe(200);
    expect(apiCalls("co-ba"), "the known page was not pushed out").toBe(known);
    expect((await open("co-moi")).status).toBe(200);
  }, 90_000);
});
