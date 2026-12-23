/**
 * Acceptance tests for M0-20: the Compose file, and the real stack started with `just up-full`.
 * Written by the chief engineer (ADR-048). PROTECTED: a module branch must not change it.
 *
 * Needs Docker, `just`, about 6 GB of memory and free ports 3120 and 8120 (CI has them).
 * Never run it on the shared server.
 */
import { spawnSync } from "node:child_process";
import crypto from "node:crypto";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { afterAll, beforeAll, describe, expect, it } from "vitest";

const root = process.env.VOCUC_REPO_ROOT ?? path.resolve(process.cwd(), "..");
const composeFile = path.join(root, "deploy/compose.yml");
const envFile = path.join(root, ".env.full");
const MB = 1024 * 1024;
const PROJECT = "vocuc-pack";
const API = "http://127.0.0.1:8120";
const WEB = "http://127.0.0.1:3120";

const hex = () => crypto.randomBytes(32).toString("hex");
const secrets: Record<string, string> = {
  VOCUC_PG_SUPERUSER_PASSWORD: hex(),
  VOCUC_MIGRATOR_PASSWORD: hex(),
  VOCUC_APP_PASSWORD: hex(),
  VOCUC_READONLY_PASSWORD: hex(),
  VOCUC_REVALIDATE_SECRET: hex(),
};
const settings: Record<string, string> = {
  COMPOSE_PROJECT_NAME: PROJECT,
  VOCUC_API_IMAGE: "vocuc-api:pack",
  VOCUC_WEB_IMAGE: "vocuc-web:pack",
  API_PORT: "8120",
  WEB_PORT: "3120",
  VOCUC_PUBLIC_ORIGIN: "http://localhost:3120", // `vocuc seed` accepts only test addresses
  VOCUC_SUBNET: "172.31.77.0/24",
  VOCUC_GATEWAY_IP: "172.31.77.1",
};

function run(cmd: string, args: string[], timeout = 60_000) {
  // Only what the tools need: a variable of this shell must not decide what Compose sees.
  const env = { PATH: process.env.PATH, HOME: process.env.HOME } as unknown as NodeJS.ProcessEnv;
  const p = spawnSync(cmd, args, { cwd: root, env, timeout, encoding: "utf8", maxBuffer: 64 * MB });
  return { ok: p.status === 0, out: p.stdout ?? "", err: `${p.stderr ?? ""}${p.error ?? ""}` };
}

function must(cmd: string, args: string[], timeout?: number): string {
  const p = run(cmd, args, timeout);
  if (!p.ok) throw new Error(`${cmd} ${args.join(" ")}\n${p.out.slice(-4000)}\n${p.err.slice(-4000)}`);
  return p.out.trim();
}

/** One request on its own connection: `run` blocks this process, so a kept connection may have died unseen. */
function get(url: string, timeout = 30_000): Promise<{ status: number; body: string }> {
  return new Promise((resolve, reject) => {
    const req = http.get(url, { agent: false, timeout }, (res) => {
      let body = "";
      res.setEncoding("utf8");
      res.on("data", (chunk: string) => (body += chunk));
      res.on("end", () => resolve({ status: res.statusCode ?? 0, body }));
      res.on("error", reject);
    });
    req.on("timeout", () => req.destroy(new Error(`no answer from ${url}`)));
    req.on("error", reject);
  });
}

const envText = (vars: Record<string, string>) =>
  Object.entries(vars)
    .map(([k, v]) => `${k}=${v}\n`)
    .join("");

interface Service {
  image: string;
  command?: string[];
  user?: string;
  cpus?: number | string;
  mem_limit?: number | string;
  deploy?: { resources?: { limits?: { cpus?: string; memory?: string } } };
  ports?: Array<{ host_ip?: string; published?: string; target: number }>;
  environment?: Record<string, string | null>;
  read_only?: boolean;
  tmpfs?: string | string[];
  cap_add?: string[];
  cap_drop?: string[];
  security_opt?: string[];
  privileged?: boolean;
  network_mode?: string;
  pids_limit?: number;
  restart?: string;
  logging?: { driver: string; options: Record<string, string> };
  depends_on?: Record<string, { condition: string }>;
  healthcheck?: { test: string[] };
  stop_grace_period?: string;
  oom_score_adj?: number | string;
  shm_size?: number | string;
  profiles?: string[];
  volumes?: Array<{ type: string; source: string; target: string; read_only?: boolean }>;
  extra_hosts?: string[];
}

