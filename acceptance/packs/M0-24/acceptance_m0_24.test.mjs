/**
 * Acceptance tests for M0-24: the load report. Written by the chief engineer (ADR-048).
 * PROTECTED: a module branch must not change this file. Runs with `node --test`, no dependency.
 */
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { describe, it } from "node:test";

const root = process.env.VOCUC_REPO_ROOT ?? process.cwd();
const { evaluate, markdown, usage } = await import(path.join(root, "load/report.mjs"));

const T0 = Date.parse("2027-01-05T03:00:00.000Z");
const iso = (ms) => new Date(ms).toISOString();
const MINUTE = 60_000;
const HOLD = 10 * MINUTE;
const HEADER = "time_ms,name,cpu_usec,cpu_limit,memory_bytes,memory_limit,throttled_usec,nr_throttled,oom_kills\n";
const LIMITS = { postgres: [0.7, 3 * 2 ** 30], api: [0.7, 512 * 2 ** 20], worker: [0.3, 384 * 2 ** 20], web: [1, 1536 * 2 ** 20] };

/** A metrics file from one minute before the window to one minute after it, a row every 5 s. */
function metrics({ from = T0, to = T0 + HOLD, share = {}, memory = 0.5, oom = 0, restart = {} } = {}) {
  let text = HEADER;
  const used = {};
  for (let t = from - MINUTE; t <= to + MINUTE; t += 5000) {
    text += `${t},host,${(t - from + MINUTE) * 1500},3,8000000000,24000000000,0,0,0\n`;
    for (const [name, [cpu, bytes]] of Object.entries(LIMITS)) {
      // Outside the window every container is flat out: only the window may count.
      const inside = t > from && t <= to;
      if (restart[name] === t) used[name] = 0;
      used[name] = (used[name] ?? 7_000_000) + 5_000_000 * cpu * (inside ? (share[name] ?? 0.3) : 1);
      const sick = name === "api"; // one bad container is enough
      const mem = t < from || t > to ? 1 : sick ? memory : 0.5;
      text += `${t},${name},${Math.round(used[name])},${cpu},${Math.round(bytes * mem)},${bytes},0,0,${sick && t >= to ? oom : 0}\n`;
    }
  }
  return text;
}

/** k6 lines: `n` requests spread over the window, times near `ms`; slow ones around it must not count. */
function k6({ from = T0, to = T0 + HOLD, n = 3000, ms = 200, endpoints = ["story", "chapter"], failed = 0, statuses = [] } = {}) {
  const lines = [];
  const point = (time, value, endpoint, status = "200") => {
    lines.push(JSON.stringify({ type: "Point", metric: "http_req_duration", data: { time: iso(time), value, tags: { endpoint, status } } }));
    lines.push(JSON.stringify({ type: "Point", metric: "http_req_failed", data: { time: iso(time), value: Number(status) >= 400 || status === "0" ? 1 : 0, tags: { endpoint, status } } }));
  };
  for (const endpoint of endpoints) {
    for (let i = 0; i < n; i++) point(from + Math.floor(((i + 0.5) * (to - from)) / n), ms * (0.5 + ((i * 7919) % n) / n), endpoint, i < failed ? "500" : "200");
    for (let i = 0; i < 500; i++) {
      point(from - 1 - i * 100, 9000, endpoint, "500");
      point(to + 1 + i * 100, 9000, endpoint, "500");
    }
  }
  for (const [time, status] of statuses) point(time, 20, "chapter", String(status));
  return `not json\n${lines.join("\n")}\n`;
}

const meta = (scenario, extra = {}) => ({
  scenario,
  run: 1,
  cache: "warm",
  from: iso(T0),
  to: iso(T0 + HOLD),
  machine: { arch: "arm64", cores: 3 },
  ...extra,
});

