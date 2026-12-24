/**
 * M0-21, the coder's own tests: attempts to get around the server block. The acceptance tests are
 * in nginx.test.ts; both files need Docker and the same ports, so vitest runs them one by one.
 * Never run them on the shared server.
 */
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import https from "node:https";
import os from "node:os";
import path from "node:path";
import { afterAll, beforeAll, describe, expect, it } from "vitest";

const NAME = `vocuc-own-m0-21-${process.pid}`;
const HOST = "thuvienvocuc.duckdns.org";
const AUTH = `Basic ${Buffer.from("owner:only-a-test").toString("base64")}`;
const LOAD_KEY = "own-load-test-key";
const source = path.join(process.env.VOCUC_REPO_ROOT ?? path.resolve(process.cwd(), ".."), "deploy/nginx");

interface Page {
  status?: number;
  body?: string;
  headers?: Record<string, string>;
}

interface Seen {
  method: string;
  url: string;
  headers: http.IncomingHttpHeaders;
}

interface Answer {
  status: number;
  headers: http.IncomingHttpHeaders;
  text: string;
  cache: string;
}

const pages = new Map<string, Page>();
const web: Seen[] = [];
const api: Seen[] = [];

/** Stricter than Next.js on purpose: every RSC header, whatever its value, changes the answer. */
const webServer = http.createServer((req, res) => {
  const url = req.url ?? "";
  web.push({ method: req.method ?? "", url, headers: req.headers });
  const page = pages.get(url) ?? {};
  res.writeHead(page.status ?? 200, { "content-type": "text/html", ...page.headers });
  res.end(req.headers.rsc === undefined ? (page.body ?? "PAGE") : "RSC-PAYLOAD");
});

