/**
 * Acceptance tests for IC-4: beacons over real HTTP → exact deduplicated counts.
 * Written by the chief engineer (ADR-048). PROTECTED: a module branch must not change it.
 *
 * Needs `VOCUC_TEST_DATABASE_URL`, `psql` and the `vocuc` binary (`VOCUC_BIN`, or a debug build).
 */
import { type ChildProcess, spawn, spawnSync } from "node:child_process";
import crypto from "node:crypto";
import fs from "node:fs";
import net from "node:net";
import path from "node:path";
import { afterAll, beforeAll, describe, expect, it } from "vitest";

const DEVICES = 300;
const CHAPTERS = 20;
const TOTAL = 1000;
const UNIQUE = 600; // the other 40% repeat one of them
const PREFIXES = ["203.0.113", "198.51.100", "192.0.2"];
const FLUSH_MS = 2000;

interface Beacon {
  device: number;
  ip: string;
  chapter: string;
}

const root = process.env.VOCUC_REPO_ROOT ?? path.resolve(process.cwd(), "..");
const adminUrl = process.env.VOCUC_TEST_DATABASE_URL ?? "";
const dbName = `vocuc_ic4_${process.pid}_${Date.now()}`;
let dbUrl = "";
let bin = "";
let port = 0;
let server: ChildProcess | undefined;
let log = "";
let chapters: string[] = [];

const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

function psql(url: string, sql: string): string {
  const res = spawnSync("psql", [url, "-v", "ON_ERROR_STOP=1", "-Atc", sql], { encoding: "utf8", timeout: 20_000 });
  if (res.status !== 0) throw new Error(`psql: ${res.stderr}`);
  return res.stdout.trim();
}

function env(): NodeJS.ProcessEnv {
  return {
    ...process.env,
    VOCUC_MODE: "serve",
    VOCUC_BIND: `127.0.0.1:${port}`,
    VOCUC_DATABASE_URL: dbUrl,
    VOCUC_DATABASE_MIGRATOR_URL: dbUrl,
    VOCUC_PUBLIC_ORIGIN: "http://localhost:3000",
    VOCUC_TRUSTED_PROXY: "127.0.0.1",
    VOCUC_STATS_FLUSH_SECS: String(FLUSH_MS / 1000),
    VOCUC_LOG_LEVEL: "warn",
  };
}

function cli(...args: string[]): void {
  const res = spawnSync(bin, args, { cwd: root, env: env(), encoding: "utf8", timeout: 60_000 });
  if (res.status !== 0) throw new Error(`vocuc ${args[0]}: ${res.stderr}${res.stdout}`);
}

function freePort(): Promise<number> {
  return new Promise((resolve, reject) => {
    const probe = net.createServer();
    probe.on("error", reject);
    probe.listen(0, "127.0.0.1", () => {
      const address = probe.address() as net.AddressInfo;
      probe.close(() => resolve(address.port));
    });
  });
}

async function start(): Promise<void> {
  const proc = spawn(bin, ["serve"], { cwd: root, env: env(), stdio: ["ignore", "pipe", "pipe"] });
  proc.stdout.on("data", (chunk) => (log += chunk));
  proc.stderr.on("data", (chunk) => (log += chunk));
  server = proc;
  for (let i = 0; i < 150; i++) {
    const ready = await fetch(`http://127.0.0.1:${port}/ready`).then(
      (r) => r.status === 200,
      () => false,
    );
    if (ready) return;
    await sleep(100);
  }
  throw new Error(`vocuc serve is not ready: ${log.slice(-2000)}`);
}

/** SIGTERM; resolves with the exit code. */
function stop(): Promise<number | null> {
  const proc = server;
  server = undefined;
  if (!proc || proc.exitCode !== null) return Promise.resolve(proc?.exitCode ?? null);
  return new Promise((resolve) => {
    const kill = setTimeout(() => proc.kill("SIGKILL"), 25_000);
    proc.once("exit", (code) => {
      clearTimeout(kill);
      resolve(code);
    });
    proc.kill("SIGTERM");
  });
}

