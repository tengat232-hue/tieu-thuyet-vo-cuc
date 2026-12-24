// `just load-smoke`: every scenario with 5 users for 30 s against the stack on this machine (see README.md).
import { spawn } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { samplesFromK6 } from "./verdict.mjs";

const HERE = path.dirname(fileURLToPath(import.meta.url));
const MANIFEST = path.join(HERE, "seed-manifest.json");
const WEB = local("SMOKE_WEB_URL", "http://127.0.0.1:3000");
const API = local("SMOKE_API_URL", "http://127.0.0.1:8080");
const K6 = process.env.K6 ?? "k6";
/** How to run `vocuc` with the database of the stack; words are separated by spaces. */
const VOCUC = (
  process.env.SMOKE_VOCUC ?? "docker compose --env-file .env.full -f deploy/compose.yml exec -T api vocuc"
).split(" ");
// Invented: only the small proxy below checks them.
const AUTH = "smoke:local";
const KEY = "smoke-key";
// L3 first: it needs chapters that nobody has opened. L4 publishes a chapter.
const SCENARIOS = {
  "l3-cold": ["chapter"],
  "l1-origin-300": ["bot", "chapter", "story"],
  "l2-origin-1000": ["bot", "chapter", "story"],
  "l4-spike": ["chapter"],
  "l5-beacons": ["reads"],
  "l6-restart": ["chapter", "story"],
};

/** Load is sent only to this machine. */
function local(name, fallback) {
  const url = new URL(process.env[name] ?? fallback);
  if (url.protocol !== "http:" || !["127.0.0.1", "localhost"].includes(url.hostname)) {
    throw new Error(`${name} must be an http address on 127.0.0.1 or localhost`);
  }
  return url;
}

/** Runs a program and resolves with its exit code and stdout; its stderr is shown. `stdin` is an open file. */
function run([command, ...args], { env = {}, stdin = "ignore" } = {}) {
  return new Promise((resolve, reject) => {
    const child = spawn(command, args, { env: { ...process.env, ...env }, stdio: [stdin, "pipe", "inherit"] });
    let stdout = "";
    child.stdout.on("data", (chunk) => (stdout += chunk));
    child.on("error", reject);
    child.on("close", (code) => resolve({ code, stdout }));
  });
}

/** nginx in small: one address for web and API, and it refuses requests without the password and the key. */
function proxy() {
  const server = http.createServer((req, res) => {
    const { authorization, "x-vocuc-load-test": key, ...headers } = req.headers;
    if (authorization !== `Basic ${Buffer.from(AUTH).toString("base64")}` || key !== KEY) {
      res.writeHead(401).end();
      return;
    }
    const { hostname, port } = req.url.startsWith("/api/v1/") ? API : WEB;
    const upstream = http.request({ hostname, port, path: req.url, method: req.method, headers }, (answer) => {
      res.writeHead(answer.statusCode, answer.headers);
      answer.pipe(res);
    });
    upstream.on("error", () => (res.headersSent ? res.destroy() : res.writeHead(502).end()));
    req.pipe(upstream);
  });
  return new Promise((resolve) => server.listen(0, "127.0.0.1", () => resolve(server)));
}

/** The stories of the stack. Without a manifest, a small set is stored in the (empty) database. */
async function stories() {
  if (!fs.existsSync(MANIFEST)) {
    const size = ["--stories", "10", "--chapters", "40", "--words", "1000"];
    const { code, stdout } = await run([...VOCUC, "seed", "--test-data", ...size, "--manifest", "-"]);
    if (code !== 0) throw new Error("vocuc seed failed: it needs an empty database and a test VOCUC_PUBLIC_ORIGIN (see load/README.md)");
    fs.writeFileSync(MANIFEST, stdout);
  }
  return JSON.parse(fs.readFileSync(MANIFEST, "utf8")).stories;
}

/** Publishes one chapter. The text goes through stdin, because the container cannot read a file of this machine. */
async function publish(slug, folder) {
  const file = path.join(folder, "chapter.txt");
  fs.writeFileSync(file, "Chương thử tải. ".repeat(500));
  const stdin = fs.openSync(file, "r");
  const args = ["publish", "--story", slug, "--title", "Chương thử tải", "--file", "/dev/stdin"];
  const { code } = await run([...VOCUC, ...args], { stdin });
  fs.closeSync(stdin);
  return code === 0;
}

/** Returns what is wrong, or "" when the scenario ran without an error. */
async function scenario(name, baseUrl, slug, folder) {
  const raw = path.join(folder, `${name}.jsonl`);
  const wait = 10_000;
  const env = {
    BASE_URL: baseUrl,
    BASIC_AUTH: AUTH,
    LOAD_TEST_KEY: KEY,
    CACHE_STATE: name === "l3-cold" ? "cold" : "warm",
    PUBLISH_AT: new Date(Date.now() + wait).toISOString(),
  };
  const flags = ["run", "--quiet", "--no-usage-report", "--vus", "5", "--duration", "30s", "--out", `json=${raw}`];
  const k6 = run([K6, ...flags, path.join(HERE, `${name}.js`)], { env });
  let published = true;
  if (name === "l4-spike") {
    await new Promise((resolve) => setTimeout(resolve, wait));
    published = await publish(slug, folder);
  }
  const { code, stdout } = await k6;
  console.log(`== ${name}: k6 exit code ${code}\n${stdout}`);
  if (!published) return "vocuc publish failed";
  if (code !== 0) return `k6 exit code ${code}`;
  const report = JSON.parse(stdout);
  if (report.requests === 0 || report.failed !== 0) return `${report.failed} of ${report.requests} requests failed`;
  // The verdicts read this file, so every request must have its endpoint.
  const { setup, ...samples } = samplesFromK6(fs.readFileSync(raw, "utf8"));
  const seen = Object.keys(samples).sort().join();
  return seen === SCENARIOS[name].join() ? "" : `samples of ${seen}, expected ${SCENARIOS[name]}`;
}

const ready = await fetch(new URL("/ready", API)).then((r) => r.ok, () => false);
if (!ready) throw new Error(`no API at ${API.origin}: start the stack first (just up-full)`);
const [{ slug }] = await stories();
const known = await fetch(new URL(`/api/v1/stories/${slug}`, API));
if (!known.ok) throw new Error("the stack does not hold the stories of load/seed-manifest.json (see load/README.md)");

const server = await proxy();
const folder = fs.mkdtempSync(path.join(os.tmpdir(), "vocuc-smoke-"));
const wrong = [];
try {
  for (const name of Object.keys(SCENARIOS)) {
    const problem = await scenario(name, `http://127.0.0.1:${server.address().port}`, slug, folder);
    if (problem) wrong.push(`${name}: ${problem}`);
  }
} finally {
  server.close();
  fs.rmSync(folder, { recursive: true, force: true });
}
console.log(wrong.length === 0 ? "load-smoke: 6 of 6 scenarios without an error" : `load-smoke FAILED\n${wrong.join("\n")}`);
process.exitCode = wrong.length === 0 ? 0 : 1;
