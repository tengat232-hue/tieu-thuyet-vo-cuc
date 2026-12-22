/** Verdicts from raw samples (ALGORITHMS-MATH §14). */
import fs from "node:fs";
import { pathToFileURL } from "node:url";

const MIN_SAMPLES = 2000;
const MAX_CPU_SHARE = 0.7;
const BATCHES = 10;
const T_9 = 2.262;

export function percentileIntervalRanks(n, p = 0.95) {
  const half = 1.96 * Math.sqrt(n * p * (1 - p));
  return [Math.max(1, Math.floor(n * p - half)), Math.min(n, Math.ceil(n * p + half))];
}

const ascending = (samples) => [...samples].sort((a, b) => a - b);
/** Nearest rank; the small term undoes rounding such as 0.95 * 100 = 95.00000000000001. */
const quantile = (sorted, p) => sorted[Math.max(1, Math.ceil(p * sorted.length - 1e-9)) - 1];

export function batchMeansInterval(samples, p = 0.95) {
  const cut = (i) => Math.floor((i * samples.length) / BATCHES);
  const q = Array.from({ length: BATCHES }, (_, i) => quantile(ascending(samples.slice(cut(i), cut(i + 1))), p));
  const mean = q.reduce((a, b) => a + b, 0) / BATCHES;
  const variance = q.reduce((sum, x) => sum + (x - mean) ** 2, 0) / (BATCHES - 1);
  const half = T_9 * Math.sqrt(variance / BATCHES);
  return { low: mean - half, high: mean + half };
}

export function evaluateStage({ samplesMs, barMs, cpuShare, p = 0.95 }) {
  const sorted = ascending(samplesMs);
  const n = sorted.length;
  const [lowRank, highRank] = percentileIntervalRanks(n, p);
  const interval = { low: sorted[lowRank - 1], high: sorted[highRank - 1], lowRank, highRank };
  const batches = batchMeansInterval(samplesMs, p);
  const reasons = [];
  if (n < MIN_SAMPLES) reasons.push(`${n} samples, at least ${MIN_SAMPLES} are needed`);
  if (!(interval.high < barMs)) reasons.push(`interval ends at ${interval.high} ms, the bar is ${barMs} ms`);
  if (!(batches.high < barMs)) reasons.push(`batch means end at ${batches.high} ms, the bar is ${barMs} ms`);
  if (!(cpuShare <= MAX_CPU_SHARE)) reasons.push(`CPU share ${cpuShare ?? "unknown"}, at most ${MAX_CPU_SHARE}`);
  const [p50, p95, p99] = [0.5, 0.95, 0.99].map((x) => quantile(sorted, x));
  return { n, p50, p95, p99, p99OverP50: p99 / p50, interval, batches, cpuShare, pass: reasons.length === 0, reasons };
}

function jsonLines(text) {
  return text.split("\n").flatMap((line) => {
    try {
      return [JSON.parse(line)];
    } catch {
      return [];
    }
  });
}

export function samplesFromK6(text) {
  const points = jsonLines(text)
    .filter((l) => l?.type === "Point" && l.metric === "http_req_duration" && l.data.tags?.endpoint)
    .map((l) => ({ time: Date.parse(l.data.time), ms: l.data.value, endpoint: l.data.tags.endpoint }))
    .sort((a, b) => a.time - b.time);
  const out = {};
  for (const { endpoint, ms } of points) (out[endpoint] ??= []).push(ms);
  return out;
}

export function samplesFromApiLog(text, route) {
  return jsonLines(text)
    .map((l) => ({ ...l, ...l?.fields }))
    .filter((l) => l.route === route && typeof l.latency_ms === "number")
    .map((l) => l.latency_ms);
}

export function longest5xxBurst(points) {
  const times = ascending(points.filter((p) => p.status >= 500).map((p) => p.time));
  let longest = 0;
  let start = times[0];
  times.forEach((time, i) => {
    if (i > 0 && time - times[i - 1] > 1000) start = time;
    longest = Math.max(longest, time - start);
  });
  return longest / 1000;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const [file, barMs, cpuShare] = process.argv.slice(2);
  if (!file || file === "--help") console.log("usage: node load/verdict.mjs <k6-raw.json> <bar-ms> <cpu-share>");
  else {
    const all = Object.entries(samplesFromK6(fs.readFileSync(file, "utf8"))).map(([endpoint, samplesMs]) => [
      endpoint,
      evaluateStage({ samplesMs, barMs: Number(barMs), cpuShare: Number(cpuShare) }),
    ]);
    console.log(JSON.stringify(Object.fromEntries(all), null, 2));
    process.exitCode = all.length > 0 && all.every(([, r]) => r.pass) ? 0 : 1;
  }
}
