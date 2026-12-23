/**
 * Acceptance tests for M0-21: the real server block, in nginx 1.20, in front of stand-in servers.
 * Written by the chief engineer (ADR-048). PROTECTED: a module branch must not change it.
 *
 * Needs Docker with host networking and free ports 80, 443, 3000, 8008 and 8080 (CI has them).
 * Never run it on the shared server.
 */
import { spawnSync } from "node:child_process";
import crypto from "node:crypto";
import fs from "node:fs";
import http from "node:http";
import http2 from "node:http2";
import https from "node:https";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import zlib from "node:zlib";
import { afterAll, beforeAll, describe, expect, it } from "vitest";

const IMAGE = "nginx:1.20";
const NAME = `vocuc-acc-m0-21-${process.pid}`;
const HOST = "thuvienvocuc.duckdns.org";
const AUTH = `Basic ${Buffer.from("owner:only-a-test").toString("base64")}`;
const LOAD_KEY = "acc-load-test-key";
const PRIVATE = "private, no-cache, no-store, max-age=0, must-revalidate";
const root = process.env.VOCUC_REPO_ROOT ?? path.resolve(process.cwd(), "..");
const source = path.join(root, "deploy/nginx");
const conf = path.join(source, `${HOST}.conf`);

// ---------------------------------------------------------------- stand-in servers

interface Page {
  status?: number;
  body?: string;
  delayMs?: number;
  /** Accepts the request and never answers. */
  hang?: boolean;
  headers?: Record<string, string>;
}

interface Seen {
  method: string;
  url: string;
  headers: http.IncomingHttpHeaders;
}

const pages = new Map<string, Page>();
const web: Seen[] = [];
const api: Seen[] = [];
let webServer: http.Server;
let apiServer: http.Server;

/** What Next.js sends for a cached page: one year fresh, and `Vary` on the RSC headers. */
const NEXT_HEADERS = {
  "cache-control": "s-maxage=31536000",
  vary: "rsc, next-router-state-tree, next-router-prefetch, Accept-Encoding",
};

function serveWeb(req: http.IncomingMessage, res: http.ServerResponse): void {
  const url = req.url ?? "/";
  web.push({ method: req.method ?? "", url, headers: req.headers });
  // Like Next.js, a page is the same with every query, unless a test says otherwise.
  const page = pages.get(url) ?? pages.get(url.split("?")[0] ?? url) ?? {};
  if (page.hang) return;
  const rsc = req.headers.rsc !== undefined;
  const text = rsc ? `RSC-PAYLOAD ${url}` : (page.body ?? `<html><body>${url} ${"chữ ".repeat(400)}</body></html>`);
  const headers: Record<string, string> = {
    ...NEXT_HEADERS,
    "content-type": rsc ? "text/x-component" : "text/html; charset=utf-8",
    ...page.headers,
  };
  let body = Buffer.from(text);
  if (/\bgzip\b/.test(String(req.headers["accept-encoding"] ?? ""))) {
    body = zlib.gzipSync(body, { level: 9 });
    headers["content-encoding"] = "gzip";
  }
  setTimeout(() => {
    res.writeHead(page.status ?? 200, headers);
    res.end(body);
  }, page.delayMs ?? 0);
}

function serveApi(req: http.IncomingMessage, res: http.ServerResponse): void {
  api.push({ method: req.method ?? "", url: req.url ?? "", headers: req.headers });
  req.resume();
  req.on("end", () => {
    if (req.method === "POST") res.writeHead(204, { "set-cookie": "vc_dev=abc; HttpOnly; Path=/api/v1/reads" });
    else res.writeHead(200, { "content-type": "application/json" });
    res.end(req.method === "POST" ? undefined : '{"ok":true}');
  });
}

/** With host networking a port in use would only show as nginx that never answers. */
const requireFree = (port: number) =>
  new Promise<void>((resolve, reject) => {
    const probe = net.connect(port, "127.0.0.1");
    probe.once("connect", () => {
      probe.destroy();
      reject(new Error(`port ${port} is in use on this machine: a fault of the machine, not of the module. Run the job again.`));
    });
    probe.once("error", () => resolve());
  });

const listen = (server: http.Server, port: number) =>
  new Promise<void>((resolve, reject) => {
    server.once("error", reject);
    server.listen(port, "127.0.0.1", resolve);
  });

const close = (server: http.Server) =>
  new Promise<void>((resolve) => {
    server.close(() => resolve());
    server.closeAllConnections();
  });

// ---------------------------------------------------------------- client

interface Answer {
  status: number;
  headers: http.IncomingHttpHeaders;
  raw: Buffer;
  text: string;
  cache: string;
}

interface Options {
  method?: string;
  headers?: Record<string, string>;
  auth?: boolean;
  /** Counts against the per-address limits, as a reader does. */
  limited?: boolean;
  /** Client address. A test that uses up a limit takes its own, so it cannot disturb the next one. */
  from?: string;
  body?: string;
  agent?: https.Agent;
}