/** Small deterministic generator, so a failure can be repeated. */
function random(seed: number): () => number {
  let a = seed;
  return () => {
    a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

/** What the server must treat as one reader of one chapter: device, /24 network, chapter. */
const identity = (b: Beacon) => `${b.device}|${b.ip.split(".").slice(0, 3).join(".")}|${b.chapter}`;

/** `TOTAL` beacons with exactly `UNIQUE` identities; repeats come from another host of the same network. */
function batch(seed: number, firstDevice: number): Beacon[] {
  const next = random(seed);
  const pick = (n: number) => Math.floor(next() * n);
  const address = (prefix: string) => `${prefix}.${1 + pick(254)}`;
  const unique = new Map<string, Beacon>();
  while (unique.size < UNIQUE) {
    const beacon = {
      device: firstDevice + pick(DEVICES),
      ip: address(PREFIXES[pick(PREFIXES.length)] as string),
      chapter: chapters[pick(CHAPTERS)] as string,
    };
    unique.set(identity(beacon), beacon);
  }
  const all = [...unique.values()];
  while (all.length < TOTAL) {
    const again = all[pick(UNIQUE)] as Beacon;
    all.push({ ...again, ip: address(again.ip.split(".").slice(0, 3).join(".")) });
  }
  for (let i = all.length - 1; i > 0; i--) {
    const j = pick(i + 1);
    [all[i], all[j]] = [all[j] as Beacon, all[i] as Beacon];
  }
  return all;
}

const cookie = (device: number) =>
  `vc_dev=${crypto.createHash("sha256").update(`ic4-device-${device}`).digest().subarray(0, 16).toString("base64url")}`;

/** Resolves true when the server answered 204, false when the connection failed. */
async function send(b: Beacon): Promise<boolean> {
  let res: Response;
  try {
    res = await fetch(`http://127.0.0.1:${port}/api/v1/reads`, {
      method: "POST",
      headers: { "content-type": "text/plain;charset=UTF-8", cookie: cookie(b.device), "x-real-ip": b.ip },
      body: JSON.stringify({ chapterId: b.chapter, ms: 60_000, scrollPct: 90 }),
    });
  } catch {
    return false;
  }
  expect(res.status, await res.text()).toBe(204);
  return true;
}

/** Sends 50 at a time; returns the accepted ones. */
async function sendAll(beacons: Beacon[], onSent: (count: number) => void = () => {}): Promise<Beacon[]> {
  const accepted: Beacon[] = [];
  let index = 0;
  const worker = async () => {
    for (let b = beacons[index++]; b; b = beacons[index++]) {
      if (await send(b)) accepted.push(b);
      onSent(accepted.length);
    }
  };
  await Promise.all(Array.from({ length: 50 }, worker));
  return accepted;
}

const chapterSum = () => Number(psql(dbUrl, "select coalesce(sum(reads), 0) from stats.chapter_stats_daily"));

async function settle(expected: number): Promise<void> {
  const deadline = Date.now() + 5 * FLUSH_MS;
  while (chapterSum() < expected && Date.now() < deadline) await sleep(100);
  await sleep(1.5 * FLUSH_MS); // one more flush: the number must also stay there
  expect(chapterSum(), log.slice(-2000)).toBe(expected);
}

describe("ic4", () => {
  const perChapter = new Map<string, Set<string>>();
  const record = (beacons: Beacon[]) => {
    for (const b of beacons) {
      const readers = perChapter.get(b.chapter) ?? new Set<string>();
      perChapter.set(b.chapter, readers.add(identity(b)));
    }
  };
  const expected = () => [...perChapter.values()].reduce((sum, readers) => sum + readers.size, 0);
  let first: Beacon[] = [];

  beforeAll(async () => {
    expect(adminUrl, "VOCUC_TEST_DATABASE_URL must be set").not.toBe("");
    bin = process.env.VOCUC_BIN ?? path.join(root, "backend/target/debug/vocuc");
    if (!process.env.VOCUC_BIN) {
      const built = spawnSync("cargo", ["build", "--manifest-path", path.join(root, "backend/Cargo.toml"), "-p", "server"], {
        cwd: root,
        encoding: "utf8",
        timeout: 280_000,
      });
      if (built.status !== 0) throw new Error(`cargo build: ${built.stderr}`);
    }
    expect(fs.existsSync(bin)).toBe(true);
    psql(adminUrl, `create database ${dbName}`);
    const url = new URL(adminUrl);
    url.pathname = `/${dbName}`;
    dbUrl = url.toString();
    port = await freePort();
    cli("migrate");
    cli("seed", "--test-data", "--stories", "5", "--chapters", "10", "--seed", "7", "--manifest", "-");
    chapters = psql(
      dbUrl,
      `select id from catalog.chapters where state = 'published' order by md5(id::text) limit ${CHAPTERS}`,
    ).split("\n");
    expect(new Set(chapters).size).toBe(CHAPTERS);
    await start();
  }, 300_000);

  afterAll(async () => {
    await stop();
    if (dbUrl) psql(adminUrl, `drop database if exists ${dbName} with (force)`);
  }, 60_000);

  it("exact_unique_counts", async () => {
    first = batch(1, 0);
    expect(new Set(first.map(identity)).size).toBe(UNIQUE);
    const accepted = await sendAll(first);
    expect(accepted.length).toBe(TOTAL);
    record(first);
    await settle(UNIQUE);
  }, 60_000);

  it("resend_adds_zero", async () => {
    const before = chapterSum();
    expect(before).toBe(UNIQUE);
    expect((await sendAll(first)).length).toBe(TOTAL);
    await settle(before);
  }, 60_000);

  it("graceful_restart_no_loss", async () => {
    const before = chapterSum();
    const third = batch(3, DEVICES); // other devices: every identity is new
    let stopping: Promise<number | null> | undefined;
    const accepted = await sendAll(third, (count) => {
      if (count >= TOTAL / 2) stopping ??= stop();
    });
    expect(await stopping, "exit code after SIGTERM").toBe(0);
    expect(accepted.length, "the stop came in the middle").toBeLessThan(TOTAL);
    const stored = chapterSum() - before;
    // Every answered beacon is stored; one whose answer was cut off may be.
    expect(stored).toBeGreaterThanOrEqual(new Set(accepted.map(identity)).size);
    expect(stored).toBeLessThanOrEqual(UNIQUE);
    await start();
    expect((await sendAll(third)).length).toBe(TOTAL);
    record(third);
    await settle(before + UNIQUE);
  }, 90_000);

  it("story_chapter_sums_agree", () => {
    const rows = psql(dbUrl, "select chapter_id, sum(reads) from stats.chapter_stats_daily group by 1").split("\n");
    const stored = Object.fromEntries(rows.map((row) => row.split("|")).map(([id, reads]) => [id, Number(reads)]));
    const wanted = Object.fromEntries([...perChapter].map(([id, readers]) => [id, readers.size]));
    expect(stored).toEqual(wanted);
    expect(expected()).toBe(2 * UNIQUE);
    const different = psql(
      dbUrl,
      `with c as (select ch.story_id, s.day, sum(s.reads) as reads from stats.chapter_stats_daily s
                  join catalog.chapters ch on ch.id = s.chapter_id group by 1, 2)
       select count(*) from c full join stats.story_stats_daily d using (story_id, day)
       where c.reads is distinct from d.reads`,
    );
    expect(different).toBe("0");
  });
});