const l1 = (change = () => ({})) =>
  [1, 2, 3].map((run) => {
    const from = T0 + run * 30 * MINUTE;
    const to = from + HOLD;
    const c = change(run, from, to);
    return {
      meta: meta("l1", { run, from: iso(from), to: iso(to), ...c.meta }),
      k6: k6({ from, to, n: 1200, ...c.k6 }),
      metrics: metrics({ from, to, ...c.metrics }),
    };
  });
const l4 = (m = {}, k = {}, c = {}) => ({ meta: meta("l4", { renders: 1, notSent: 0, ...m }), k6: k6({ endpoints: ["chapter"], ...k }), metrics: metrics(c) });
const apiLog = ({ n = 2500, ms = 2, route = "/api/v1/reads" } = {}) => {
  const line = (time, latency, r = route) => JSON.stringify({ timestamp: iso(time), level: "INFO", message: "request", route: r, status: 204, latency_ms: latency });
  const lines = Array.from({ length: n }, (_, i) => line(T0 + Math.floor(((i + 0.5) * HOLD) / n), ms));
  for (let i = 0; i < 300; i++) lines.push(line(T0 - 1 - i, 900), line(T0 + HOLD + 1 + i, 900), line(T0 + i, 900, "/ready"));
  return `banner\n${lines.join("\n")}\n`;
};
const l5 = (m = {}, log = {}, c = {}) => ({
  meta: meta("l5", { expectedReads: 2400, countedReads: 2400, notSent: 0, ...m }),
  k6: k6({ endpoints: ["reads"], ms: 60 }),
  metrics: metrics(c),
  apiLog: apiLog(log),
});
const both = { web: T0 + 3 * MINUTE, api: T0 + 6 * MINUTE };
const l6 = (statuses = [], c = { restart: both }) => ({ meta: meta("l6"), k6: k6({ statuses }), metrics: metrics(c) });

const only = (scenario, runs) => evaluate(runs).find((e) => e.scenario === scenario);
function verdict(scenario, runs, status, reason) {
  const e = only(scenario, runs);
  assert.equal(e.status, status, `${scenario}: ${JSON.stringify(e.reasons)}`);
  if (status === "PASS") assert.deepEqual(e.reasons, []);
  if (reason) {
    assert.equal(e.reasons.length, 1, JSON.stringify(e.reasons));
    assert.match(e.reasons[0], reason);
  }
  return e;
}

describe("usage", () => {
  it("only the window counts", () => {
    const u = usage(metrics({ share: { api: 0.42, web: 0.6 }, memory: 0.25 }), T0, T0 + HOLD);
    assert.deepEqual(Object.keys(u).sort(), ["api", "host", "postgres", "web", "worker"]);
    assert.ok(Math.abs(u.api.cpuShare - 0.42) < 1e-6, String(u.api.cpuShare));
    assert.ok(Math.abs(u.web.cpuShare - 0.6) < 1e-6);
    assert.ok(Math.abs(u.host.cpuShare - 0.5) < 1e-6);
    assert.ok(Math.abs(u.api.memoryShare - 0.25) < 1e-6);
    assert.equal(u.api.restarts, 0);
    assert.equal(u.api.oomKills, 0);
  });

  it("peak, throttling and OOM kills are differences, not totals", () => {
    const rows = [
      [0, 1_000_000, 500, 7, 4],
      [10_000, 3_000_000, 1_000_500, 9, 4],
      [20_000, 10_000_000, 4_000_500, 30, 5],
    ].map(([t, cpu, throttled, nr, oom]) => `${T0 + t},api,${cpu},0.7,${t === 10_000 ? 90 : 50},100,${throttled},${nr},${oom}`);
    const { api } = usage(HEADER + rows.join("\n"), T0, T0 + 20_000);
    assert.ok(Math.abs(api.cpuShare - 9 / 14) < 1e-9, String(api.cpuShare));
    assert.ok(Math.abs(api.peakCpuShare - 1) < 1e-9, String(api.peakCpuShare));
    assert.ok(Math.abs(api.throttledShare - 0.2) < 1e-9, String(api.throttledShare));
    assert.equal(api.memoryShare, 0.9);
    assert.equal(api.oomKills, 1);
  });

  it("a restart starts every counter again", () => {
    const rows = [
      [0, 5_000_000, 900, 3],
      [10_000, 6_000_000, 900, 3],
      [20_000, 2_000_000, 100, 1],
      [30_000, 3_000_000, 100, 1],
    ].map(([t, cpu, throttled, oom]) => `${T0 + t},web,${cpu},1,1,100,${throttled},0,${oom}`);
    const { web } = usage(HEADER + rows.join("\n") + "\n", T0, T0 + 30_000);
    assert.equal(web.restarts, 1);
    assert.ok(Math.abs(web.cpuShare - 4 / 30) < 1e-9, String(web.cpuShare));
    assert.ok(Math.abs(web.throttledShare - 100 / 30_000_000) < 1e-12);
    assert.equal(web.oomKills, 1);
  });
});