function answer(res: http.IncomingMessage, resolve: (a: Answer) => void): void {
  const chunks: Buffer[] = [];
  res.on("data", (chunk: Buffer) => chunks.push(chunk));
  res.on("end", () => {
    const raw = Buffer.concat(chunks);
    const text = (res.headers["content-encoding"] === "gzip" ? zlib.gunzipSync(raw) : raw).toString("utf8");
    const cache = String(res.headers["x-cache-status"] ?? "");
    resolve({ status: res.statusCode ?? 0, headers: res.headers, raw, text, cache });
  });
}

/** A request through the public listener. */
function get(url: string, opts: Options = {}): Promise<Answer> {
  const headers: Record<string, string> = { host: HOST, ...opts.headers };
  if (opts.auth !== false) headers.authorization = AUTH;
  if (!opts.limited) headers["x-vocuc-load-test"] = LOAD_KEY;
  return new Promise((resolve, reject) => {
    const req = https.request(
      {
        host: "127.0.0.1",
        port: 443,
        servername: HOST,
        path: url,
        method: opts.method ?? "GET",
        headers,
        rejectUnauthorized: false,
        localAddress: opts.from ?? "127.0.0.1",
        agent: opts.agent ?? false,
      },
      (res) => answer(res, resolve),
    );
    req.on("error", reject);
    req.end(opts.body);
  });
}

const GZIP = { "accept-encoding": "gzip" };
const BROWSER = { "accept-encoding": "gzip, deflate, br, zstd" };
const clients = { browser: BROWSER, gzip: GZIP, plain: {} };

/** A request through the refresh listener, from the allowed address unless told otherwise. */
function refresh(url: string, headers: Record<string, string> = {}, from = "127.0.0.1"): Promise<Answer> {
  return new Promise((resolve, reject) => {
    const req = http.request(
      { host: "127.0.0.1", port: 8008, path: url, headers, localAddress: from, agent: false },
      (res) => answer(res, resolve),
    );
    req.on("error", reject);
    req.end();
  });
}

const webCalls = (url: string) => web.filter((r) => r.url === url).length;

// ---------------------------------------------------------------- nginx in a container

function docker(args: string[], timeout = 60_000) {
  return spawnSync("docker", args, { timeout, maxBuffer: 64 * 1024 * 1024 });
}

const inContainer = (script: string) => docker(["exec", NAME, "sh", "-c", script]).stdout;

interface Stored {
  key: string;
  ttl: number;
}

/** Reads the cache directory: the header of a cache file holds the end of validity and the date. */
function stored(url: string): Stored[] {
  const dirs = [...effective.matchAll(/^\s*proxy_cache_path\s+(\S+)/gm)].map((m) => m[1]);
  const each = 'for f; do head -c 4096 "$f" | base64 | tr -d "\\n"; echo; done';
  const heads = inContainer(`find ${dirs.join(" ")} -type f -exec sh -c '${each}' sh {} +`);
  const found: Stored[] = [];
  for (const line of heads.toString().split("\n").filter(Boolean)) {
    const data = Buffer.from(line, "base64");
    const key = /\nKEY: (.*)\n/.exec(data.toString("latin1"))?.[1] ?? "";
    if (!key.endsWith(url)) continue;
    // ngx_http_file_cache_header_t: version, valid_sec, updating_sec, error_sec, last_modified, date.
    found.push({ key, ttl: Number(data.readBigInt64LE(8) - data.readBigInt64LE(40)) });
  }
  return found;
}

let work = "";
let effective = "";
let staleReadyAt = 0;

/**
 * The host's own nginx.conf, reduced to what can hurt: strict global limits that the site
 * must replace, and a global gzip that must not touch pages which are already compressed.
 */
const HOST_NGINX_CONF = `
user nginx;
worker_processes 2;
error_log /var/log/nginx/error.log warn;
pid /run/nginx.pid;
events { worker_connections 1024; }
http {
  include /etc/nginx/mime.types;
  default_type application/octet-stream;
  access_log off;
  gzip on;
  gzip_types text/plain application/json text/css application/javascript;
  limit_req_zone $binary_remote_addr zone=edge_general:1m rate=1r/m;
  limit_conn_zone $binary_remote_addr zone=edge_conn:1m;
  limit_req zone=edge_general;
  limit_conn edge_conn 1;
  include /etc/nginx/conf.d/*.conf;
}
`;

function mustRun(cmd: string, args: string[]): string {
  const res = spawnSync(cmd, args, { encoding: "utf8", timeout: 60_000 });
  if (res.status !== 0) throw new Error(`${cmd} ${args.join(" ")}: ${res.stderr}`);
  return res.stdout;
}