interface Config {
  name: string;
  services: Record<string, Service>;
  networks: Record<string, { ipam?: { config?: Array<{ subnet?: string; gateway?: string }> } }>;
}

const work = fs.mkdtempSync(path.join(os.tmpdir(), "vocuc-compose-"));
afterAll(() => fs.rmSync(work, { recursive: true, force: true }));

function parse(vars: Record<string, string>) {
  const file = path.join(work, "env");
  fs.writeFileSync(file, envText(vars));
  const args = ["compose", "--env-file", file, "-f", composeFile, "--profile", "tools", "config", "--format", "json"];
  return run("docker", args);
}

describe("config", () => {
  let config: Config;
  const running = ["api", "postgres", "web", "worker"];
  const service = (name: string): Service => {
    const found = config.services[name];
    if (!found) throw new Error(`service ${name} is missing`);
    return found;
  };
  const limits = (s: Service) => ({
    cpus: Number(s.cpus ?? s.deploy?.resources?.limits?.cpus ?? 0),
    memory: Number(s.mem_limit ?? s.deploy?.resources?.limits?.memory ?? 0) / MB,
  });
  const seconds = (text = "10s") =>
    [...text.matchAll(/([\d.]+)(h|m|s)(?!s)/g)].reduce(
      (sum, [, n, unit]) => sum + Number(n) * (unit === "h" ? 3600 : unit === "m" ? 60 : 1),
      0,
    );

  beforeAll(() => {
    const { ok, out, err } = parse({ ...settings, ...secrets });
    if (!ok) throw new Error(err);
    config = JSON.parse(out) as Config;
  });

  it("limits_match_table", () => {
    expect(Object.keys(config.services).sort()).toEqual(["api", "migrate", "postgres", "web", "worker"]);
    const table = Object.fromEntries(running.map((name) => [name, limits(service(name))]));
    expect(table).toEqual({
      api: { cpus: 0.7, memory: 512 },
      postgres: { cpus: 0.7, memory: 3072 },
      web: { cpus: 1, memory: 1536 },
      worker: { cpus: 0.3, memory: 384 },
    });
    const migrate = limits(service("migrate")).memory;
    expect(migrate).toBeGreaterThan(0);
    expect(migrate).toBeLessThanOrEqual(384);
    expect(Number(service("postgres").oom_score_adj)).toBe(-500);
    expect(Number(service("postgres").shm_size) / MB).toBeGreaterThanOrEqual(128);
    expect(service("web").environment?.NODE_OPTIONS).toContain("--max-old-space-size=1024");
  });

  it("totals_match_budget", () => {
    const all = running.map((name) => limits(service(name)));
    expect(all.reduce((sum, l) => sum + l.cpus, 0)).toBeCloseTo(2.7, 5);
    expect(all.reduce((sum, l) => sum + l.memory, 0)).toBe(5504);
  });

  it("no_public_bindings", () => {
    const published = Object.entries(config.services).flatMap(([name, s]) =>
      (s.ports ?? []).map((p) => `${name} ${p.host_ip ?? "0.0.0.0"}:${p.published}:${p.target}`),
    );
    expect(published.sort()).toEqual(["api 127.0.0.1:8120:8080", "web 127.0.0.1:3120:3000"]);
    for (const s of Object.values(config.services)) expect(s.network_mode).toBeUndefined();
  });

  it("containers_are_locked_down", () => {
    for (const [name, s] of Object.entries(config.services)) {
      expect(s.cap_drop, name).toEqual(["ALL"]);
      expect(s.cap_add ?? [], name).toEqual([]);
      expect(s.privileged ?? false, name).toBe(false);
      expect((s.security_opt ?? []).join(" "), name).toMatch(/no-new-privileges(:true)?/);
      expect(s.pids_limit, name).toBeGreaterThan(0);
      expect(s.logging, name).toEqual({ driver: "json-file", options: { "max-size": "10m", "max-file": "3" } });
      expect(s.volumes?.some((v) => v.source.includes("docker.sock")) ?? false, name).toBe(false);
      if (name === "postgres") continue;
      expect(s.read_only, name).toBe(true);
      expect([s.tmpfs].flat().join(" "), name).toMatch(/(^| )\/tmp\b/);
    }
  });

  it("start_and_stop_rules", () => {
    for (const name of running) expect(service(name).restart, name).toBe("unless-stopped");
    expect(service("migrate").restart ?? "no").toBe("no");
    expect(service("migrate").profiles).toEqual(["tools"]);
    const healthy = { condition: "service_healthy" };
    for (const name of ["api", "worker", "migrate"]) {
      expect(service(name).depends_on?.postgres, name).toMatchObject(healthy);
    }
    expect(service("web").depends_on?.api).toMatchObject(healthy);
    for (const name of ["api", "postgres", "web"]) expect(service(name).healthcheck?.test, name).toBeDefined();
    expect(seconds(service("api").stop_grace_period), "the read counts are saved").toBeGreaterThanOrEqual(30);
    expect(seconds(service("worker").stop_grace_period)).toBeGreaterThanOrEqual(30);
    expect(seconds(service("postgres").stop_grace_period)).toBeGreaterThanOrEqual(60);
  });

  it("missing_secret_is_refused", () => {
    for (const name of Object.keys(secrets)) {
      const { [name]: _, ...rest } = { ...settings, ...secrets };
      const result = parse(rest);
      expect(result.ok, `${name} missing`).toBe(false);
      expect(result.err).toContain(name);
      expect(parse({ ...rest, [name]: "" }).ok, `${name} empty`).toBe(false);
    }
  });

  it("secrets_only_where_needed", () => {
    const holders = (secret: string) =>
      Object.entries(config.services)
        .filter(([, s]) => JSON.stringify(s).includes(secrets[secret] ?? "?"))
        .map(([name]) => name)
        .sort();
    expect(Object.fromEntries(Object.keys(secrets).map((name) => [name, holders(name)]))).toEqual({
      VOCUC_PG_SUPERUSER_PASSWORD: ["postgres"],
      VOCUC_MIGRATOR_PASSWORD: ["migrate", "postgres"],
      VOCUC_APP_PASSWORD: ["api", "migrate", "postgres", "worker"],
      VOCUC_READONLY_PASSWORD: ["postgres"],
      VOCUC_REVALIDATE_SECRET: ["web", "worker"],
    });
  });

  it("services_find_each_other", () => {
    expect(config.name).toBe(PROJECT);
    const worker = service("worker").environment ?? {};
    expect(worker.VOCUC_REVALIDATE_URL).toBe("http://web:3000/api/revalidate");
    expect(worker.VOCUC_WARM_BASE_URL).toBe("http://host.docker.internal:8008");
    expect(service("worker").extra_hosts?.join(" ")).toMatch(/^host\.docker\.internal[:=]host-gateway$/);
    expect(service("web").environment?.VOCUC_INTERNAL_API_URL).toMatch(/^http:\/\/api:8080(\/api\/v1)?$/);
    const moved = parse({ ...settings, ...secrets, VOCUC_HOST_IP: "192.0.2.7", VOCUC_WARM_BASE_URL: "http://x:1" });
    const other = (JSON.parse(moved.out) as Config).services.worker;
    expect(other?.extra_hosts?.join(" ")).toMatch(/^host\.docker\.internal[:=]192\.0\.2\.7$/);
    expect(other?.environment?.VOCUC_WARM_BASE_URL).toBe("http://x:1");
  });

  it("search_engines_wait_for_the_launch", () => {
    expect(service("web").environment?.VOCUC_PUBLIC_INDEXABLE).toBe("false");
    const launched = parse({ ...settings, ...secrets, VOCUC_PUBLIC_INDEXABLE: "true" });
    expect((JSON.parse(launched.out) as Config).services.web?.environment?.VOCUC_PUBLIC_INDEXABLE).toBe("true");
  });

  it("images_are_pinned", () => {
    expect(service("postgres").image).toMatch(/postgres:18[^@]*@sha256:[0-9a-f]{64}$/);
    for (const name of ["api", "worker", "migrate"]) expect(service(name).image, name).toBe("vocuc-api:pack");
    expect(service("web").image).toBe("vocuc-web:pack");
  });

  it("every_variable_is_documented", () => {
    const used = new Set([...fs.readFileSync(composeFile, "utf8").matchAll(/\$\{([A-Z][A-Z0-9_]*)/g)].map((m) => m[1]));
    const example = fs.readFileSync(path.join(root, ".env.full.example"), "utf8");
    for (const name of used) expect(example, name ?? "").toMatch(new RegExp(`^#? ?${name}=`, "m"));
    for (const name of Object.keys(secrets)) expect(example, `${name} has no value`).toMatch(new RegExp(`^${name}=$`, "m"));
    expect(run("git", ["check-ignore", "-q", ".env.full"]).ok, ".env.full is ignored by git").toBe(true);
  });
});

describe("stack", () => {
  const compose = (args: string[], timeout?: number) =>
    must("docker", ["compose", "--env-file", envFile, "-f", composeFile, ...args], timeout);
  /** Runs SQL as a role, over the network, so that the password counts. */
  const sqlAs = (role: string, password: string, sql: string) => {
    const url = `postgres://${role}:${password}@postgres:5432/vocuc`;
    const psql = ["exec", "-T", "postgres", "psql", url, "-v", "ON_ERROR_STOP=1", "-Atqc", sql];
    return run("docker", ["compose", "--env-file", envFile, "-f", composeFile, ...psql]);
  };
  const sql = (text: string) => compose(["exec", "-T", "postgres", "psql", "-U", "postgres", "-d", "vocuc", "-Atqc", text]);
  const app = (text: string) => sqlAs("vocuc_app", secrets.VOCUC_APP_PASSWORD ?? "", text);
  const migrator = (text: string) => sqlAs("vocuc_migrator", secrets.VOCUC_MIGRATOR_PASSWORD ?? "", text);
  const readonly = (text: string) => sqlAs("vocuc_readonly", secrets.VOCUC_READONLY_PASSWORD ?? "", text);
  const id = (name: string) => compose(["ps", "-q", name]);
  const inspect = (name: string, format: string) => must("docker", ["inspect", "-f", format, id(name)]);

  let previous: string | undefined;
  let startSeconds = 0;
  let slug = "";
  let title = "";

  beforeAll(async () => {
    if (fs.existsSync(envFile)) previous = fs.readFileSync(envFile, "utf8");
    fs.writeFileSync(envFile, envText({ ...settings, ...secrets }), { mode: 0o600 });
    must("docker", ["build", "-q", "-t", "vocuc-api:pack", "backend"], 1_500_000);
    must("docker", ["build", "-q", "-t", "vocuc-web:pack", "frontend"], 900_000);
    must("docker", ["pull", "-q", (JSON.parse(parse({ ...settings, ...secrets }).out) as Config).services.postgres?.image ?? ""], 300_000);
    const started = Date.now();
    must("just", ["up-full"], 300_000);
    startSeconds = (Date.now() - started) / 1000;
    // /tmp: the only folder of the container where the command can write its manifest.
    compose(["exec", "-T", "-w", "/tmp", "api", "vocuc", "seed", "--test-data", "--stories", "3", "--chapters", "2"], 120_000);
    [slug, title] = sql("select slug, title from catalog.stories order by slug limit 1").split("|") as [string, string];
  }, 2_800_000);

  afterAll(() => {
    if (process.env.CI) console.log(run("docker", ["compose", "-p", PROJECT, "logs", "--no-color", "--tail", "60"]).out);
    run("docker", ["compose", "--env-file", envFile, "-f", composeFile, "--profile", "tools", "down", "-v"], 180_000);
    if (previous === undefined) fs.rmSync(envFile, { force: true });
    else fs.writeFileSync(envFile, previous);
  }, 200_000);

  it("healthy_within_120s", () => {
    expect(startSeconds).toBeLessThan(120);
    for (const name of ["api", "postgres", "web"]) expect(inspect(name, "{{.State.Health.Status}}"), name).toBe("healthy");
    expect(inspect("worker", "{{.State.Status}} {{.RestartCount}}")).toBe("running 0");
    expect(compose(["ps", "--services"]).split("\n").sort()).toEqual(["api", "postgres", "web", "worker"]);
  });

  it("nothing_runs_as_root", () => {
    for (const name of ["api", "postgres", "web", "worker"]) {
      const users = must("docker", ["top", id(name), "-o", "pid,uid"])
        .split("\n")
        .slice(1)
        .map((line) => line.trim().split(/\s+/)[1]);
      expect(users.length, name).toBeGreaterThan(0);
      expect(users, name).not.toContain("0");
    }
  });

  it("api_and_web_serve_a_story", async () => {
    const api = await get(`${API}/api/v1/stories/${slug}`);
    expect(api.status).toBe(200);
    expect((JSON.parse(api.body) as { title: string }).title).toBe(title);
    const page = await get(`${WEB}/truyen/${slug}`);
    expect(page.status).toBe(200);
    expect(page.body).toContain(slug);
  });

  it("postgres_settings_active", () => {
    const expected: Record<string, string> = {
      shared_buffers: "1GB",
      effective_cache_size: "2GB",
      work_mem: "8MB",
      maintenance_work_mem: "128MB",
      max_connections: "50",
      random_page_cost: "1.1",
      effective_io_concurrency: "100",
      wal_compression: "pglz",
      checkpoint_timeout: "15min",
      max_wal_size: "2GB",
      idle_in_transaction_session_timeout: "30s",
      password_encryption: "scram-sha-256",
    };
    const actual = Object.fromEntries(Object.keys(expected).map((name) => [name, sql(`show ${name}`)]));
    expect(actual).toEqual(expected);
    expect(app("show statement_timeout").out.trim()).toBe("5s");
    expect(migrator("show statement_timeout").out.trim()).toBe("0");
  });

  it("app_role_reads_and_writes_only", () => {
    expect(app("select count(*) from catalog.stories").out.trim()).toBe("3");
    expect(app("begin; insert into platform.jobs (kind) values ('acc.none'); delete from platform.jobs where kind = 'acc.none'; rollback").err).toBe("");
    const partitions = app("select stats.ensure_read_partitions(current_date)");
    expect(partitions.ok, `partitions without table rights: ${partitions.err}`).toBe(true);
    for (const ddl of [
      "create schema acc",
      "create table public.acc (x int)",
      "create table catalog.acc (x int)",
      "alter table catalog.stories add column acc int",
      "drop table catalog.stories",
      "truncate catalog.stories cascade",
      "create role acc",
      "set role vocuc_migrator",
    ]) {
      const denied = app(ddl);
      expect(denied.ok, ddl).toBe(false);
      expect(denied.err, ddl).toMatch(/permission denied|must be owner/);
    }
    expect(sqlAs("vocuc_app", "wrong", "select 1").ok, "the password is checked").toBe(false);
  });

  it("app_role_only_reads_the_migration_table", () => {
    expect(Number(app("select count(*) from public._sqlx_migrations").out)).toBeGreaterThan(0);
    for (const change of [
      "insert into public._sqlx_migrations select 9999, 'acc', now(), true, checksum, 0 from public._sqlx_migrations limit 1",
      "update public._sqlx_migrations set success = false",
      "delete from public._sqlx_migrations",
      "truncate public._sqlx_migrations",
      "drop table public._sqlx_migrations",
    ]) {
      const denied = app(`begin; ${change}; rollback`);
      expect(denied.ok, change).toBe(false);
      expect(denied.err, change).toMatch(/permission denied|must be owner/);
    }
    expect(compose(["exec", "-T", "api", "vocuc", "check"]), "the API still sees every migration").toContain("check ok");
    expect(sql("select tableowner from pg_tables where tablename = '_sqlx_migrations'")).toBe("vocuc_migrator");
  });

  it("roles_are_ordinary", () => {
    const roles = sql(`select rolname, rolsuper or rolcreaterole or rolcreatedb or rolreplication or rolbypassrls
      from pg_roles where rolname like 'vocuc%' order by 1`);
    expect(roles.split("\n")).toEqual(["vocuc_app|f", "vocuc_migrator|f", "vocuc_readonly|f"]);
    const owners = sql(`select distinct pg_get_userbyid(nspowner) from pg_namespace
      where nspname in ('catalog', 'identity', 'platform', 'stats')`);
    expect(owners).toBe("vocuc_migrator");
    expect(sql("select distinct tableowner from pg_tables where schemaname in ('catalog', 'platform', 'stats')")).toBe(
      "vocuc_migrator",
    );
    expect(readonly("select count(*) from catalog.stories").out.trim()).toBe("3");
    for (const change of ["insert into platform.jobs (kind) values ('acc')", "delete from catalog.stories", "create schema acc"]) {
      expect(readonly(change).err, change).toMatch(/permission denied/);
    }
  });

  it("host_requests_come_from_trusted_proxy", async () => {
    expect(inspect("api", '{{range .Config.Env}}{{println .}}{{end}}')).toContain("VOCUC_TRUSTED_PROXY=172.31.77.1\n");
    const agent = new http.Agent({ keepAlive: true });
    try {
      await new Promise<void>((resolve, reject) => {
        http.get(`${API}/health`, { agent }, (res) => res.resume().on("end", resolve)).on("error", reject);
      });
      // The open connection, seen from inside the network of the API container.
      const image = inspect("postgres", "{{.Config.Image}}");
      const table = must("docker", ["run", "--rm", "--network", `container:${id("api")}`, "--entrypoint", "cat", image, "/proc/net/tcp", "/proc/net/tcp6"]);
      const peers = table
        .split("\n")
        .map((line) => line.trim().split(/\s+/))
        .filter((f) => f[1]?.endsWith(":1F90") && f[3] === "01")
        .map((f) => (f[2] ?? "").split(":")[0]?.slice(-8) ?? "")
        .map((h) => [6, 4, 2, 0].map((i) => Number.parseInt(h.slice(i, i + 2), 16)).join("."));
      expect(peers).toContain("172.31.77.1");
    } finally {
      agent.destroy();
    }
  });

  it("second_up_changes_nothing", () => {
    const before = ["api", "postgres", "web", "worker"].map(id);
    must("just", ["up-full"], 200_000);
    expect(["api", "postgres", "web", "worker"].map(id)).toEqual(before);
  });

  it("web_crash_keeps_pages", async () => {
    const url = `${WEB}/truyen/${slug}`;
    for (let i = 0; i < 2; i++) expect((await get(url)).status).toBe(200);
    const web = id("web");
    const pid = must("docker", ["inspect", "-f", "{{.State.Pid}}", web]);
    // `docker kill` counts as a manual stop, after which Docker does not restart. This is a crash.
    const image = inspect("postgres", "{{.Config.Image}}");
    must("docker", ["run", "--rm", "--privileged", "--pid=host", "--user", "0", "--entrypoint", "sh", image, "-c", `kill -9 ${pid}`]);
    compose(["stop", "api"]);
    try {
      let status = 0;
      for (let i = 0; i < 60 && status !== 200; i++) {
        await sleep(500);
        status = await get(url).then((r) => r.status, () => 0);
      }
      expect(status, "the page is served without the API").toBe(200);
      expect(inspect("web", "{{.RestartCount}}")).toBe("1");
      expect(must("docker", ["inspect", "-f", "{{.State.Pid}}", web])).not.toBe(pid);
      expect(compose(["logs", "--no-color", "web"])).not.toMatch(/EACCES|EROFS|Failed to update/);
    } finally {
      compose(["start", "api"]);
    }
  });

  /** Sends a signal to the web server process, not to an init or a check beside it. */
  const signalWeb = (signal: "STOP" | "CONT") => {
    const pids = must("docker", ["top", id("web"), "-o", "pid,args"])
      .split("\n")
      .map((line) => /^\s*(\d+)\s+(?:next-server|node server\.js)/.exec(line)?.[1])
      .filter((pid) => pid !== undefined);
    expect(pids, "one web server process").toHaveLength(1);
    const image = inspect("postgres", "{{.Config.Image}}");
    must("docker", ["run", "--rm", "--privileged", "--pid=host", "--user", "0", "--entrypoint", "sh", image, "-c", `kill -${signal} ${pids[0]}`]);
  };
  const restarts = () => Number(inspect("web", "{{.RestartCount}}"));
  const healthy = async (seconds: number) => {
    for (let i = 0; i < seconds && inspect("web", "{{.State.Health.Status}}") !== "healthy"; i++) await sleep(1000);
    return inspect("web", "{{.State.Health.Status}}");
  };

  it("hung_web_is_started_again", async () => {
    const url = `${WEB}/truyen/${slug}`;
    expect((await get(url)).status).toBe(200);
    const before = restarts();
    const started = Date.now();
    signalWeb("STOP"); // the kernel still accepts connections, and nobody answers them
    await expect(get(url, 3000)).rejects.toThrow("no answer");
    let status = 0;
    while (status !== 200 && Date.now() - started < 150_000) {
      await sleep(500);
      status = await get(url, 5000).then((r) => r.status, () => 0);
    }
    const seconds = (Date.now() - started) / 1000;
    fs.writeFileSync("/tmp/hang.txt", `${seconds}`);
    expect(status, "the page is served again").toBe(200);
    expect(seconds).toBeLessThan(90);
    expect(restarts()).toBe(before + 1);
    expect(await healthy(60)).toBe("healthy");
  }, 300_000);

  it("busy_web_is_left_alone", async () => {
    const [before, container] = [restarts(), id("web")];
    signalWeb("STOP");
    try {
      await sleep(40_000); // longer than several short checks, shorter than a hang
    } finally {
      signalWeb("CONT");
    }
    expect((await get(`${WEB}/truyen/${slug}`)).status).toBe(200);
    await sleep(30_000); // a late reaction to the silence would come now
    expect([restarts(), id("web")]).toEqual([before, container]);
    expect(await healthy(90)).toBe("healthy");
  }, 300_000);

  it("failing_pages_do_not_end_the_server", () => {
    const [kind, ...rest] = JSON.parse(inspect("web", "{{json .Config.Healthcheck.Test}}")) as string[];
    const check = kind === "CMD-SHELL" ? ["sh", "-c", ...rest] : rest;
    const box = `${PROJECT}-stand-in`;
    // What readers of a site without its API see: errors, or pages that never come.
    for (const pages of ["r.statusCode = 500; r.end();", ""]) {
      const server = `require("http").createServer((q, r) => {
        if (q.url === "/api/revalidate") { r.statusCode = 405; return r.end(); }
        ${pages}
      }).listen(3000)`;
      run("docker", ["rm", "-f", box]);
      must("docker", ["run", "-d", "--init", "--name", box, "--network", "none", "--entrypoint", "node", "vocuc-web:pack", "-e", server]);
      try {
        // Several times, as Docker does: a check that counts its failures must not end the server either.
        for (let i = 0; i < 6; i++) {
          expect(run("docker", ["exec", box, ...check], 90_000).ok, `unhealthy: ${pages || "silent"}`).toBe(false);
        }
        expect(must("docker", ["inspect", "-f", "{{.State.Running}}", box]), `left alone: ${pages || "silent"}`).toBe("true");
      } finally {
        run("docker", ["rm", "-f", box]);
      }
    }
  }, 300_000);

  it("down_keeps_data", async () => {
    must("just", ["down-full"], 200_000);
    expect(must("docker", ["ps", "-aq", "--filter", `label=com.docker.compose.project=${PROJECT}`])).toBe("");
    must("just", ["up-full"], 200_000);
    expect(sql("select count(*) from catalog.stories")).toBe("3");
    expect((await get(`${WEB}/truyen/${slug}`)).status).toBe(200);
  }, 500_000);
});