describe("evaluate", () => {
  it("nothing was run", () => {
    const all = evaluate([]);
    assert.deepEqual(all.map((e) => [e.scenario, e.status]), ["l1", "l2", "l3", "l4", "l5", "l6"].map((s) => [s, "NOT RUN"]));
  });

  it("L1 joins three warm runs", () => {
    const e = verdict("l1", l1(), "PASS");
    assert.equal(e.stages.story.n, 3600);
    assert.equal(e.stages.chapter.n, 3600);
    assert.ok(e.stages.story.p99 <= 300, "samples outside the window were judged");
    assert.ok(Math.abs(e.stages.story.cpuShare - 0.3) < 1e-6);
    assert.ok(Math.abs(e.usage.api.cpuShare - 0.3) < 1e-6);
  });

  it("L1 fails for one bad run, and says why", () => {
    const second = (c) => l1((run) => (run === 2 ? c : {}));
    verdict("l1", l1().slice(0, 2), "FAIL", /run/i);
    verdict("l1", [...l1().slice(0, 2), l1()[1]], "FAIL", /run/i);
    verdict("l1", second({ meta: { cache: "cold" } }), "FAIL", /cold|cache/i);
    verdict("l1", second({ metrics: { oom: 1 } }), "FAIL", /memory|oom/i);
    verdict("l1", second({ metrics: { memory: 1 } }), "FAIL", /memory/i);
    verdict("l1", second({ k6: { failed: 6 } }), "FAIL", /fail|error/i); // 12 of 7,200 = 0.17%
    verdict("l1", second({ k6: { failed: 3 } }), "PASS"); // 6 of 7,200 = 0.08%
    const slow = only("l1", second({ k6: { ms: 1500 } }));
    assert.equal(slow.status, "FAIL");
    assert.ok(slow.reasons.some((r) => /story/.test(r)) && slow.reasons.some((r) => /chapter/.test(r)), "names the endpoint");
    const busy = only("l1", second({ metrics: { share: { api: 0.75 } } }));
    assert.equal(busy.status, "FAIL");
    assert.ok(Math.abs(busy.stages.story.cpuShare - 0.75) < 1e-6, "the busiest container of the worst run");
    assert.ok(busy.reasons.every((r) => /CPU/.test(r)), JSON.stringify(busy.reasons));
  });

  it("the host is shown, not judged", () => {
    const runs = l1().map((r) => ({ ...r, metrics: r.metrics.replace(/^(\d+),host,(\d+)/gm, (_, t, cpu) => `${t},host,${cpu * 2}`) }));
    const e = verdict("l1", runs, "PASS");
    assert.ok(e.usage.host.cpuShare > 0.9);
  });

  it("L2 and L3 inform", () => {
    const run = (s) => ({ meta: meta(s), k6: k6({ ms: 5000, n: 100 }), metrics: metrics({ share: { web: 1 } }) });
    const e = verdict("l2", [run("l2"), run("l3")], "INFO");
    assert.equal(e.stages.chapter.n, 100);
    verdict("l3", [run("l2"), run("l3")], "INFO");
  });

  it("L4 needs exactly one render", () => {
    verdict("l4", [l4()], "PASS");
    verdict("l4", [l4({ renders: 2 })], "FAIL", /render/i);
    verdict("l4", [l4({ renders: 0 })], "FAIL", /render/i);
    verdict("l4", [l4({ renders: undefined })], "FAIL", /render/i);
    verdict("l4", [l4({}, { n: 1500 })], "FAIL", /1500|2000/);
    verdict("l4", [l4({}, {}, { oom: 2 })], "FAIL", /memory|oom/i);
  });

  it("fast error answers do not pass L4", () => {
    verdict("l4", [l4({}, { failed: 3000, ms: 5 })], "FAIL", /fail|error/i);
    verdict("l4", [l4({}, { failed: 3 })], "FAIL", /fail|error/i); // 3 of 3,000 = 0.1%, not below it
    verdict("l4", [l4({}, { failed: 2 })], "PASS");
  });

  it("requests that k6 could not send count", () => {
    verdict("l4", [l4({ notSent: 1 })], "FAIL", /sen[dt]/i);
    verdict("l4", [l4({ notSent: undefined })], "FAIL", /sen[dt]/i);
    verdict("l5", [l5({ notSent: 1 })], "FAIL", /sen[dt]/i);
    verdict("l5", [l5({ notSent: undefined })], "FAIL", /sen[dt]/i);
  });

  it("L5 is judged on the API log", () => {
    assert.equal(verdict("l5", [l5()], "PASS").stages.reads.n, 2500);
    verdict("l5", [l5({ countedReads: 2399 })], "FAIL", /2399|count/i);
    verdict("l5", [l5({ countedReads: 2401 })], "FAIL", /2401|count/i);
    verdict("l5", [l5({ expectedReads: undefined, countedReads: undefined })], "FAIL", /count|expected/i);
    assert.equal(only("l5", [l5({}, { ms: 5 })]).status, "FAIL", "5 ms is not below 5 ms");
    assert.equal(only("l5", [l5({}, { route: "/api/v1/stories/{slug}" })]).status, "FAIL");
    assert.equal(only("l5", [{ ...l5(), apiLog: undefined }]).status, "FAIL");
    verdict("l5", [l5({}, {}, { memory: 1 })], "FAIL", /memory/i);
  });

  it("L6 needs both restarts and a short gap", () => {
    const burst = (seconds, status = () => 502) =>
      Array.from({ length: seconds * 2 + 1 }, (_, i) => [both.web + i * 500, status(i)]);
    verdict("l6", [l6()], "PASS");
    verdict("l6", [l6(burst(5))], "PASS");
    verdict("l6", [l6(burst(6))], "FAIL", /5xx|6/);
    // No answer at all is an outage too, also mixed with error answers.
    verdict("l6", [l6(burst(5, () => 0))], "PASS");
    verdict("l6", [l6(burst(6, () => 0))], "FAIL", /5xx|answer|6/);
    verdict("l6", [l6(burst(6, (i) => (i % 2 ? 0 : 502)))], "FAIL", /5xx|answer|6/);
    verdict("l6", [l6([], { restart: { web: both.web } })], "FAIL", /api/);
    verdict("l6", [l6([], { restart: { api: both.api } })], "FAIL", /web/);
    verdict("l6", [l6([], { restart: { ...both, web: T0 - 30_000 } })], "FAIL", /web/);
    verdict("l6", [l6([], { restart: both, oom: 1 })], "FAIL", /memory|oom/i);
  });

  it("missing data never passes", () => {
    for (const [scenario, runs] of Object.entries({ l1: l1(), l4: [l4()], l5: [l5()], l6: [l6()] })) {
      for (const metricsText of [HEADER, undefined]) {
        const e = only(scenario, runs.map((r) => ({ ...r, metrics: metricsText })));
        assert.equal(e.status, "FAIL", `${scenario} without metrics`);
        assert.ok(e.reasons.length > 0);
      }
    }
    const oneBlind = l1().map((r, i) => (i === 1 ? { ...r, metrics: HEADER } : r));
    assert.equal(only("l1", oneBlind).status, "FAIL", "one of three runs without metrics");
    for (const [scenario, runs] of Object.entries({ l1: l1(), l4: [l4()], l6: [l6()] })) {
      assert.equal(only(scenario, runs.map((r) => ({ ...r, k6: "" }))).status, "FAIL", `${scenario} without requests`);
    }
  });

  it("another machine gives no verdict", () => {
    const on = (machine, m = {}) => [l4({ machine, ...m })];
    verdict("l4", on({ arch: "aarch64", cores: 3 }), "PASS");
    assert.equal(only("l4", on({ arch: "x86_64", cores: 3 })).status, "NO VERDICT");
    assert.equal(only("l4", on({ arch: "arm64", cores: 4 })).status, "NO VERDICT");
    const failed = only("l4", on({ arch: "arm64", cores: 2 }, { renders: 3 }));
    assert.equal(failed.status, "NO VERDICT");
    assert.ok(failed.reasons.some((r) => /render/i.test(r)), "the reasons stay");
    assert.equal(only("l4", on(undefined)).status, "NO VERDICT");
    const mixed = l1((run) => (run === 3 ? { meta: { machine: { arch: "x86_64", cores: 4 } } } : {}));
    assert.equal(only("l1", mixed).status, "NO VERDICT");
  });
});

