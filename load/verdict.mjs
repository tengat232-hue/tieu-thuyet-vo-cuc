// Pass or fail, computed from raw samples (ALGORITHMS-MATH §14). As a command: node load/verdict.mjs --help
import fs from "node:fs";
import { pathToFileURL } from "node:url";
import { parseArgs } from "node:util";

const MIN_SAMPLES = 2000;
const MAX_CPU_SHARE = 0.7;
const Z = 1.96; // normal distribution, 95%
const BATCHES = 10;
const T = 2.262; // Student's t, 95%, BATCHES - 1 degrees of freedom
const BURST_GAP_MS = 1000;

/** A sorted copy. NaN goes to the end, so a broken sample can only make a verdict worse. */
const sorted = (samples) => Float64Array.from(samples).sort();

/** Nearest rank. NaN when there are no samples. */
const quantile = (ascending, p) => ascending[Math.ceil(p * ascending.length) - 1] ?? NaN;

/** 95% interval of the p-quantile of n samples, as ranks from 1, rounded outwards. No assumption about the shape. */
export function percentileIntervalRanks(n, p = 0.95) {
  const half = Z * Math.sqrt(n * p * (1 - p));
  return [Math.max(1, Math.floor(n * p - half)), Math.min(n, Math.ceil(n * p + half))];
}

/** 95% interval of the p-quantile from the quantiles of 10 batches; samples in time order. It holds for a queue too. */
export function batchMeansInterval(samples, p = 0.95) {
  const cut = (i) => Math.floor((i * samples.length) / BATCHES);
  const quantiles = Array.from({ length: BATCHES }, (_, i) => quantile(sorted(samples.slice(cut(i), cut(i + 1))), p));
  const mean = quantiles.reduce((sum, q) => sum + q, 0) / BATCHES;
  const variance = quantiles.reduce((sum, q) => sum + (q - mean) ** 2, 0) / (BATCHES - 1);
  const half = T * Math.sqrt(variance / BATCHES);
  return { low: mean - half, high: mean + half };
}

/**
 * One stage: samples in time order, the bar in ms, and the highest share of its CPU limit that any container used.
 * Written as "not below the bar": without data (NaN) a rule fails.
 */
export function evaluateStage({ samplesMs, barMs, cpuShare, p = 0.95 }) {
  const n = samplesMs.length;
  const ascending = sorted(samplesMs);
  const [lowRank, highRank] = percentileIntervalRanks(n, p);
  const interval = { low: ascending[lowRank - 1], high: ascending[highRank - 1], lowRank, highRank };
  const batches = batchMeansInterval(samplesMs, p);
  const [p50, p95, p99] = [0.5, 0.95, 0.99].map((q) => quantile(ascending, q));

  const reasons = [];
  const percent = `p${p * 100}`;
  if (n < MIN_SAMPLES) reasons.push(`only ${n} samples, at least ${MIN_SAMPLES} are needed`);
  if (!(interval.high < barMs)) {
    reasons.push(`interval of ${percent}: the upper end ${interval.high} ms is not below ${barMs} ms`);
  }
  if (!(batches.high < barMs)) {
    reasons.push(`batch means of ${percent}: the upper end ${batches.high.toFixed(1)} ms is not below ${barMs} ms`);
  }
  if (!Number.isFinite(cpuShare)) reasons.push("the CPU share is unknown");
  else if (cpuShare > MAX_CPU_SHARE) {
    reasons.push(`a container used ${(cpuShare * 100).toFixed(1)}% of its CPU limit, at most ${MAX_CPU_SHARE * 100}% is allowed`);
  }
  return { n, p50, p95, p99, p99OverP50: p99 / p50, interval, batches, cpuShare, pass: reasons.length === 0, reasons };
}

