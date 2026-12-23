/** M0-17 "run for real": the standalone production server, with and without a secret. */
import { type ChildProcess, spawn } from "node:child_process";
import { randomBytes } from "node:crypto";
import { createServer, type AddressInfo } from "node:net";
import { expect, test } from "@playwright/test";

const SECRET = randomBytes(32).toString("hex");

let server: ChildProcess | undefined;
let url = "";
let log = "";

async function freePort(): Promise<number> {
  const probe = createServer();
  await new Promise<void>((resolve) => probe.listen(0, "127.0.0.1", resolve));
  const { port } = probe.address() as AddressInfo;
  await new Promise((resolve) => probe.close(resolve));
  return port;
}

async function waitUntilUp(): Promise<void> {
  await expect.poll(() => fetch(url).then((res) => res.status, () => 0), { timeout: 20_000 }).toBe(405);
}

async function start(secret?: string): Promise<void> {
  const port = await freePort();
  url = `http://127.0.0.1:${port}/api/revalidate`;
  log = "";
  const child = spawn(process.execPath, [".next/standalone/server.js"], {
    env: {
      PATH: process.env.PATH,
      NODE_ENV: "production",
      HOSTNAME: "127.0.0.1",
      PORT: String(port),
      REVALIDATE_SECRET: secret,
    },
    stdio: ["ignore", "pipe", "pipe"],
  });
  server = child;
  for (const stream of [child.stdout, child.stderr]) stream.on("data", (chunk) => (log += chunk));
  await waitUntilUp();
}

test.afterEach(async () => {
  const child = server;
  server = undefined;
  if (!child || child.exitCode !== null) return;
  const exited = new Promise((resolve) => child.once("exit", resolve));
  child.kill();
  await exited;
});

async function call(name: string, init: RequestInit): Promise<[number, string]> {
  const res = await fetch(url, init);
  const result: [number, string] = [res.status, await res.text()];
  console.log(`${name}: ${result.join(" ")}`);
  return result;
}

const post = (body: string, secret?: string): RequestInit => ({
  method: "POST",
  headers: { "content-type": "application/json", ...(secret && { authorization: `Bearer ${secret}` }) },
  body,
});

test("revalidate.real_server", async () => {
  await start(SECRET);
  const good = '{"tags":["home","story:0190b5a0-0000-7000-8000-00000000000c"]}';
  const unauthorized = [401, '{"error":"unauthorized"}'];
  expect(await call("right secret", post(good, SECRET))).toEqual([200, '{"revalidated":2}']);
  expect(await call("wrong secret", post(good, "wrong"))).toEqual(unauthorized);
  expect(await call("no secret", post(good))).toEqual(unauthorized);
  expect(await call("bad tag", post('{"tags":["home","../x"]}', SECRET))).toEqual([
    422,
    '{"error":"invalid_tags","bad":["../x"]}',
  ]);
  const invalid = [422, '{"error":"invalid_tags","bad":[]}'];
  expect(await call("not JSON", post("{", SECRET))).toEqual(invalid);
  for (const method of ["GET", "HEAD", "PUT", "PATCH", "DELETE", "OPTIONS"]) {
    expect((await call(method, { method }))[0], method).toBe(405);
  }
  // Last: the server stops reading and closes this connection, so the next request needs a new one.
  expect(await call("9 KB body", post(" ".repeat(9 * 1024), SECRET))).toEqual(invalid);
  await waitUntilUp();
  await expect.poll(() => log).toMatch(/^revalidate: 2 tags in \d+ms$/m);
  console.log(`server log:\n${log}`);
  expect(log).not.toContain(SECRET);
  expect(log).not.toContain("../x");
});

test("revalidate.real_server_without_secret", async () => {
  await start();
  expect(await call("not configured", post('{"tags":["home"]}', "undefined"))).toEqual([
    503,
    '{"error":"revalidate.disabled"}',
  ]);
});
