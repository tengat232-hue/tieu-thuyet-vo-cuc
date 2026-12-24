/**
 * Checkpoint IC-3: publish, event, worker, revalidation, warm-up, nginx page cache.
 * Written by the chief engineer (ADR-048). PROTECTED: a module branch must not change it.
 *
 * Runs the whole stack of M0-20 with the nginx of M0-21 in front, on ports 80, 443, 3000, 8008
 * and 8080. Never run it on the shared server. The tests build on each other, in this order.
 */
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import https from "node:https";
import os from "node:os";
import path from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import zlib from "node:zlib";
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import { compose, down, renders, run, seed, sql, up } from "./stack";

const root = process.env.VOCUC_REPO_ROOT ?? path.resolve(process.cwd(), "..");
const HOST = "thuvienvocuc.duckdns.org";
const NGINX = "vocuc-checkpoint-nginx";
const KEY = "checkpoint-load-key";
const WEB = "http://127.0.0.1:3000";
/** Every page is stored once, so a browser and a client without gzip must see the same thing. */
const CLIENTS = { browser: { "accept-encoding": "gzip, deflate, br" }, plain: {} };
type Client = keyof typeof CLIENTS;
const both = Object.keys(CLIENTS) as Client[];

interface Answer {
  status: number;
  cache: string;
  text: string;
}

/** A reader's request, through the public listener. */
function read(url: string, client: Client = "browser"): Promise<Answer> {
  const headers = {
    ...CLIENTS[client],
    host: HOST,
    authorization: `Basic ${Buffer.from("owner:only-a-test").toString("base64")}`,
    "x-vocuc-load-test": KEY,
  };
  const options = { host: "127.0.0.1", port: 443, servername: HOST, path: url, headers, rejectUnauthorized: false, agent: false };
  return new Promise((resolve, reject) => {
    https
      .get(options, (res) => {
        const chunks: Buffer[] = [];
        res.on("data", (chunk: Buffer) => chunks.push(chunk));
        res.on("end", () => {
          const raw = Buffer.concat(chunks);
          const text = (res.headers["content-encoding"] === "gzip" ? zlib.gunzipSync(raw) : raw).toString("utf8");
          resolve({ status: res.statusCode ?? 0, cache: String(res.headers["x-cache-status"] ?? ""), text });
        });
      })
      .on("error", reject);
  });
}

async function until(what: string, ms: number, check: () => Promise<boolean> | boolean): Promise<number> {
  const started = Date.now();
  while (!(await check())) {
    if (Date.now() - started > ms) throw new Error(`${what}: not within ${ms} ms`);
    await sleep(100);
  }
  return Date.now() - started;
}

let work = "";
let slug = "";
let old = "";

const story = () => `/truyen/${slug}`;
const chapter = (n: number) => `/truyen/${slug}/chuong-${n}`;
const linkTo = (n: number) => `href="${chapter(n)}"`;

/** Publishes with the command an operator uses, and returns the id of the new chapter. */
function publish(to: string, title: string): { chapterId: string; number: number } {
  const out = compose([
    ..."run --rm --no-deps -T -v".split(" "),
    `${work}/chapter.txt:/chapter.txt:ro`,
    ..."api publish --file /chapter.txt --story".split(" "),
    to,
    "--title",
    title,
  ]);
  return JSON.parse(out.split("\n").filter((l) => l.startsWith("{")).at(-1) ?? "") as { chapterId: string; number: number };
}

const openJobs = () =>
  Number(sql("select count(*) from platform.jobs where kind = 'catalog.revalidate_pages' and finished_at is null"));

/** Both clients get these pages from the page cache. */
async function cached(urls: string[]): Promise<void> {
  for (const url of urls) {
    for (const client of both) await until(`${url} is a HIT`, 5_000, async () => (await read(url, client)).cache === "HIT");
  }
}