beforeAll(async () => {
  expect(fs.existsSync(conf), "deploy/nginx/thuvienvocuc.duckdns.org.conf").toBe(true);
  work = fs.mkdtempSync(path.join(os.tmpdir(), "vocuc-nginx-"));
  fs.chmodSync(work, 0o755);
  const cert = path.join(work, "letsencrypt/live", HOST);
  fs.mkdirSync(cert, { recursive: true });
  mustRun("openssl", [
    ..."req -x509 -newkey rsa:2048 -nodes -days 2".split(" "),
    ...["-subj", `/CN=${HOST}`, "-keyout", path.join(cert, "privkey.pem"), "-out", path.join(cert, "fullchain.pem")],
  ]);
  const site = path.join(work, "vocuc");
  fs.mkdirSync(site);
  const hash = mustRun("openssl", ["passwd", "-apr1", "only-a-test"]).trim();
  fs.writeFileSync(path.join(site, "htpasswd"), `owner:${hash}\n`);
  fs.writeFileSync(path.join(site, "refresh-listen.conf"), "listen 127.0.0.1:8008;\nallow 127.0.0.1;\n");
  fs.writeFileSync(path.join(site, "load-test-key.conf"), `"${LOAD_KEY}" "";\n`);
  fs.copyFileSync(path.join(source, "maintenance.html"), path.join(site, "maintenance.html"));
  fs.writeFileSync(path.join(work, "nginx.conf"), HOST_NGINX_CONF);
  // Other programs of the machine may listen on another loopback address (GitHub's runners have a
  // proxy on 127.0.0.2:443), so nginx takes only the address that these tests use.
  let local = fs.readFileSync(conf, "utf8");
  for (const [line, only] of [
    ["listen 80;", "listen 127.0.0.1:80;"],
    ["listen 443 ssl http2;", "listen 127.0.0.1:443 ssl http2;"],
  ]) {
    expect(local.split(line).length - 1, `"${line}" exactly once in the site file`).toBe(1);
    local = local.replace(line, only);
  }
  fs.writeFileSync(path.join(work, "site.conf"), local);

  webServer = http.createServer(serveWeb);
  apiServer = http.createServer(serveApi);
  docker(["rm", "-f", NAME]); // left by a run that was killed
  for (const port of [80, 443, 3000, 8008, 8080]) await requireFree(port);
  await listen(webServer, 3000);
  await listen(apiServer, 8080);

  const mounts = [
    `${work}/nginx.conf:/etc/nginx/nginx.conf:ro`,
    `${work}/site.conf:/etc/nginx/conf.d/${HOST}.conf:ro`,
    `${work}/letsencrypt:/etc/letsencrypt:ro`,
    `${site}:/etc/nginx/vocuc:ro`,
  ].flatMap((m) => ["-v", m]);
  docker(["pull", "-q", IMAGE], 180_000);
  const started = docker(["run", "-d", "--name", NAME, "--network", "host", ...mounts, IMAGE]);
  expect(started.status, started.stderr.toString()).toBe(0);
  for (let i = 0; ; i++) {
    const up = await get("/robots.txt").then(
      () => true,
      () => false,
    );
    if (up) break;
    if (i === 50) throw new Error(`nginx did not start: ${docker(["logs", NAME]).stderr.toString()}`);
    await new Promise((resolve) => setTimeout(resolve, 200));
  }
  effective = inContainer("nginx -T 2>/dev/null").toString();
  // For the stale_when_web_* tests: these entries live 60 s.
  for (const url of ["/moi-cap-nhat", "/the-loai"]) expect((await get(url, { headers: BROWSER })).status).toBe(200);
  staleReadyAt = Date.now() + 61_000;
}, 300_000);

afterAll(async () => {
  docker(["rm", "-f", NAME]);
  for (const server of [webServer, apiServer]) if (server?.listening) await close(server);
  if (work) fs.rmSync(work, { recursive: true, force: true });
}, 60_000);

// ---------------------------------------------------------------- tests

