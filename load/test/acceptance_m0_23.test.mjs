/**
 * Acceptance tests for M0-23: load plan, traffic model and verdicts.
 * PROTECTED (ADR-048): a module branch must not change it.
 */
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { describe, it } from "node:test";
import { fileURLToPath } from "node:url";
import { CHAPTERS, PLAN, RUNS, THINK_SECONDS, plannedSamples } from "../lib/plan.js";
import { chaptersToRead, loadWeights, pickStory, settings, thinkTime } from "../lib/traffic.js";
import {
  batchMeansInterval,
  evaluateStage,
  longest5xxBurst,
  percentileIntervalRanks,
  samplesFromApiLog,
  samplesFromK6,
} from "../verdict.mjs";

const ROOT = process.env.VOCUC_REPO_ROOT ?? path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..");
const read = (name) => fs.readFileSync(path.join(ROOT, name), "utf8");
const vectors = (name) => JSON.parse(read(`testdata/vectors/${name}.json`)).cases;

function mulberry32(seed) {
  let state = seed >>> 0;
  return () => {
    state = (state + 0x6d2b79f5) >>> 0;
    let t = Math.imul(state ^ (state >>> 15), 1 | state);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

/** k6 durations: "90s", "10m", "1m30s". */
function seconds(text) {
  const parts = [...text.matchAll(/(\d+(?:\.\d+)?)(ms|h|m|s)/g)];
  assert.ok(parts.length > 0, `duration ${text}`);
  return parts.reduce((sum, [, n, unit]) => sum + n * { ms: 0.001, s: 1, m: 60, h: 3600 }[unit], 0);
}

/** Requests that an arrival-rate scenario starts. */
function arrivals(s) {
  const unit = seconds(s.timeUnit ?? "1s");
  if (s.executor === "constant-arrival-rate") return (s.rate / unit) * seconds(s.duration);
  assert.equal(s.executor, "ramping-arrival-rate");
  let from = s.startRate ?? 0;
  let total = 0;
  for (const stage of s.stages) {
    total += ((from + stage.target) / 2 / unit) * seconds(stage.duration);
    from = stage.target;
  }
  return total;
}

const near = (a, b, share, what) => assert.ok(Math.abs(a - b) <= share * b, `${what}: ${a}, expected about ${b}`);

describe("traffic", () => {
  it("split_80_20", () => {
    const raw = Array.from({ length: 100 }, (_, i) => ({ slug: `s${i}`, weight: 1 / (i + 1) ** 1.1 }));
    const entries = loadWeights({ stories: raw });
    const top = new Set(entries.slice(0, 20).map((e) => e.slug));
    const rand = mulberry32(20261222);
    const picks = Array.from({ length: 10_000 }, () => pickStory(entries, rand).slug);
    const popular = picks.filter((slug) => top.has(slug));
    near(popular.length / picks.length, 0.8, 0.025, "popular share");
    // Inside the top 20%, the weights still decide.
    const inTop = raw.slice(0, 20).reduce((sum, e) => sum + e.weight, 0);
    near(popular.filter((slug) => slug === "s0").length / popular.length, raw[0].weight / inTop, 0.05, "first story");
    const rare = picks.filter((slug) => !top.has(slug));
    assert.ok(new Set(rare).size > 70, "every rare story has its turn");
  });

  it("weights_from_manifest", () => {
    const manifest = { stories: [{ slug: "rare", weight: 0.1 }, { slug: "top", weight: 0.6 }, { slug: "mid", weight: 0.3 }] };
    assert.deepEqual(loadWeights(manifest).map((e) => e.slug), ["top", "mid", "rare"]);
    assert.equal(manifest.stories[0].slug, "rare", "the manifest is not changed");
    assert.throws(() => loadWeights({ stories: [] }), /stor/i);
  });

  it("small_manifest_works", () => {
    const one = loadWeights({ stories: [{ slug: "only", weight: 1 }] });
    for (const r of [0, 0.5, 0.79, 0.81, 0.999999]) assert.equal(pickStory(one, () => r).slug, "only");
  });

  it("reader_behaviour", () => {
    assert.deepEqual([THINK_SECONDS, CHAPTERS], [[20, 90], [1, 5]]);
    const rand = mulberry32(7);
    const chapters = Array.from({ length: 10_000 }, () => chaptersToRead(rand));
    assert.deepEqual([...new Set(chapters)].sort(), [1, 2, 3, 4, 5]);
    near(chapters.reduce((a, b) => a + b, 0) / 10_000, 3, 0.02, "mean chapters");
    const think = Array.from({ length: 10_000 }, () => thinkTime(rand));
    assert.ok(Math.min(...think) >= 20 && Math.max(...think) <= 90);
    assert.ok(Math.min(...think) < 21 && Math.max(...think) > 89, "the whole range is used");
    near(think.reduce((a, b) => a + b, 0) / 10_000, 55, 0.02, "mean think time");
  });
});

describe("config", () => {
  const good = { BASE_URL: "https://test.example", BASIC_AUTH: "user:pa:ss", LOAD_TEST_KEY: "the-key", CACHE_STATE: "warm" };

  it("settings_complete", () => {
    const s = settings({ ...good, BASE_URL: "https://test.example/" });
    assert.equal(s.baseUrl, "https://test.example", "no slash at the end");
    assert.equal(s.cache, "warm");
    const headers = Object.fromEntries(Object.entries(s.headers).map(([k, v]) => [k.toLowerCase(), v]));
    assert.equal(headers["x-vocuc-load-test"], "the-key");
    assert.equal(headers.authorization, `Basic ${Buffer.from("user:pa:ss").toString("base64")}`);
  });

  it("missing_setting_fails_fast", () => {
    for (const name of Object.keys(good)) {
      const { [name]: _, ...rest } = good;
      for (const env of [rest, { ...rest, [name]: "" }]) {
        assert.throws(() => settings(env), (e) => {
          assert.match(e.message, new RegExp(name));
          assert.doesNotMatch(e.message, /pa:ss|the-key/, "no secret in the message");
          return true;
        });
      }
    }
    assert.throws(() => settings({ ...good, CACHE_STATE: "lukewarm" }), /CACHE_STATE/);
    assert.throws(() => settings({ ...good, BASIC_AUTH: "no-colon-secret" }), (e) => {
      assert.match(e.message, /BASIC_AUTH/);
      assert.doesNotMatch(e.message, /no-colon-secret/);
      return true;
    });
  });

  it("production_is_refused", () => {
    for (const url of [
      "https://thuvienvocuc.duckdns.org",
      "http://thuvienvocuc.duckdns.org:8443/x",
      "https://ThuVienVoCuc.DuckDNS.org",
      "https://thuvienvocuc.duckdns.org./",
      "https://www.thuvienvocuc.duckdns.org",
      "https://user@thuvienvocuc.duckdns.org/",
    ]) {
      assert.throws(() => settings({ ...good, BASE_URL: url }), /production/i, url);
    }
    settings({ ...good, BASE_URL: "http://127.0.0.1:3000" });
  });
});

describe("plan", () => {
  const all = ["l1", "l2", "l3", "l4", "l5", "l6"];

  it("thresholds_match_roadmap", () => {
    assert.deepEqual(Object.keys(PLAN).sort(), all);
    const page = { "http_req_duration{type:page}": ["p(95)<800"] };
    assert.deepEqual(PLAN.l1.thresholds, { ...page, http_req_failed: ["rate<0.001"] });
    assert.deepEqual(PLAN.l4.thresholds, page);
    for (const name of ["l2", "l3", "l5", "l6"]) assert.deepEqual(PLAN[name].thresholds ?? {}, {}, name);
  });

  it("readers_are_closed_the_rest_is_open", () => {
    for (const [name, target] of [["l1", 300], ["l2", 1000], ["l6", 300]]) {
      const readers = PLAN[name].scenarios.readers;
      const holds = readers.stages
        ? readers.stages.filter((s, i) => s.target === target && readers.stages[i - 1]?.target === target)
        : [{ duration: readers.duration }];
      assert.match(readers.executor, /^(ramping|constant)-vus$/, name);
      assert.equal(Math.max(...(readers.stages ?? [{ target: readers.vus }]).map((s) => s.target)), target, name);
      assert.ok(holds.reduce((sum, s) => sum + seconds(s.duration), 0) >= 600, `${name} holds ${target} readers for 10 min`);
    }
    for (const name of all) {
      for (const [key, s] of Object.entries(PLAN[name].scenarios)) {
        if (key === "readers") continue;
        assert.match(s.executor, /^(ramping|constant)-arrival-rate$/, `${name} ${key}`);
        assert.ok(s.preAllocatedVUs > 0, `${name} ${key}: k6 needs preAllocatedVUs`);
      }
    }
    assert.ok(PLAN.l1.scenarios.bots && PLAN.l2.scenarios.bots, "bots are part of normal traffic");
    assert.ok(PLAN.l3.scenarios.cold);
  });

  it("enough_samples_for_a_verdict", () => {
    assert.deepEqual(RUNS, { l1: 3, l2: 1, l3: 1, l4: 1, l5: 1, l6: 1 });
    const views = (300 / 55) * 600 * 3; // readers / mean think time * seconds * runs
    const l1 = plannedSamples("l1");
    near(l1.story, views / 4, 0.02, "one story page per three chapters");
    near(l1.chapter, (views * 3) / 4, 0.02, "chapters");
    const l4 = plannedSamples("l4");
    near(l4.chapter, arrivals(PLAN.l4.scenarios.spike), 0.01, "L4");
    assert.ok(l4.chapter >= 2500);
    assert.equal(PLAN.l4.scenarios.spike.stages.reduce((sum, s) => sum + seconds(s.duration), 0), 60);
    const l5 = plannedSamples("l5");
    near(l5.reads, arrivals(PLAN.l5.scenarios.beacons), 0.01, "L5");
    near(l5.reads, 2500, 0.01, "three times 1,000 readers / 720 s, for 10 min");
    assert.equal(seconds(PLAN.l5.scenarios.beacons.duration), 600);
    for (const n of [l1.story, l1.chapter, l4.chapter, l5.reads]) assert.ok(n >= 2000, `${n} samples`);
  });

  it("scripts_use_the_plan", () => {
    const files = { l1: "l1-origin-300", l2: "l2-origin-1000", l3: "l3-cold", l4: "l4-spike", l5: "l5-beacons", l6: "l6-restart" };
    for (const [name, file] of Object.entries(files)) {
      const text = read(`load/${file}.js`);
      assert.match(text, /from ["']\.\/lib\/plan\.js["']/, file);
      assert.match(text, new RegExp(`options\\s*=\\s*PLAN\\.${name}\\b`), file);
      assert.match(text, /settings\(__ENV\)/, file);
      assert.match(text, /endpoint/, `${file} tags its requests`);
    }
    assert.match(read("load/l4-spike.js"), /PUBLISH_AT/);
    assert.match(read("load/l5-beacons.js"), /\/api\/v1\/reads/);
    assert.match(read("justfile"), /^load-smoke:/m);
    assert.ok(read("load/README.md").length > 0);
  });
});

describe("verdict", () => {
  const steady = (n, ms = 100) => Array.from({ length: n }, (_, i) => ms + (i % 10));

  it("p95_interval_matches_reference", () => {
    const samples = Array.from({ length: 2000 }, (_, i) => ((i * 7) % 2000) + 1); // 1 to 2000, mixed
    const copy = [...samples];
    const r = evaluateStage({ samplesMs: samples, barMs: 2001, cpuShare: 0.5 });
    assert.deepEqual(samples, copy, "the samples are not reordered");
    assert.deepEqual(r.interval, { low: 1880, high: 1920, lowRank: 1880, highRank: 1920 });
    assert.deepEqual([r.n, r.p50, r.p95, r.p99, r.p99OverP50], [2000, 1000, 1900, 1980, 1.98]);
    assert.deepEqual([r.pass, r.reasons, r.cpuShare], [true, [], 0.5]);
  });

  it("vectors_percentile_interval", () => {
    for (const c of vectors("load.percentile_interval")) {
      assert.deepEqual(percentileIntervalRanks(c.n, c.p), c.expected_ranks, `n=${c.n} p=${c.p}`);
    }
    assert.deepEqual(percentileIntervalRanks(2000), [1880, 1920]);
  });

  it("vectors_batch_means", () => {
    for (const c of vectors("load.batch_means")) {
      const { low, high } = batchMeansInterval(c.samples, c.p);
      near(low, c.expected[0], 1e-9, `low, n=${c.samples.length}`);
      near(high, c.expected[1], 1e-9, `high, n=${c.samples.length}`);
    }
  });

  it("each_rule_alone_fails_the_stage", () => {
    const ok = { samplesMs: steady(2000), barMs: 800, cpuShare: 0.7 };
    assert.equal(evaluateStage(ok).pass, true, "exactly 2,000 samples and 70% pass");
    const only = (change, reason) => {
      const r = evaluateStage({ ...ok, ...change });
      assert.equal(r.pass, false);
      assert.equal(r.reasons.length, 1, r.reasons.join("; "));
      assert.match(r.reasons[0], reason);
    };
    only({ samplesMs: steady(1999) }, /2,?000|sample/i);
    only({ cpuShare: 0.701 }, /cpu/i);
    only({ cpuShare: undefined }, /cpu/i);
    only({ cpuShare: Number.NaN }, /cpu/i);
    // 3% of all requests are slow, all at the end: the p95 of the whole stage hides them.
    const drift = steady(3000).map((ms, i) => (i >= 2910 ? 9000 : ms));
    only({ samplesMs: drift }, /batch/i);
    // A bar equal to the upper end is not met.
    const flat = Array.from({ length: 2000 }, () => 100);
    const r = evaluateStage({ samplesMs: flat, barMs: 100, cpuShare: 0.1 });
    assert.equal(r.pass, false);
    assert.equal(r.reasons.length, 2, "interval and batch means");
    assert.equal(evaluateStage({ samplesMs: [], barMs: 800, cpuShare: 0.1 }).pass, false);
  });

  it("wrong_pass_rate_on_dependent_samples", () => {
    // M/M/1 at 50% load: response times with a known p95 of ln(20) / (1 - 0.5), and strong dependence.
    const rand = mulberry32(42);
    const exp = (mean) => -Math.log(1 - rand()) * mean;
    const bar = Math.log(20) / 0.5;
    let wrong = 0;
    for (let run = 0; run < 1000; run++) {
      let wait = exp(2) - exp(1); // forget the empty start
      const samplesMs = [];
      for (let i = 0; i < 3200; i++) {
        const service = exp(1);
        wait = Math.max(0, wait);
        if (i >= 200) samplesMs.push(wait + service);
        wait += service - exp(2);
      }
      if (evaluateStage({ samplesMs, barMs: bar, cpuShare: 0.5 }).pass) wrong++;
    }
    // Measured: 8% with batch means, 25% with the interval rule alone (ALGORITHMS-MATH §14).
    assert.ok(wrong / 1000 < 0.12, `a system exactly on the bar passed in ${wrong} of 1,000 runs`);
  });

  it("reads_k6_output", () => {
    const point = (time, value, endpoint, metric = "http_req_duration") =>
      JSON.stringify({ type: "Point", metric, data: { time, value, tags: { endpoint, status: "200" } } });
    const text = [
      JSON.stringify({ type: "Metric", metric: "http_req_duration", data: {} }),
      point("2026-12-22T10:00:02.5+07:00", 30, "story"),
      point("2026-12-22T03:00:01.123456789Z", 10, "story"),
      point("2026-12-22T03:00:02Z", 20, "story"),
      point("2026-12-22T03:00:02Z", 5, "chapter"),
      point("2026-12-22T03:00:02Z", 999, "chapter", "http_req_waiting"),
      "",
    ].join("\n");
    assert.deepEqual(samplesFromK6(text), { story: [10, 20, 30], chapter: [5] });
  });

  it("reads_api_log", () => {
    const text = [
      "starting",
      '{"level":"INFO","fields":{"route":"/api/v1/reads","status":204,"latency_ms":3}}',
      '{"route":"/api/v1/reads","status":204,"latency_ms":0}',
      '{"route":"/api/v1/stories/{slug}","status":200,"latency_ms":9}',
      '{"route":"/api/v1/reads"',
      "null",
    ].join("\n");
    assert.deepEqual(samplesFromApiLog(text, "/api/v1/reads"), [3, 0]);
  });

  it("longest_error_burst", () => {
    const at = (time, status) => ({ time, status });
    assert.equal(longest5xxBurst([]), 0);
    assert.equal(longest5xxBurst([at(0, 200), at(10, 404)]), 0);
    // One burst of 1.8 s with good answers in between; a later one of 1.0 s; times not in order.
    const points = [at(9000, 503), at(0, 500), at(900, 502), at(950, 200), at(1800, 503), at(10_000, 504), at(5000, 429)];
    assert.equal(longest5xxBurst(points), 1.8);
    assert.equal(longest5xxBurst([at(0, 500), at(1000, 500)]), 1, "exactly 1 s apart is one burst");
    assert.equal(longest5xxBurst([at(0, 500), at(1001, 500)]), 0);
  });
});