describe("ic3", () => {
  beforeAll(async () => {
    work = fs.mkdtempSync(path.join(os.tmpdir(), "vocuc-ic3-"));
    fs.chmodSync(work, 0o755);
    fs.writeFileSync(path.join(work, "chapter.txt"), "Đoạn mở đầu của chương mới.\n\nĐoạn thứ hai.\n");
    up({ api: 8080, web: 3000 }, "http://localhost");
    seed("--stories", "1", "--chapters", "5", "--words", "200");
    slug = sql("select slug from catalog.stories");
    seed("--stories", "1", "--chapters", "100", "--words", "60", "--seed", "77", "--force-append");
    old = sql(`select slug from catalog.stories where slug <> '${slug}'`);

    const cert = path.join(work, "letsencrypt/live", HOST);
    const site = path.join(work, "vocuc");
    fs.mkdirSync(cert, { recursive: true });
    fs.mkdirSync(site);
    run("openssl", [
      ..."req -x509 -newkey rsa:2048 -nodes -days 2".split(" "),
      ...["-subj", `/CN=${HOST}`, "-keyout", path.join(cert, "privkey.pem"), "-out", path.join(cert, "fullchain.pem")],
    ]);
    fs.writeFileSync(path.join(site, "htpasswd"), `owner:${run("openssl", ["passwd", "-apr1", "only-a-test"])}\n`);
    fs.writeFileSync(path.join(site, "refresh-listen.conf"), "listen 8008;\nallow 172.31.78.0/24;\n");
    fs.writeFileSync(path.join(site, "load-test-key.conf"), `"${KEY}" "";\n`);
    fs.copyFileSync(path.join(root, "deploy/nginx/maintenance.html"), path.join(site, "maintenance.html"));
    // Only on 127.0.0.1: GitHub's machines sometimes run a program of their own on 127.0.0.2:443.
    const conf = fs.readFileSync(path.join(root, "deploy/nginx", `${HOST}.conf`), "utf8");
    const local = conf.replace(/^(\s*listen\s+)(80|443)\b/gm, "$1127.0.0.1:$2");
    expect(local.match(/^\s*listen\s+127\.0\.0\.1:(80|443)\b/gm), "listen lines of the site").toHaveLength(2);
    fs.writeFileSync(path.join(work, "site.conf"), local);
    const mounts = [
      `${work}/site.conf:/etc/nginx/conf.d/${HOST}.conf:ro`,
      `${work}/letsencrypt:/etc/letsencrypt:ro`,
      `${site}:/etc/nginx/vocuc:ro`,
    ].flatMap((m) => ["-v", m]);
    run("docker", ["run", "-d", "--name", NGINX, "--network", "host", ...mounts, "nginx:1.20"], 180_000);
    await until("nginx answers", 20_000, () => read("/robots.txt").then((r) => r.status === 200, () => false)).catch((e: Error) => {
      const log = spawnSync("docker", ["logs", "--tail", "10", NGINX], { encoding: "utf8" });
      throw new Error(`${e.message}\n${log.stdout}${log.stderr}`);
    });
  }, 2_800_000);

  afterAll(() => {
    try {
      if (process.env.CI) console.log(run("docker", ["logs", "--tail", "40", NGINX]));
      run("docker", ["rm", "-f", NGINX]);
    } finally {
      down();
      if (work) fs.rmSync(work, { recursive: true, force: true });
    }
  }, 300_000);

  let sixth = "";

  it("visible_within_10s", async () => {
    await cached([story(), chapter(5)]);
    for (let i = 0; i < 2; i++) for (const c of both) expect((await read(chapter(6), c)).status, "not yet there").toBe(404);
    expect((await read(story())).text).not.toContain(linkTo(6));
    const made = publish(slug, "Chương thứ sáu");
    expect(made.number).toBe(6);
    sixth = made.chapterId;
    const took = await until("the story page lists chapter 6", 10_000, async () => (await read(story())).text.includes(linkTo(6)));
    const done = await until("the job is finished", 10_000 - took, () => openJobs() === 0);
    console.log(`published, visible after ${took} ms, job finished ${done} ms later`);
    for (const client of both) expect((await read(story(), client)).text, client).toContain(linkTo(6));
  });

  it("early_404_replaced", async () => {
    for (const client of both) {
      const page = await read(chapter(6), client);
      expect(page.status, client).toBe(200);
      expect(page.text, client).toContain("Đoạn mở đầu của chương mới.");
    }
  });

  it("single_render_after_warm", async () => {
    expect((await renders()).filter((id) => id === sixth)).toHaveLength(1);
  });

  it("single_render_under_200_concurrent", async () => {
    const all = await Promise.all(Array.from({ length: 200 }, (_, i) => read(chapter(6), both[i % 2])));
    expect(new Set(all.map((r) => r.status))).toEqual(new Set([200]));
    // The same burst without nginx: the page cache of Next.js alone must hold too.
    const direct = await Promise.all(Array.from({ length: 200 }, () => fetch(WEB + chapter(6)).then((r) => r.status)));
    expect(new Set(direct)).toEqual(new Set([200]));
    expect((await renders()).filter((id) => id === sixth)).toHaveLength(1);
  });

  it("prev_chapter_next_link_updated", async () => {
    for (const client of both) {
      const page = await read(chapter(5), client);
      expect(page.text, client).toContain(linkTo(6));
      expect(page.cache, "replaced by the refresh, not by this request").toBe("HIT");
    }
  });

  it("second_publish_updates_both_clients", async () => {
    await cached([story(), chapter(6)]);
    const made = publish(slug, "Chương thứ bảy");
    expect(made.number).toBe(7);
    await until("the job is finished", 10_000, () => openJobs() === 0);
    for (const client of both) {
      expect((await read(story(), client)).text, client).toContain(linkTo(7));
      const before = await read(chapter(6), client);
      expect([before.cache, before.text.includes(linkTo(7))], client).toEqual(["HIT", true]);
      expect((await read(chapter(7), client)).status, client).toBe(200);
    }
    expect((await renders()).filter((id) => id === made.chapterId)).toHaveLength(1);
  });

  it("hidden_chapter_gone_through_nginx", async () => {
    await cached([chapter(7), chapter(6), story()]);
    sql(`update catalog.chapters set state = 'hidden'
         where number = 7 and story_id = (select id from catalog.stories where slug = '${slug}')`);
    sql(`insert into platform.jobs (kind, payload) select kind, payload from platform.jobs
         where kind = 'catalog.revalidate_pages' order by id desc limit 1`);
    await until("the job is finished", 10_000, () => openJobs() === 0);
    for (const client of both) {
      expect((await read(chapter(7), client)).status, client).toBe(404);
      expect((await read(chapter(6), client)).text, client).not.toContain(linkTo(7));
      expect((await read(story(), client)).text, client).not.toContain(linkTo(7));
    }
  });

  it("publish_keeps_other_chapters_cached", async () => {
    // Directly to the web server: a HIT in nginx would hide the renders counted here.
    const visit = async (count: number) => {
      for (let n = 1; n <= count; n++) expect((await fetch(`${WEB}/truyen/${old}/chuong-${n}`)).status, `${n}`).toBe(200);
    };
    await visit(100);
    const before = (await renders()).length;
    expect(publish(old, "Chương một trăm linh một").number).toBe(101);
    await until("the job is finished", 10_000, () => openJobs() === 0);
    await visit(101);
    const rendered = (await renders()).slice(before);
    expect(rendered.length, "the new chapter and its neighbours").toBeLessThanOrEqual(3);
    expect(rendered.length).toBeGreaterThanOrEqual(2);
  }, 120_000);

  it("no_dead_jobs", () => {
    const bad = sql("select id, kind, attempts, last_error from platform.jobs where dead_at is not null or last_error is not null");
    expect(bad).toBe("");
    expect(Number(sql("select count(*) from platform.jobs where kind = 'catalog.revalidate_pages'"))).toBe(4);
  });
});
