/**
 * The whole stack of M0-20, started for the checkpoints IC-2 and IC-3.
 * Written by the chief engineer (ADR-048). PROTECTED: a module branch must not change it.
 * Needs Docker, `just` and about 6 GB of memory. Never run it on the shared server.
 */
import { spawnSync } from "node:child_process";
import { randomBytes } from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { setTimeout as sleep } from "node:timers/promises";

const root = process.env.VOCUC_REPO_ROOT ?? path.resolve(process.cwd(), "..");
const envFile = path.join(root, ".env.full");
const kept = path.join(root, ".env.full.before-test");

/** One line of the request log of the API (M0-06). */
export interface ApiRequest {
  method: string;
  route: string;
  status: number;
  has_cookie: boolean;
}

export function run(cmd: string, args: string[], timeout = 120_000): string {
  const env = { PATH: process.env.PATH, HOME: process.env.HOME } as unknown as NodeJS.ProcessEnv;
  const p = spawnSync(cmd, args, { cwd: root, env, timeout, encoding: "utf8", maxBuffer: 256 * 1024 * 1024 });
  if (p.status === 0) return p.stdout.trim();
  throw new Error(`${cmd} ${args.join(" ")}\n${p.stdout?.slice(-4000)}\n${p.stderr?.slice(-4000)}\n${p.error ?? ""}`);
}

export const compose = (args: string[], timeout?: number) =>
  run("docker", ["compose", "--env-file", envFile, "-f", "deploy/compose.yml", ...args], timeout);

export const sql = (text: string) =>
  compose(["exec", "-T", "postgres", "psql", "-U", "postgres", "-d", "vocuc", "-v", "ON_ERROR_STOP=1", "-Atqc", text]);

export const seed = (...args: string[]) =>
  // /tmp: the only folder of the container where the command can write its manifest.
  compose(["exec", "-T", "-w", "/tmp", "api", "vocuc", "seed", "--test-data", ...args], 300_000);

/** Builds the images, starts an empty stack and waits until it is healthy. */
export function up(ports: { api: number; web: number }, origin: string): void {
  if (fs.existsSync(envFile) && !fs.existsSync(kept)) fs.renameSync(envFile, kept);
  const secret = () => randomBytes(32).toString("hex");
  const vars = {
    COMPOSE_PROJECT_NAME: "vocuc-checkpoint",
    VOCUC_API_IMAGE: "vocuc-api:pack",
    VOCUC_WEB_IMAGE: "vocuc-web:pack",
    API_PORT: ports.api,
    WEB_PORT: ports.web,
    VOCUC_PUBLIC_ORIGIN: origin, // the address in the browser; `vocuc seed` accepts only test addresses
    VOCUC_SUBNET: "172.31.78.0/24",
    VOCUC_GATEWAY_IP: "172.31.78.1",
    VOCUC_PG_SUPERUSER_PASSWORD: secret(),
    VOCUC_MIGRATOR_PASSWORD: secret(),
    VOCUC_APP_PASSWORD: secret(),
    VOCUC_READONLY_PASSWORD: secret(),
    VOCUC_REVALIDATE_SECRET: secret(),
  };
  const text = Object.entries(vars).map(([k, v]) => `${k}=${v}\n`);
  fs.writeFileSync(envFile, text.join(""), { mode: 0o600 });
  compose(["--profile", "tools", "down", "-v"], 180_000);
  run("docker", ["build", "-q", "-t", "vocuc-api:pack", "backend"], 1_500_000);
  run("docker", ["build", "-q", "-t", "vocuc-web:pack", "frontend"], 900_000);
  run("just", ["up-full"], 300_000);
}

export function down(): void {
  try {
    if (process.env.CI) console.log(compose(["logs", "--no-color", "--tail", "40"]));
    compose(["--profile", "tools", "down", "-v"], 180_000);
  } finally {
    fs.rmSync(envFile, { force: true });
    if (fs.existsSync(kept)) fs.renameSync(kept, envFile);
  }
}

function jsonLines(service: string): Array<Record<string, unknown>> {
  const lines: Array<Record<string, unknown>> = [];
  for (const line of compose(["logs", "--no-color", "--no-log-prefix", service]).split("\n")) {
    try {
      const entry = JSON.parse(line) as Record<string, unknown>;
      lines.push({ ...entry, ...(entry.fields as object | undefined) });
    } catch {
      // Not every line is JSON: Next.js prints a banner.
    }
  }
  return lines;
}

/** Requests the API has answered so far, without the health checks. */
export async function apiRequests(): Promise<ApiRequest[]> {
  await sleep(500); // the log driver writes a moment after the answer
  return jsonLines("api")
    .filter((l) => typeof l.route === "string" && !["/health", "/ready"].includes(l.route))
    .map((l) => l as unknown as ApiRequest);
}

/** Ids of the chapters rendered by the web server so far, one entry per render (M0-16). */
export async function renders(): Promise<string[]> {
  await sleep(500);
  return jsonLines("web")
    .filter((l) => l.msg === "render chapter")
    .map((l) => String(l.chapterId));
}