describe("nginx", () => {
  it("syntax_ok", () => {
    const check = docker(["exec", NAME, "nginx", "-t"]);
    expect(check.status, check.stderr.toString()).toBe(0);
    expect(check.stderr.toString()).not.toContain("[warn]");
  });

  it("no_ip_or_secret_in_file", () => {
    const files = fs.readdirSync(source, { recursive: true, withFileTypes: true }).filter((f) => f.isFile());
    expect(files.map((f) => f.name)).toEqual(
      expect.arrayContaining([`${HOST}.conf`, "maintenance.html", "README.md", "refresh-listen.conf.example"]),
    );
    expect(files.map((f) => f.name)).not.toContain("htpasswd");
    for (const file of files) {
      const text = fs.readFileSync(path.join(file.parentPath, file.name), "utf8");
      const addresses = (text.match(/\b\d{1,3}(\.\d{1,3}){3}\b/g) ?? []).filter(
        (ip) => !/^(127\.|0\.0\.0\.0$|192\.0\.2\.|198\.51\.100\.|203\.0\.113\.)/.test(ip),
      );
      expect(addresses, `${file.name}: use 192.0.2.x in examples`).toEqual([]);
      expect(text, file.name).not.toMatch(/\$apr1\$|\$2[aby]\$|BEGIN [A-Z ]*PRIVATE KEY/);
    }
  });

  it("http_redirects_to_https", async () => {
    const res = await new Promise<Answer>((resolve, reject) => {
      http
        .get({ host: "127.0.0.1", port: 80, path: "/truyen/a?b=c", headers: { host: HOST }, agent: false }, (r) =>
          answer(r, resolve),
        )
        .on("error", reject);
    });
    expect(res.status).toBe(301);
    expect(res.headers.location).toBe(`https://${HOST}/truyen/a?b=c`);
  });

  it("speaks_http2", async () => {
    const session = http2.connect("https://127.0.0.1:443", { servername: HOST, rejectUnauthorized: false });
    try {
      const status = await new Promise((resolve, reject) => {
        session.on("error", reject);
        const req = session.request({ ":path": "/robots.txt", ":authority": HOST });
        req.on("response", (headers) => resolve(headers[":status"]));
        req.on("error", reject);
        req.end();
      });
      expect(status).toBe(200);
      expect(session.alpnProtocol).toBe("h2");
    } finally {
      session.destroy();
    }
  });

  it("basic_auth_required", async () => {
    const before = web.length + api.length;
    for (const url of ["/", "/truyen/auth", "/api/v1/stories/auth", "/_next/static/a.js"]) {
      const res = await get(url, { auth: false });
      expect(res.status, url).toBe(401);
    }
    expect(web.length + api.length, "nothing reaches the servers").toBe(before);
    const wrong = await get("/truyen/auth", { auth: false, headers: { authorization: "Basic b3duZXI6d3Jvbmc=" } });
    expect(wrong.status).toBe(401);
    expect((await get("/truyen/auth")).status).toBe(200);
    expect(web.at(-1)?.headers.authorization, "the password stays in nginx").toBeUndefined();
  });

  it("robots_disallow_all", async () => {
    const res = await get("/robots.txt", { auth: false });
    expect(res.status).toBe(200);
    expect(res.headers["content-type"]).toContain("text/plain");
    expect(res.text).toMatch(/^User-agent: \*\s+Disallow: \/\s*$/i);
    expect(webCalls("/robots.txt")).toBe(0);
  });

  it("headers_on_every_response", async () => {
    pages.set("/truyen/khong-co", { status: 404, body: "không có" });
    const responses = {
      page: await get("/truyen/dau-trang"),
      hit: await get("/truyen/dau-trang"),
      asset: await get("/_next/static/chunks/a.js"),
      api: await get("/api/v1/stories/a"),
      "404": await get("/truyen/khong-co"),
      blocked: await get("/api/revalidate", { method: "POST" }),
      "401": await get("/", { auth: false }),
      robots: await get("/robots.txt", { auth: false }),
    };
    expect(responses.hit.cache).toBe("HIT");
    for (const [name, { headers }] of Object.entries(responses)) {
      expect(headers["x-robots-tag"], name).toBe("noindex, nofollow");
      expect(headers["strict-transport-security"], name).toBe("max-age=31536000; includeSubDomains");
      expect(headers["x-content-type-options"], name).toBe("nosniff");
      expect(headers["referrer-policy"], name).toBe("strict-origin-when-cross-origin");
      expect(headers["x-frame-options"], name).toBe("DENY");
      expect(headers["permissions-policy"], name).toMatch(/camera=\(\).*microphone=\(\).*geolocation=\(\)/);
      const csp = String(headers["content-security-policy"]);
      for (const rule of ["default-src 'self'", "object-src 'none'", "base-uri 'self'", "frame-ancestors 'none'"]) {
        expect(csp, name).toContain(rule);
      }
      expect(headers.server ?? "", `${name}: no version number`).not.toMatch(/\d/);
    }
  });

  it("revalidate_blocked_404", async () => {
    for (const url of ["/api/revalidate", "/api/revalidate?x=1", "/api/revalidate/", "/api//revalidate", "/api/%72evalidate"]) {
      for (const method of ["GET", "POST"]) expect((await get(url, { method })).status, `${method} ${url}`).toBe(404);
      expect((await refresh(url)).status, `refresh listener ${url}`).toBe(404);
    }
    expect(web.filter((r) => r.url.includes("evalidate"))).toEqual([]);
  });

  it("miss_then_hit", async () => {
    const url = "/truyen/mot/chuong-1";
    const first = await get(url, { headers: BROWSER });
    const second = await get(url, { headers: BROWSER });
    expect([first.status, first.cache, second.status, second.cache]).toEqual([200, "MISS", 200, "HIT"]);
    expect(second.text).toBe(first.text);
    expect(webCalls(url)).toBe(1);
  });

  it("ttl_by_page_class", async () => {
    pages.set("/truyen/het/chuong-9", { status: 404 });
    pages.set("/truyen/go-bo", { status: 410 });
    const expected: Record<string, number> = {
      "/truyen/hai/chuong-12": 3600,
      "/truyen/hai": 600,
      "/bang-xep-hang": 600,
      "/": 60,
      "/tim-kiem?q=a": 60,
      "/truyen/het/chuong-9": 10,
      "/truyen/go-bo": 10,
    };
    for (const url of Object.keys(expected)) await get(url, { headers: GZIP });
    const actual = Object.fromEntries(Object.keys(expected).map((url) => [url, stored(url).map((s) => s.ttl)]));
    // Next.js says one year; the time in nginx is decided here. One second of rounding.
    for (const [url, ttl] of Object.entries(expected)) {
      expect(actual[url]?.length, `${url}: ${JSON.stringify(actual[url])}`).toBe(1);
      expect(Math.abs((actual[url]?.[0] ?? 0) - ttl), `${url}: ${actual[url]}`).toBeLessThanOrEqual(1);
    }
  });

  it("one_copy_per_page", async () => {
    for (const [first, others] of [
      ["browser", ["gzip", "plain"]],
      ["plain", ["browser", "gzip"]],
    ] as const) {
      const url = `/truyen/mot-ban-${first}`;
      expect((await get(url, { headers: clients[first] })).cache).toBe("MISS");
      for (const other of others) expect((await get(url, { headers: clients[other] })).cache, other).toBe("HIT");
      expect(stored(url).length).toBe(1);
      expect(webCalls(url)).toBe(1);
    }
  });

  it("hidden_chapter_gone_with_any_query", async () => {
    const url = "/truyen/an/chuong-7";
    const queries = ["", "?utm_source=zalo", "?fbclid=abc", "?chuong=8", "?_rsc=abc", "?"];
    pages.set(url, { body: "sẽ bị ẩn" });
    for (const query of queries) expect((await get(url + query)).text, query).toBe("sẽ bị ẩn");
    pages.set(url, { status: 404, body: "không còn" });
    expect((await refresh(url)).status).toBe(404);
    for (const query of [...queries, "?moi=1"]) {
      for (const [name, headers] of Object.entries(clients)) {
        const res = await get(url + query, { headers });
        expect([query, name, res.status, res.text]).toEqual([query, name, 404, "không còn"]);
      }
    }
    const seen = web.filter((r) => r.url.startsWith(url)).map((r) => r.url);
    expect(seen, "the first visit and the refresh; web sees no query").toEqual([url, url]);
  });

  it("other_spellings_have_no_copy", async () => {
    for (const [odd, plain] of [
      ["/truyen/kieu-a/chuong-%37", "/truyen/kieu-a/chuong-7"],
      ["/truyen/kieu-b%2Fchuong-7", "/truyen/kieu-b/chuong-7"],
      ["/truyen//kieu-c/chuong-7", "/truyen/kieu-c/chuong-7"],
      ["/truyen/./kieu-d", "/truyen/kieu-d"],
      ["/truyen/kieu-%65?a=b", "/truyen/kieu-e"],
      ["/_next/static/chunks%2Fkieu.js", "/_next/static/chunks/kieu.js"],
    ] as const) {
      pages.set(odd, { status: 404, body: "địa chỉ lạ" });
      pages.set(plain, { body: "trang đúng" });
      const before = web.length;
      await get(odd);
      const page = await get(plain);
      expect([page.status, page.text], `after ${odd}`).toEqual([200, "trang đúng"]);
      expect(new Set(web.slice(before).map((r) => r.url)), `web never sees ${odd}`).toEqual(new Set([plain]));
      expect(stored(plain).length, plain).toBe(1);
    }
  });

  it("search_queries_stay_separate", async () => {
    for (const [one, two] of [
      ["/tim-kiem?q=kiem", "/tim-kiem?q=tien"],
      ["/bang-xep-hang?ky=tuan", "/bang-xep-hang?ky=thang"],
    ] as const) {
      pages.set(one, { body: `kết quả ${one}` });
      pages.set(two, { body: `kết quả ${two}` });
      for (const cache of ["MISS", "HIT"]) {
        for (const url of [one, two]) {
          const res = await get(url);
          expect([url, res.cache, res.text]).toEqual([url, cache, `kết quả ${url}`]);
        }
      }
    }
  });

  it("asset_query_reaches_web_once", async () => {
    const url = "/_next/static/chunks/query.js";
    for (let i = 0; i < 50; i++) expect((await get(`${url}?x=${i}`)).status).toBe(200);
    expect(web.filter((r) => r.url.startsWith(url)).map((r) => r.url)).toEqual([url]);
  });

  it("zone_sizes_and_timeouts", () => {
    const zones = [...effective.matchAll(/^\s*proxy_cache_path\s+[^;]*;/gm)].map((m) => m[0]);
    for (const name of ["vocuc_micro", "vocuc_assets"]) {
      const zone = zones.find((z) => z.includes(`keys_zone=${name}:`)) ?? "";
      expect(zone, `${name} must not fill the disk`).toMatch(/\smax_size=\d+[mg]\b/i);
    }
    const micro = zones.find((z) => z.includes("keys_zone=vocuc_micro:")) ?? "";
    expect(micro, "an unread chapter is kept").toMatch(/\sinactive=(24h|1d)\b/);
    expect(effective).toMatch(/^\s*proxy_connect_timeout\s+2s?;/m);
  });

  it("compressed_hit_passthrough", async () => {
    const url = "/truyen/nen";
    pages.set(url, { body: "Xin chào bạn đọc. ".repeat(300) });
    const original = zlib.gzipSync(Buffer.from("Xin chào bạn đọc. ".repeat(300)), { level: 9 });
    await get(url, { headers: GZIP });
    const packed = await get(url, { headers: GZIP });
    expect([packed.cache, packed.headers["content-encoding"]]).toEqual(["HIT", "gzip"]);
    expect(packed.raw.equals(original), "not compressed a second time").toBe(true);
    const plain = await get(url);
    expect([plain.cache, plain.headers["content-encoding"]]).toEqual(["HIT", undefined]);
    expect(plain.raw.toString("utf8")).toBe("Xin chào bạn đọc. ".repeat(300));
  });

  it("session_cookie_bypass", async () => {
    const url = "/truyen/ba";
    const session = { cookie: "theme=dark; __Host-vc_session=abc" };
    pages.set(url, { body: "trang riêng" });
    expect((await get(url, { headers: session })).cache).toBe("BYPASS");
    expect(stored(url), "a member's page is never stored").toEqual([]);
    pages.set(url, { body: "trang chung" });
    expect((await get(url)).cache).toBe("MISS");
    pages.set(url, { body: "trang riêng" });
    expect((await get(url, { headers: session })).text).toBe("trang riêng");
    expect((await get(url, { headers: { cookie: "theme=dark" } })).text).toBe("trang chung");
  });

  it("rsc_never_cached", async () => {
    const url = "/truyen/bon";
    const rsc = await get(url, { headers: { rsc: "1" } });
    expect(rsc.text).toContain("RSC-PAYLOAD");
    expect(stored(url)).toEqual([]);
    const page = await get(url);
    expect([page.cache, page.headers["content-type"]]).toEqual(["MISS", "text/html; charset=utf-8"]);
    expect((await get(url, { headers: { rsc: "1" } })).text, "never answered from the page cache").toContain("RSC-PAYLOAD");
    expect((await get(url)).text).toContain("<html>");
    // Next.js redirects an RSC request that has lost its `_rsc` query.
    const navigation = await get(`${url}?_rsc=abc`, { headers: { rsc: "1" } });
    expect(navigation.text).toContain("RSC-PAYLOAD");
    expect(web.at(-1)?.url).toBe(`${url}?_rsc=abc`);
    expect((await get(`${url}?_rsc=abc`)).text).toContain("<html>");
  });

  it("private_and_error_answers_not_stored", async () => {
    pages.set("/ca-nhan", { headers: { "cache-control": PRIVATE } });
    pages.set("/dat-cookie", { headers: { "set-cookie": "a=b" } });
    pages.set("/truyen/loi", { status: 500 });
    for (const url of ["/ca-nhan", "/dat-cookie", "/truyen/loi"]) {
      await get(url);
      expect((await get(url)).cache, url).not.toBe("HIT");
      expect(webCalls(url), url).toBe(2);
      expect(stored(url), url).toEqual([]);
    }
  });

  it("cache_lock_single_upstream", async () => {
    const url = "/truyen/nam/chuong-1";
    pages.set(url, { delayMs: 1_500 });
    const all = await Promise.all(Array.from({ length: 200 }, () => get(url, { headers: BROWSER })));
    expect(new Set(all.map((r) => r.status))).toEqual(new Set([200]));
    expect(webCalls(url)).toBe(1);
  });

  it("refresh_replaces_cached", async () => {
    const url = "/truyen/sau/chuong-3";
    pages.set(url, { body: "bản 0" });
    for (const headers of Object.values(clients)) await get(url, { headers });
    for (const version of ["bản 1", "bản 2"]) {
      pages.set(url, { body: version });
      expect((await get(url)).text, "nothing changes before the refresh").not.toBe(version);
      const calls = webCalls(url);
      expect((await refresh(url)).status).toBe(200);
      expect(webCalls(url)).toBe(calls + 1);
      for (const [name, headers] of Object.entries(clients)) {
        const res = await get(url, { headers });
        expect([name, res.cache, res.text]).toEqual([name, "HIT", version]);
      }
      expect(webCalls(url)).toBe(calls + 1);
    }
    const ttl = stored(url)[0]?.ttl ?? 0;
    expect(Math.abs(ttl - 3600), "a refreshed page keeps the time of its class").toBeLessThanOrEqual(1);
  });

  it("hidden_page_replaced_by_404", async () => {
    // Next.js may mark a 404 as private; the old page must disappear all the same.
    for (const cacheControl of ["s-maxage=60, stale-while-revalidate=31535940", PRIVATE]) {
      const url = `/truyen/bay/chuong-${cacheControl.length}`;
      pages.set(url, { body: "sẽ bị ẩn" });
      for (const headers of Object.values(clients)) await get(url, { headers });
      await refresh(url);
      pages.set(url, { status: 404, body: "không còn", headers: { "cache-control": cacheControl } });
      expect((await refresh(url)).status).toBe(404);
      for (const [name, headers] of Object.entries(clients)) {
        const res = await get(url, { headers });
        expect([name, res.status, res.text], cacheControl).toEqual([name, 404, "không còn"]);
      }
    }
  });

  it("failed_refresh_keeps_page", async () => {
    const url = "/truyen/tam/chuong-1";
    pages.set(url, { body: "bản tốt" });
    await get(url);
    pages.set(url, { status: 500, body: "lỗi", headers: { "cache-control": PRIVATE } });
    expect((await refresh(url)).status, "the worker must see the failure and retry").toBe(500);
    const reader = await get(url);
    expect([reader.status, reader.cache, reader.text]).toEqual([200, "HIT", "bản tốt"]);
  });

  it("refresh_never_stores_personal_or_rsc", async () => {
    const url = "/truyen/chin";
    const res = await refresh(url, { rsc: "1", cookie: "__Host-vc_session=abc" });
    expect(res.text).toContain("<html>");
    const seen = web.filter((r) => r.url === url).at(-1);
    expect([seen?.headers.rsc, seen?.headers.cookie]).toEqual([undefined, undefined]);
    expect((await get(url)).cache).toBe("HIT");
  });

  it("refresh_listener_network_only", async () => {
    const url = "/truyen/muoi";
    expect((await refresh(url, {}, "127.0.0.2")).status).toBe(403);
    expect(webCalls(url)).toBe(0);
    expect((await refresh(url)).status, "no password from the allowed address").toBe(200);
  });

  it("refresh_not_limited", async () => {
    const urls = Array.from({ length: 100 }, (_, i) => `/truyen/lam-moi/chuong-${i + 1}`);
    const all = await Promise.all(urls.map((url) => refresh(url)));
    expect(all.filter((r) => r.status !== 200).map((r) => r.status)).toEqual([]);
  });

  it("upstream_sees_real_client", async () => {
    const forged = { "x-real-ip": "203.0.113.9", "x-forwarded-for": "203.0.113.9", "x-request-id": "forged" };
    await get("/api/v1/stories/ip", { headers: forged });
    await get("/truyen/ip", { headers: forged });
    for (const seen of [api.at(-1), web.at(-1)]) {
      expect(seen?.headers["x-real-ip"]).toBe("127.0.0.1");
      expect(seen?.headers["x-forwarded-for"] ?? "127.0.0.1").toBe("127.0.0.1");
      expect(seen?.headers["x-request-id"]).toMatch(/^[0-9a-f]{32}$/);
      expect(seen?.headers.host).toBe(HOST);
    }
    await refresh("/truyen/ip");
    expect(web.at(-1)?.headers.host, "both listeners ask for the same site").toBe(HOST);
  });

  it("api_not_cached", async () => {
    const url = "/api/v1/stories/moi";
    await get(url);
    await get(url);
    expect(api.filter((r) => r.url === url).length).toBe(2);
    const beacon = await get("/api/v1/reads", { method: "POST", body: "{}" });
    expect(beacon.status).toBe(204);
    expect(String(beacon.headers["set-cookie"])).toContain("vc_dev=");
  });

  it("page_limit_per_address", async () => {
    await get("/truyen/gioi-han");
    const started = Date.now();
    const all = await Promise.all(Array.from({ length: 90 }, () => get("/truyen/gioi-han", { limited: true, from: "127.0.0.11" })));
    expect(Date.now() - started, "a burst is served at once, not queued").toBeLessThan(5_000);
    const passed = all.filter((r) => r.status === 200).length;
    expect(passed).toBeGreaterThanOrEqual(60);
    expect(passed).toBeLessThan(90);
    expect(all.filter((r) => r.status === 429).length).toBe(90 - passed);
  });

  it("asset_limit_is_generous", async () => {
    // Kept connections make this fast enough to pass the rate; 90 stays below the connection limit.
    const agent = new https.Agent({ keepAlive: true, maxSockets: 90 });
    const load = (count: number, from: string) =>
      Promise.all(Array.from({ length: count }, (_, i) => get(`/_next/static/chunks/${i % 5}.js`, { limited: true, from, agent })));
    try {
      const reader = await load(300, "127.0.0.12");
      expect(new Set(reader.map((r) => r.status)), "one page loads many files").toEqual(new Set([200]));
      const loop = await load(3_000, "127.0.0.15");
      expect(new Set(loop.map((r) => r.status)), "a loop is stopped").toEqual(new Set([200, 429]));
    } finally {
      agent.destroy();
    }
  });

  it("old_release_files_survive_a_deploy", async () => {
    const url = "/_next/static/chunks/old-release.js";
    pages.set(url, { body: "old release", headers: { "content-type": "application/javascript" } });
    expect((await get(url, { headers: BROWSER })).text).toBe("old release");
    pages.set(url, { status: 404, body: "gone" }); // the new container does not have this file
    for (const [name, headers] of Object.entries(clients)) {
      const again = await get(url, { headers });
      expect([again.status, again.cache, again.text], name).toEqual([200, "HIT", "old release"]);
    }
    const [file] = stored(url);
    expect(file?.ttl, "seconds").toBeGreaterThanOrEqual(7 * 86_400);
    const zones = [...effective.matchAll(/^\s*proxy_cache_path\s+[^;]*;/gm)].map((m) => m[0]);
    const assets = zones.find((z) => /keys_zone=vocuc_assets:/.test(z)) ?? "";
    expect(assets, "a zone of its own").toMatch(/inactive=([7-9]|[1-9]\d+)d/);
  });

  it("write_limit_per_address", async () => {
    const all = await Promise.all(
      Array.from({ length: 40 }, () => get("/api/v1/reads", { method: "POST", body: "{}", limited: true, from: "127.0.0.13" })),
    );
    const passed = all.filter((r) => r.status === 204).length;
    expect(passed).toBeGreaterThanOrEqual(10);
    expect(passed).toBeLessThan(25);
    expect(all.filter((r) => r.status === 429).length).toBe(40 - passed);
  });

  it("load_test_key_lifts_limits", async () => {
    const url = "/truyen/tai";
    const keyed = await Promise.all(Array.from({ length: 150 }, () => get(url)));
    expect(new Set(keyed.map((r) => r.status))).toEqual(new Set([200]));
    const wrong = { "x-vocuc-load-test": crypto.randomUUID() };
    const guessed = await Promise.all(Array.from({ length: 120 }, () => get(url, { limited: true, headers: wrong, from: "127.0.0.14" })));
    expect(guessed.some((r) => r.status === 429)).toBe(true);
    const seen = web.filter((r) => r.url === url).at(-1);
    expect(seen?.headers["x-vocuc-load-test"], "the key stays in nginx").toBeUndefined();
  });

  it("stale_when_web_fails", async () => {
    await new Promise((resolve) => setTimeout(resolve, Math.max(0, staleReadyAt - Date.now())));
    pages.set("/moi-cap-nhat", { status: 500, body: "lỗi", headers: { "cache-control": PRIVATE } });
    const res = await get("/moi-cap-nhat", { headers: BROWSER });
    expect([res.status, res.cache], "an expired page is better than an error").toEqual([200, "STALE"]);
  }, 90_000);

  it("stale_when_web_hangs", async () => {
    await new Promise((resolve) => setTimeout(resolve, Math.max(0, staleReadyAt - Date.now())));
    pages.set("/the-loai", { hang: true });
    const started = Date.now();
    const res = await get("/the-loai", { headers: BROWSER });
    expect([res.status, res.cache]).toEqual([200, "STALE"]);
    expect(Date.now() - started, "milliseconds until the old page came").toBeLessThan(15_000);
  }, 150_000);

  // Last: the web server stops here and does not come back.
  it("web_down_stale_or_maintenance", async () => {
    const cached = "/truyen/con-song";
    await get(cached);
    await close(webServer);
    for (const headers of Object.values(clients)) {
      const old = await get("/moi-cap-nhat", { headers });
      expect([old.status, old.cache]).toEqual([200, "STALE"]);
    }
    expect((await get(cached)).status).toBe(200);
    const down = await get("/truyen/chua-tung-doc");
    expect(down.status).toBeGreaterThanOrEqual(502);
    expect(down.status).toBeLessThanOrEqual(504);
    expect(down.text).toBe(fs.readFileSync(path.join(source, "maintenance.html"), "utf8"));
    expect(down.text).toMatch(/<html[^>]*lang="vi"/);
    expect(down.text, "no other file is needed").not.toMatch(/<(script|link|img)[^>]+(src|href)=/);
    expect(down.headers["x-robots-tag"]).toBe("noindex, nofollow");
    expect(down.headers["cache-control"] ?? "").toContain("no-store");
    expect((await get("/api/v1/stories/a")).status, "the API still answers").toBe(200);
  });
});