/** The objects of a file with one JSON object per line. Every other line is skipped. */
function* jsonLines(text) {
  for (const line of text.split("\n")) {
    let value;
    try {
      value = JSON.parse(line);
    } catch {
      // not JSON: a banner or a line that was cut off
    }
    if (value) yield value;
  }
}

/** k6's raw output (`k6 run --out json=…`) → { endpoint: [ms, …] }, in time order. */
export function samplesFromK6(text) {
  const points = [];
  for (const { type, metric, data } of jsonLines(text)) {
    if (type !== "Point" || metric !== "http_req_duration" || !data.tags.endpoint) continue;
    points.push({ time: Date.parse(data.time), ms: data.value, endpoint: data.tags.endpoint });
  }
  points.sort((a, b) => a.time - b.time);
  const samples = new Map();
  for (const { endpoint, ms } of points) {
    if (!samples.has(endpoint)) samples.set(endpoint, []);
    samples.get(endpoint).push(ms);
  }
  return Object.fromEntries(samples);
}

/** The API's own request log → latency_ms of one route, in the order of the log. */
export function samplesFromApiLog(text, route) {
  const samples = [];
  for (const line of jsonLines(text)) {
    const entry = line.fields ?? line;
    if (entry.route === route) samples.push(entry.latency_ms);
  }
  return samples;
}

/** Seconds from the first to the last 5xx of the longest burst; `points` = { time in ms, status }, in any order. */
export function longest5xxBurst(points) {
  const times = points
    .filter(({ status }) => status >= 500 && status < 600)
    .map(({ time }) => time)
    .sort((a, b) => a - b);
  let longest = 0;
  let start = times[0];
  times.forEach((time, i) => {
    if (time - times[i - 1] > BURST_GAP_MS) start = time;
    longest = Math.max(longest, time - start);
  });
  return longest / 1000;
}

const HELP = `Usage: node load/verdict.mjs --bar <ms> --cpu <share> [--endpoint <name>]... [--route <route>] <file>...

Judges the p95 of a load test and prints the numbers as JSON.

  <file>            raw output of k6 (k6 run --out json=<file>), one or more runs in the order they were made
  --bar <ms>        the p95 must be below this
  --cpu <share>     highest share of its CPU limit that any container used, such as 0.42
  --endpoint <name> judge only this endpoint of k6 (story, chapter, reads); may be repeated; default: all in the file
  --route <route>   the files are logs of the API: judge latency_ms of this route, such as /api/v1/reads

Exit code: 0 every endpoint passes, 1 one fails or there are no samples, 2 wrong arguments or unreadable file.
`;

function main(args) {
  let input;
  try {
    const options = {
      bar: { type: "string" },
      cpu: { type: "string" },
      endpoint: { type: "string", multiple: true },
      route: { type: "string" },
      help: { type: "boolean" },
    };
    const { values, positionals } = parseArgs({ args, allowPositionals: true, options });
    if (values.help) {
      process.stdout.write(HELP);
      return 0;
    }
    if (!values.bar || !values.cpu || positionals.length === 0) throw new Error("--bar, --cpu and a file are needed");
    input = { ...values, text: positionals.map((file) => String(fs.readFileSync(file))).join("\n") };
  } catch (e) {
    process.stderr.write(`${e.message}\n\n${HELP}`);
    return 2;
  }
  const { route, text } = input;
  const samples = route ? { [route]: samplesFromApiLog(text, route) } : samplesFromK6(text);
  const stages = (input.endpoint ?? Object.keys(samples)).map((name) => [
    name,
    evaluateStage({ samplesMs: samples[name] ?? [], barMs: Number(input.bar), cpuShare: Number(input.cpu) }),
  ]);
  process.stdout.write(`${JSON.stringify(Object.fromEntries(stages), null, 2)}\n`);
  return stages.length > 0 && stages.every(([, stage]) => stage.pass) ? 0 : 1;
}

if (import.meta.url === pathToFileURL(String(process.argv[1])).href) process.exitCode = main(process.argv.slice(2));
