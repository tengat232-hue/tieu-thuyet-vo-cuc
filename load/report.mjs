/** Report of the load runs L1–L6 (M0-24): verdicts are computed from raw data. `node load/report.mjs <folder>` */
import fs from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";
import { evaluateStage, longest5xxBurst, samplesFromApiLog, samplesFromK6 } from "./verdict.mjs";

const PAGE_BAR = 800;
const API_BAR = 5;
const MAX_FAILED = 0.001;
const MAX_BURST_SECONDS = 5;
const L1_RUNS = 3;
const ENDPOINTS = { l1: ["story", "chapter"], l4: ["chapter"] };

export function usage(csv, fromMs, toMs) {
  const series = {};
  for (const line of (csv ?? "").split("\n").slice(1)) {
    const [time, name, ...rest] = line.split(",");
    if (rest.length !== 7 || +time < fromMs || +time > toMs) continue;
    const [cpu, limit, memory, memoryLimit, throttled, , oom] = rest.map(Number);
    (series[name] ??= []).push({ time: +time, cpu, limit, memory: memory / memoryLimit, throttled, oom });
  }
  const out = {};
  for (const [name, rows] of Object.entries(series)) {
    const sum = { cpu: 0, throttled: 0, oom: 0 };
    let restarts = 0;
    let peak = 0;
    for (let i = 1; i < rows.length; i++) {
      const [a, b] = [rows[i - 1], rows[i]];
      const restarted = b.cpu < a.cpu;
      if (restarted) restarts++;
      const used = (key) => b[key] - (restarted ? 0 : a[key]);
      for (const key of Object.keys(sum)) sum[key] += used(key);
      peak = Math.max(peak, used("cpu") / (b.limit * (b.time - a.time) * 1000));
    }
    const micros = (rows.at(-1).time - rows[0].time) * 1000;
    out[name] = {
      cpuShare: micros > 0 ? sum.cpu / (rows[0].limit * micros) : undefined,
      peakCpuShare: peak,
      memoryShare: Math.max(...rows.map((r) => r.memory)),
      throttledShare: micros > 0 ? sum.throttled / micros : undefined,
      oomKills: sum.oom,
      restarts,
    };
  }
  return out;
}

const parse = (text) =>
  (text ?? "").split("\n").flatMap((line) => {
    try {
      return [JSON.parse(line)];
    } catch {
      return [];
    }
  });

/** Everything of one run that lies inside its measured window. */
function measured({ meta, k6, metrics, apiLog }) {
  const [from, to] = [Date.parse(meta.from), Date.parse(meta.to)];
  const inside = (time) => Date.parse(time) >= from && Date.parse(time) <= to;
  const points = parse(k6).filter((l) => l.type === "Point" && inside(l.data.time));
  const log = parse(apiLog).filter((l) => inside(l.timestamp));
  const lines = (list) => list.map((l) => JSON.stringify(l)).join("\n");
  return { meta, usage: usage(metrics, from, to), points, k6: lines(points), log: lines(log) };
}

function worst(runs) {
  const out = {};
  for (const run of runs) {
    for (const [name, u] of Object.entries(run.usage)) {
      out[name] ??= {};
      for (const [key, value] of Object.entries(u)) out[name][key] = Math.max(out[name][key] ?? 0, value ?? NaN);
    }
  }
  return out;
}