const apiServer = http.createServer((req, res) => {
  api.push({ method: req.method ?? "", url: req.url ?? "", headers: req.headers });
  req.resume();
  req.on("end", () => res.end("{}"));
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

function send(options: https.RequestOptions, secure: boolean, body?: string): Promise<Answer> {
  return new Promise((resolve, reject) => {
    const req = (secure ? https : http).request({ host: "127.0.0.1", agent: false, ...options }, (res) => {
      const chunks: Buffer[] = [];
      res.on("data", (chunk: Buffer) => chunks.push(chunk));
      res.on("end", () => {
        const cache = String(res.headers["x-cache-status"] ?? "");
        resolve({ status: res.statusCode ?? 0, headers: res.headers, text: Buffer.concat(chunks).toString(), cache });
      });
    });
    req.on("error", reject);
    req.end(body);
  });
}

function get(url: string, headers: Record<string, string> = {}, method = "GET", body?: string): Promise<Answer> {
  const all = { host: HOST, authorization: AUTH, "x-vocuc-load-test": LOAD_KEY, ...headers };
  return send({ port: 443, servername: HOST, rejectUnauthorized: false, path: url, method, headers: all }, true, body);
}

const refresh = (url: string) => send({ port: 8008, path: url }, false);

const docker = (args: string[], timeout = 60_000) => spawnSync("docker", args, { timeout, encoding: "utf8" });

function openssl(args: string[]): string {
  const res = spawnSync("openssl", args, { encoding: "utf8" });
  if (res.status !== 0) throw new Error(res.stderr);
  return res.stdout.trim();
}

let work = "";

beforeAll(async () => {
  work = fs.mkdtempSync(path.join(os.tmpdir(), "vocuc-nginx-own-"));
  fs.chmodSync(work, 0o755);
  const cert = path.join(work, "letsencrypt/live", HOST);
  const site = path.join(work, "vocuc");
  fs.mkdirSync(cert, { recursive: true });
  fs.mkdirSync(site);
  openssl([
    ...["req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "2", "-subj", `/CN=${HOST}`],
    ...["-keyout", path.join(cert, "privkey.pem"), "-out", path.join(cert, "fullchain.pem")],
  ]);
  fs.writeFileSync(path.join(site, "htpasswd"), `owner:${openssl(["passwd", "-apr1", "only-a-test"])}\n`);
  fs.writeFileSync(path.join(site, "refresh-listen.conf"), "listen 127.0.0.1:8008;\nallow 127.0.0.1;\n");
  fs.writeFileSync(path.join(site, "load-test-key.conf"), `"${LOAD_KEY}" "";\n`);
  fs.copyFileSync(path.join(source, "maintenance.html"), path.join(site, "maintenance.html"));
  // Only the address these tests use: GitHub's runners have a proxy on 127.0.0.2:443 (see nginx.test.ts).
  let local = fs.readFileSync(path.join(source, `${HOST}.conf`), "utf8");
  for (const [line, only] of [
    ["listen 80;", "listen 127.0.0.1:80;"],
    ["listen 443 ssl http2;", "listen 127.0.0.1:443 ssl http2;"],
  ]) {
    expect(local.split(line).length - 1, `"${line}" exactly once in the site file`).toBe(1);
    local = local.replace(line, only);
  }
  fs.writeFileSync(path.join(work, "site.conf"), local);
  await listen(webServer, 3000);
  await listen(apiServer, 8080);
  const mounts = [
    `${work}/site.conf:/etc/nginx/conf.d/${HOST}.conf:ro`,
    `${work}/letsencrypt:/etc/letsencrypt:ro`,
    `${site}:/etc/nginx/vocuc:ro`,
    "/dev/null:/etc/nginx/conf.d/default.conf:ro",
  ].flatMap((m) => ["-v", m]);
  docker(["pull", "-q", "nginx:1.20"], 180_000);
  const started = docker(["run", "-d", "--name", NAME, "--network", "host", ...mounts, "nginx:1.20"]);
  expect(started.status, started.stderr).toBe(0);
  for (let i = 0; ; i++) {
    const up = await get("/robots.txt").then(
      () => true,
      () => false,
    );
    if (up) break;
    if (i === 50) {
      const ports = spawnSync("sudo", ["-n", "ss", "-ltnp"], { encoding: "utf8" }).stdout;
      throw new Error(`nginx did not start: ${docker(["logs", NAME]).stderr}\nports in use:\n${ports}`);
    }
    await new Promise((resolve) => setTimeout(resolve, 200));
  }
}, 300_000);

afterAll(async () => {
  docker(["rm", "-f", NAME]);
  for (const server of [webServer, apiServer]) if (server.listening) await close(server);
  if (work) fs.rmSync(work, { recursive: true, force: true });
}, 60_000);

describe("nginx hardening", () => {
  it("odd_rsc_values_never_poison_a_page", async () => {
    // For proxy_no_cache, "0" and an empty value mean "store it".
    for (const [i, value] of ["0", "", "2", "true"].entries()) {
      for (const url of [`/truyen/rsc-${i}`, `/truyen/rsc-${i}/chuong-1`, `/the-loai/rsc-${i}`, `/_next/static/rsc-${i}.js`]) {
        expect((await get(url, { rsc: value })).text, `${url} RSC: "${value}"`).toBe("PAGE");
        expect((await get(url)).text, url).toBe("PAGE");
      }
    }
    const asset = "/_next/static/rsc.js";
    await get(asset, { rsc: "1" });
    expect((await get(asset)).text).toBe("PAGE");
  });

  it("any_cookie_that_names_the_session_skips_the_cache", async () => {
    const url = "/truyen/cookie";
    await get(url);
    for (const cookie of ["__Host-vc_session=", "__Host-vc_session=0", "a=b;__Host-vc_session=x", "__Host-vc_session"]) {
      expect((await get(url, { cookie })).cache, cookie).toBe("BYPASS");
    }
    expect((await get(url, { cookie: "__Host-vc_csrf=x" })).cache).toBe("HIT");
  });

  it("forged_headers_do_not_reach_the_servers", async () => {
    const forged = {
      "x-real-ip": "203.0.113.9",
      "x-forwarded-for": "203.0.113.9, 203.0.113.10",
      "x-forwarded-host": "evil.example",
      "x-forwarded-proto": "http",
      "x-forwarded-port": "81",
      forwarded: "for=203.0.113.9;host=evil.example",
      x_real_ip: "203.0.113.9",
      host: "evil.example",
    };
    for (const url of ["/truyen/gia-mao", "/the-loai/gia-mao", "/_next/static/gia-mao.js", "/api/v1/gia-mao"]) {
      expect((await get(url, forged)).status, url).toBe(200);
      const seen = (url.startsWith("/api/") ? api : web).at(-1);
      expect(seen?.url).toBe(url);
      expect(JSON.stringify(seen?.headers), url).not.toMatch(/203\.0\.113|evil\.example|only-a-test|load-test/);
      expect(seen?.headers).toMatchObject({ host: HOST, "x-forwarded-proto": "https", "x-forwarded-host": HOST });
      for (const name of ["authorization", "forwarded", "x-forwarded-port", "x_real_ip"]) {
        expect(seen?.headers[name], `${url} ${name}`).toBeUndefined();
      }
    }
  });

  it("no_spelling_reaches_the_revalidation_route", async () => {
    const before = web.length;
    for (const url of [
      "/api/revalidate.rsc",
      "/api/revalidate%20",
      "/api/revalidate%3Fx",
      "/api/revalidate#x",
      "/api/revalidate;x",
      "/api/./revalidate",
      "/x/../api/revalidate",
      "/x/%2e%2e/api/revalidate",
      "/_next/static/../../api/revalidate",
      "/_next/static/%2e%2e%2f%2e%2e%2fapi%2frevalidate",
      "/api/v1/../revalidate",
      "/api%2Frevalidate",
      "///api///revalidate",
      `http://${HOST}/api/revalidate`,
    ]) {
      expect((await get(url, { authorization: AUTH }, "POST", "{}")).status, url).toBe(404);
      expect((await refresh(url)).status, `refresh listener ${url}`).toBe(404);
    }
    expect(web.slice(before)).toEqual([]);
    // These are other addresses for nginx. Web gets them as they came, and never with a secret.
    for (const url of ["/api\\revalidate", "/api/%2572evalidate", "/API/revalidate"]) {
      await get(url, { authorization: "Bearer guessed" }, "POST", "{}");
      await get(url, {}, "POST", "{}");
    }
    for (const seen of web.slice(before)) {
      expect(seen.url).not.toMatch(/^\/api\/revalidate/);
      expect(seen.headers.authorization).toBeUndefined();
    }
  });

  it("decoded_line_breaks_never_reach_web", async () => {
    const before = web.length;
    for (const url of [
      "/_next/static/a%0d%0aX-Evil:%20y.js",
      "/_next/static/a%20HTTP/1.1%0d%0aX-Evil:%20y",
      "/truyen/xuong-dong%0a",
      "/truyen/xuong-dong/chuong-1%0a",
    ]) {
      pages.set(url, { status: 404, body: "odd" });
      await get(url);
    }
    const seen = web.slice(before);
    expect(seen.map((r) => r.url)).toEqual([
      "/_next/static/a%0d%0aX-Evil:%20y.js",
      "/_next/static/a%20HTTP/1.1%0d%0aX-Evil:%20y",
      "/truyen/xuong-dong%0a",
      "/truyen/xuong-dong/chuong-1%0a",
    ]);
    expect(seen.some((r) => "x-evil" in r.headers)).toBe(false);
    expect((await get("/truyen/xuong-dong")).text).toBe("PAGE");
  });

  it("dynamic_route_files_are_assets", async () => {
    const url = "/_next/static/chunks/app/truyen/%5Bstory%5D/(x)/page-1a.js";
    await get(url);
    expect((await get(`${url}?v=1`)).cache).toBe("HIT");
  });

  it("a_member_gets_old_files_and_a_missing_file_is_not_stored", async () => {
    const old = "/_next/static/old.js";
    pages.set(old, { body: "old" });
    await get(old);
    pages.set(old, { status: 404, body: "gone" });
    const member = await get(old, { cookie: "__Host-vc_session=x" });
    expect([member.cache, member.text]).toEqual(["HIT", "old"]);
    const early = "/_next/static/early.js";
    pages.set(early, { status: 404 });
    expect((await get(early)).status).toBe(404);
    pages.set(early, { body: "new" });
    expect((await get(early)).text, "the new container is up").toBe("new");
  });

  it("web_cannot_change_times_or_security_headers", async () => {
    const url = "/truyen/tieu-de";
    const headers = {
      "x-accel-expires": "0",
      "x-frame-options": "SAMEORIGIN",
      "content-security-policy": "default-src *",
      "x-robots-tag": "all",
      "x-powered-by": "Next.js",
      link: `</a.css>; rel=preload; as=style, ${"x".repeat(6_000)}`,
    };
    pages.set(url, { headers });
    expect((await get(url)).status, "6 kB of preload links").toBe(200);
    const hit = await get(url);
    expect(hit.cache).toBe("HIT");
    expect(hit.headers["x-frame-options"]).toBe("DENY");
    expect(hit.headers["x-robots-tag"]).toBe("noindex, nofollow");
    expect(hit.headers["content-security-policy"]).not.toContain("default-src *");
    expect(hit.headers["x-powered-by"]).toBeUndefined();
  });

  it("refusals_of_nginx_carry_the_headers", async () => {
    const tooBig = await get("/api/v1/reads", {}, "POST", "x".repeat(1_100_000)).catch(() => undefined);
    const many = await Promise.all(Array.from({ length: 90 }, () => get("/robots", { "x-vocuc-load-test": "" })));
    const limited = many.find((r) => r.status === 429);
    const redirect = await get("/api/v1", { host: "evil.example" });
    expect(redirect.headers.location, "no foreign name in a redirect").toBe("/api/v1/");
    expect(limited, "90 at once").toBeDefined();
    for (const res of [tooBig, limited, redirect]) {
      if (!res) continue; // nginx may close the connection before the client has sent everything
      expect(res.headers["x-robots-tag"], String(res.status)).toBe("noindex, nofollow");
      expect(res.headers["x-frame-options"], String(res.status)).toBe("DENY");
      expect(res.headers.server, String(res.status)).toBe("nginx");
    }
    expect(api.some((r) => Number(r.headers["content-length"]) > 1_048_576)).toBe(false);
  });

  // Last: the servers stop here.
  it("maintenance_page_answers_a_post_too", async () => {
    await close(webServer);
    await close(apiServer);
    for (const url of ["/dang-nhap", "/api/v1/reads"]) {
      const res = await get(url, {}, "POST", "{}");
      expect([url, res.status, res.headers["cache-control"]]).toEqual([url, 502, "no-store"]);
      expect(res.text).toBe(fs.readFileSync(path.join(source, "maintenance.html"), "utf8"));
      expect(res.headers["x-robots-tag"]).toBe("noindex, nofollow");
    }
    expect((await get("/vocuc-maintenance.html")).status, "not an address of the site").toBe(404);
  });
});