describe("report", () => {
  const runs = [...l1(), l4({ renders: 2 }), l5()];

  it("shows status, numbers and reasons", () => {
    const entries = evaluate(runs);
    const text = markdown(entries, runs);
    const row = (s) => text.split("\n").find((l) => l.startsWith("|") && new RegExp(`\\b${s}\\b`, "i").test(l)) ?? "";
    assert.match(row("l1"), /PASS/);
    assert.match(row("l4"), /FAIL/);
    assert.match(row("l6"), /NOT RUN/);
    for (const reason of entries.flatMap((e) => e.reasons)) assert.ok(text.includes(reason), reason);
    const { p50, p95, p99 } = entries[0].stages.story;
    for (const value of [p50, p95, p99]) assert.ok(text.includes(String(Math.round(value))), `story ${value}`);
    for (const name of Object.keys(LIMITS)) assert.ok(text.includes(name), name);
    assert.match(text, /arm64/);
    assert.match(text, /warm/);
  });

  it("the command reads a folder", () => {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), "vocuc-report-"));
    try {
      runs.forEach((r, i) => {
        const at = path.join(dir, `run-${i}`);
        fs.mkdirSync(at);
        fs.writeFileSync(path.join(at, "meta.json"), JSON.stringify(r.meta));
        fs.writeFileSync(path.join(at, "k6.jsonl"), r.k6);
        fs.writeFileSync(path.join(at, "metrics.csv"), r.metrics);
        if (r.apiLog) fs.writeFileSync(path.join(at, "api.log"), r.apiLog);
      });
      const p = spawnSync(process.execPath, [path.join(root, "load/report.mjs"), dir], { encoding: "utf8", maxBuffer: 1e8 });
      assert.equal(p.status, 0, p.stderr);
      assert.equal(p.stdout.trim(), markdown(evaluate(runs), runs).trim());
      assert.notEqual(spawnSync(process.execPath, [path.join(root, "load/report.mjs"), path.join(dir, "none")]).status, 0);
    } finally {
      fs.rmSync(dir, { recursive: true, force: true });
    }
  });
});