function entry(scenario, given) {
  if (given.length === 0) return { scenario, status: "NOT RUN", reasons: [], stages: {}, usage: {} };
  const runs = given.map(measured).sort((a, b) => Date.parse(a.meta.from) - Date.parse(b.meta.from));
  const reasons = [];
  const used = worst(runs);
  const containers = Object.entries(used).filter(([name]) => name !== "host");
  const complete = runs.every((r) => Object.keys(r.usage).some((name) => name !== "host"));
  const cpuShare = complete ? Math.max(...containers.map(([, u]) => u.cpuShare)) : undefined;
  if (!complete) reasons.push("no container metrics inside the window");
  for (const [name, u] of containers) {
    if (u.oomKills > 0) reasons.push(`${name}: ${u.oomKills} OOM kill(s), out of memory`);
    else if (!(u.memoryShare < 1)) reasons.push(`${name}: at its memory limit`);
  }

  const samples = {};
  for (const run of runs) for (const [name, ms] of Object.entries(samplesFromK6(run.k6))) (samples[name] ??= []).push(...ms);
  let barMs = PAGE_BAR;
  let judged = ENDPOINTS[scenario] ?? [];
  if (scenario === "l5") {
    for (const name of Object.keys(samples)) delete samples[name];
    samples.reads = runs.flatMap((r) => samplesFromApiLog(r.log, "/api/v1/reads"));
    [barMs, judged] = [API_BAR, ["reads"]];
  }
  const stages = {};
  for (const name of new Set([...judged, ...Object.keys(samples)])) {
    if (!samples[name]?.length) {
      reasons.push(`${name}: no samples`);
      continue;
    }
    stages[name] = evaluateStage({ samplesMs: samples[name], barMs, cpuShare });
    if (judged.includes(name)) reasons.push(...stages[name].reasons.map((r) => `${name}: ${r}`));
  }

  if (scenario === "l1") {
    if (new Set(runs.map((r) => r.meta.run)).size !== L1_RUNS) reasons.push(`${L1_RUNS} different runs are needed`);
    if (runs.some((r) => r.meta.cache !== "warm")) reasons.push("not every run had a warm cache");
    const failed = runs.flatMap((r) => r.points.filter((p) => p.metric === "http_req_failed").map((p) => p.data.value));
    const rate = failed.reduce((a, b) => a + b, 0) / failed.length;
    if (!(rate < MAX_FAILED)) reasons.push(`${(rate * 100).toFixed(2)}% failed requests, the bar is 0.1%`);
  }
  if (scenario === "l4" && runs.some((r) => r.meta.renders !== 1)) {
    reasons.push(`renders: ${runs.map((r) => r.meta.renders ?? "unknown").join(", ")}, expected exactly 1`);
  }
  if (scenario === "l5") {
    for (const { meta } of runs) {
      if (!(meta.expectedReads > 0 && meta.countedReads === meta.expectedReads)) {
        reasons.push(`counted ${meta.countedReads ?? "unknown"} reads, expected ${meta.expectedReads ?? "unknown"}`);
      }
    }
  }
  if (scenario === "l6") {
    const points = runs.flatMap((r) => r.points.filter((p) => p.metric === "http_req_duration"));
    if (points.length === 0) reasons.push("no requests");
    const burst = longest5xxBurst(points.map((p) => ({ time: Date.parse(p.data.time), status: Number(p.data.tags.status) })));
    if (burst > MAX_BURST_SECONDS) reasons.push(`5xx for ${burst} s in a row, the bar is ${MAX_BURST_SECONDS} s`);
    if (complete) for (const name of ["web", "api"]) if (!used[name]?.restarts) reasons.push(`${name} was not restarted`);
  }

  const known = ({ machine }) => /^(arm64|aarch64)$/.test(machine?.arch) && machine.cores === 3;
  let status = reasons.length ? "FAIL" : "PASS";
  if (scenario === "l2" || scenario === "l3") status = "INFO";
  else if (!runs.every((r) => known(r.meta))) status = "NO VERDICT";
  return { scenario, status, reasons: status === "INFO" ? [] : reasons, stages, usage: used };
}

export function evaluate(runs) {
  return ["l1", "l2", "l3", "l4", "l5", "l6"].map((s) => entry(s, runs.filter((r) => r.meta.scenario === s)));
}

const percent = (x) => (Number.isFinite(x) ? `${Math.round(x * 100)}%` : "?");

export function markdown(entries, runs) {
  const out = ["| Scenario | Status | Cache | Machine | Reasons |", "|---|---|---|---|---|"];
  for (const e of entries) {
    const metas = runs.map((r) => r.meta).filter((m) => m.scenario === e.scenario);
    const list = (f) => [...new Set(metas.map(f))].join(", ") || "–";
    const machine = list((m) => (m.machine ? `${m.machine.arch}, ${m.machine.cores} cores` : "unknown"));
    out.push(`| ${e.scenario.toUpperCase()} | ${e.status} | ${list((m) => m.cache)} | ${machine} | ${e.reasons.join("<br>") || "–"} |`);
  }
  out.push("", "| Scenario | Endpoint | Samples | p50 ms | p95 ms | p95 interval | p99 ms | p99/p50 |", "|---|---|---|---|---|---|---|---|");
  for (const e of entries) {
    for (const [name, s] of Object.entries(e.stages)) {
      const [p50, p95, low, high, p99] = [s.p50, s.p95, s.interval.low, s.interval.high, s.p99].map(Math.round);
      out.push(`| ${e.scenario.toUpperCase()} | ${name} | ${s.n} | ${p50} | ${p95} | ${low}–${high} | ${p99} | ${s.p99OverP50.toFixed(1)}${s.p99OverP50 > 5 ? " (finding)" : ""} |`);
    }
  }
  out.push("", "| Scenario | Container | CPU | CPU peak | Throttled | Memory | OOM kills | Restarts |", "|---|---|---|---|---|---|---|---|");
  for (const e of entries) {
    for (const [name, u] of Object.entries(e.usage)) {
      out.push(`| ${e.scenario.toUpperCase()} | ${name} | ${percent(u.cpuShare)} | ${percent(u.peakCpuShare)} | ${percent(u.throttledShare)} | ${percent(u.memoryShare)} | ${u.oomKills} | ${u.restarts} |`);
    }
  }
  return out.join("\n");
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const dir = process.argv[2];
  const read = (run, file) => {
    const at = path.join(dir, run, file);
    return fs.existsSync(at) ? fs.readFileSync(at, "utf8") : undefined;
  };
  const runs = fs.readdirSync(dir).sort().map((run) => ({
    meta: JSON.parse(read(run, "meta.json")),
    k6: read(run, "k6.jsonl"),
    metrics: read(run, "metrics.csv"),
    apiLog: read(run, "api.log"),
  }));
  console.log(markdown(evaluate(runs), runs));
}
