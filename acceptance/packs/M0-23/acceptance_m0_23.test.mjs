import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { describe, it } from "node:test";
import { loadWeights, pickStory, requireBasicAuth } from "../lib/traffic.js";
import { evaluateStage, percentileIntervalRanks } from "../verdict.mjs";

const ROOT = process.env.VOCUC_REPO_ROOT ?? path.resolve(import.meta.dirname, "../..");

function readLoad(name) {
  return fs.readFileSync(path.join(ROOT, "load", name), "utf8");
}

function mulberry32(seed) {
  let state = seed >>> 0;
  return () => {
    state = (state + 0x6d2b79f5) >>> 0;
    let t = Math.imul(state ^ (state >>> 15), 1 | state);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

function makeZipfManifest(n) {
  const raw = Array.from({ length: n }, (_, i) => 1 / Math.pow(i + 1, 1.1));
  const sum = raw.reduce((a, b) => a + b, 0);
  return {
    stories: raw.map((w, i) => ({ slug: `story-${i + 1}`, weight: w / sum })),
  };
}

describe("traffic", () => {
  it("split_80_20", () => {
    const entries = loadWeights(makeZipfManifest(100));
    const topCount = Math.floor(entries.length * 0.2);
    const topSlugs = new Set(entries.slice(0, topCount).map((e) => e.slug));
    const rng = mulberry32(20261222);
    let popular = 0;
    const total = 10_000;
    for (let i = 0; i < total; i++) {
      if (topSlugs.has(pickStory(entries, rng).slug)) popular++;
    }
    const ratio = popular / total;
    assert.ok(ratio >= 0.78 && ratio <= 0.82, `expected 0.80 +- 0.02, got ${ratio}`);
  });

  it("weights_from_manifest", () => {
    const manifest = {
      stories: [
        { slug: "rare", weight: 0.1 },
        { slug: "top", weight: 0.6 },
        { slug: "mid", weight: 0.3 },
      ],
    };
    const loaded = loadWeights(manifest);
    assert.equal(loaded.length, 3);
    assert.equal(loaded[0].slug, "top");
    assert.equal(loaded[2].slug, "rare");
    const total = loaded.reduce((a, e) => a + e.weight, 0);
    assert.ok(Math.abs(total - 1) < 1e-6);
    assert.throws(() => loadWeights({ stories: [] }));
  });
});

describe("config", () => {
  it("missing_auth_fails_fast", () => {
    assert.throws(() => requireBasicAuth({}), /BASIC_AUTH/);
    assert.throws(() => requireBasicAuth({ BASIC_AUTH: "" }), /BASIC_AUTH/);
    assert.equal(requireBasicAuth({ BASIC_AUTH: "user:pass" }), "user:pass");
  });
});

describe("thresholds", () => {
  it("match_roadmap", () => {
    const l1 = readLoad("l1-origin-300.js");
    assert.match(l1, /http_req_duration\{type:page\}/);
    assert.match(l1, /p\(95\)<800/);
    assert.match(l1, /http_req_failed/);
    assert.match(l1, /rate<0\.001/);

    const l2 = readLoad("l2-origin-1000.js");
    assert.doesNotMatch(l2, /thresholds\s*:/);

    const l4 = readLoad("l4-spike.js");
    assert.match(l4, /PUBLISH_AT/);
    assert.match(l4, /p\(95\)<800/);

    const l5 = readLoad("l5-beacons.js");
    assert.match(l5, /\/api\/v1\/reads/);
    assert.match(l5, /p\(95\)<5/);
    assert.match(l5, /summary\.json/);

    const l6 = readLoad("l6-restart.js");
    assert.match(l6, /10m/);
    assert.match(l6, /5s|5000/);

    const justfile = fs.readFileSync(path.join(ROOT, "justfile"), "utf8");
    assert.match(justfile, /^load-smoke:/m);
  });
});

describe("scenarios", () => {
  it("open_model_for_spike_and_beacons", () => {
    const l4 = readLoad("l4-spike.js");
    assert.match(l4, /ramping-arrival-rate/);
    const l5 = readLoad("l5-beacons.js");
    assert.match(l5, /constant-arrival-rate/);
    const traffic = readLoad("lib/traffic.js");
    assert.match(traffic, /(constant|ramping)-arrival-rate/);
    assert.ok(fs.existsSync(path.join(ROOT, "load/l3-cold.js")));
    assert.ok(fs.existsSync(path.join(ROOT, "load/README.md")));
  });
});

describe("verdict", () => {
  it("p95_interval_matches_reference", () => {
    assert.deepEqual(percentileIntervalRanks(2000, 0.95), [1880, 1920]);
    const samples = Array.from({ length: 2000 }, (_, i) => i + 1);
    const res = evaluateStage(samples, 2000, 0.95);
    assert.equal(res.n, 2000);
    assert.equal(res.interval.lowRank, 1880);
    assert.equal(res.interval.highRank, 1920);
    assert.equal(res.interval.low, 1880);
    assert.equal(res.interval.high, 1920);
    assert.equal(res.pass, true);
    const fail = evaluateStage(samples, 1900, 0.95);
    assert.equal(fail.pass, false);
  });

  it("too_few_samples_fails", () => {
    const samples = Array.from({ length: 1999 }, () => 10);
    const res = evaluateStage(samples, 800, 0.95);
    assert.equal(res.n, 1999);
    assert.equal(res.pass, false);
    assert.match(res.reason ?? "", /2000|sample/i);
  });

  it("vectors_percentile_interval", () => {
    const vectors = JSON.parse(
      fs.readFileSync(path.join(ROOT, "testdata/vectors/load.percentile_interval.json"), "utf8"),
    );
    for (const c of vectors.cases) {
      assert.deepEqual(
        percentileIntervalRanks(c.n, c.p),
        c.expected_ranks,
        `n=${c.n} p=${c.p}`,
      );
    }
  });
});
