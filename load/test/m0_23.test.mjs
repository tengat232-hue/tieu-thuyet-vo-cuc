/** M0-23: what the acceptance pack does not check. Runs with `node --test`, no dependency. */
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { describe, it } from "node:test";
import { fileURLToPath } from "node:url";
import { PLAN, plannedSamples } from "../lib/plan.js";
import {
  MAX_WAIT_SECONDS,
  beaconRead,
  chaptersToRead,
  coldChapter,
  crawlerPath,
  deviceId,
  loadWeights,
  pickStory,
  secondsUntilPublish,
  settings,
  uniqueReads,
  visit,
} from "../lib/traffic.js";
import { batchMeansInterval, evaluateStage, longest5xxBurst, percentileIntervalRanks, samplesFromApiLog, samplesFromK6 } from "../verdict.mjs";

const HERE = path.dirname(fileURLToPath(import.meta.url));
const ROOT = process.env.VOCUC_REPO_ROOT ?? path.resolve(HERE, "../..");

/** A "random" source that returns the given numbers in turn, then the last one for ever. */
const sequence = (...values) => () => (values.length > 1 ? values.shift() : values[0]);
const near = (a, b) => assert.ok(Math.abs(a - b) < 1e-9, `${a} is not ${b}`);
const message = (fn) => {
  try {
    fn();
  } catch (e) {
    return e.message;
  }
  return assert.fail("nothing was thrown");
};

describe("plan", () => {
  it("k6 finds every function that the plan names", () => {
    const files = { l1: "l1-origin-300", l2: "l2-origin-1000", l3: "l3-cold", l4: "l4-spike", l5: "l5-beacons", l6: "l6-restart" };
    const names = { readers: "reader", bots: "bot", cold: "cold", spike: "spike", beacons: "beacon" };
    for (const [name, file] of Object.entries(files)) {
      const text = fs.readFileSync(path.join(ROOT, `load/${file}.js`), "utf8");
      for (const [key, s] of Object.entries(PLAN[name].scenarios)) {
        assert.equal(s.exec, names[key], `${name} ${key}`);
        assert.ok(text.includes(`export function ${s.exec}(`), `${file} exports ${s.exec}`);
      }
    }
  });

  it("no scenario follows a redirect or keeps bodies, and setup has time", () => {
    for (const [name, options] of Object.entries(PLAN)) {
      assert.equal(options.maxRedirects, 0, name);
      assert.equal(options.discardResponseBodies, true, name);
      assert.equal(options.setupTimeout, name === "l4" ? "30m" : "5m", name);
    }
    assert.ok(MAX_WAIT_SECONDS + 60 < 30 * 60, "L4 waits for PUBLISH_AT and one more minute");
  });

  it("the ramp is at most 2 min and the open scenarios have a fixed length", () => {
    for (const [name, target] of [["l1", 300], ["l2", 1000]]) {
      const { readers, bots } = PLAN[name].scenarios;
      assert.equal(readers.startVUs, 0);
      assert.deepEqual(readers.stages, [{ duration: "2m", target }, { duration: "10m", target }]);
      assert.deepEqual([bots.rate, bots.timeUnit, bots.duration], [1, "1s", "12m"], "as long as the readers");
    }
    assert.deepEqual(PLAN.l3.scenarios.cold.stages, [{ duration: "5m", target: 30 }]);
    // k6 reads the rates per second unless a scenario says otherwise; plannedSamples relies on it.
    assert.equal(PLAN.l3.scenarios.cold.timeUnit, undefined);
    assert.equal(PLAN.l4.scenarios.spike.timeUnit, undefined);
  });

  it("planned samples of every scenario", () => {
    const views = (readers) => (readers / 55) * 600;
    const l1 = plannedSamples("l1");
    near(l1.story, (3 * views(300)) / 4);
    near(l1.chapter, (9 * views(300)) / 4);
    near(plannedSamples("l2").story, views(1000) / 4);
    near(plannedSamples("l6").chapter, (3 * views(300)) / 4);
    assert.deepEqual(plannedSamples("l3"), { story: 0, chapter: 4650 }); // (1 + 30) / 2 * 300 s
    assert.deepEqual(plannedSamples("l4"), { chapter: 2700 }); // 1,500 + 900 + 300
    assert.deepEqual(plannedSamples("l5"), { reads: 2500 });
  });
});

describe("traffic", () => {
  const story = (slug, weight) => ({ slug, weight });
  const six = loadWeights({ stories: ["a", "b", "c", "d", "e", "f"].map((s, i) => story(s, 6 - i)) });

  it("the popular group is one story in five, rounded up", () => {
    // Six stories: a and b are popular.
    const pick = (...values) => pickStory(six, sequence(...values)).slug;
    assert.equal(pick(0, 0), "a");
    assert.equal(pick(0.7999, 0.9999), "b");
    assert.equal(pick(0.8, 0), "c", "80% belongs to the rest");
    assert.equal(pick(0.9999, 0.9999), "f");
    // a has 6 of 11 parts, and its share ends before the limit.
    assert.equal(pick(0, 5.999 / 11), "a");
    assert.equal(pick(0, 6 / 11), "b");
  });

  it("a rounding rest falls on the last story", () => {
    assert.equal(pickStory(six, sequence(0, 1)).slug, "b");
    assert.equal(pickStory(six, sequence(0.9, 1)).slug, "f");
  });

  it("an empty manifest has a clear message", () => {
    assert.equal(message(() => loadWeights({ stories: [] })), "the seed manifest lists no stories");
  });

  it("one to five chapters", () => {
    assert.deepEqual([0, 0.1999, 0.2, 0.9999].map((r) => chaptersToRead(() => r)), [1, 1, 2, 5]);
  });

  it("a visit is the story page and neighbouring chapters", () => {
    // Story a; start 0.95 * 10 = 9 (chapter 10); 3 chapters; then the think times.
    const steps = visit(six, { a: 10 }, sequence(0, 0, 0.95, 0.5, 0, 0.5, 0.9, 1));
    assert.deepEqual(steps, [
      { endpoint: "story", path: "/truyen/a", think: 90 },
      { endpoint: "chapter", path: "/truyen/a/chuong-10", think: 20 },
      { endpoint: "chapter", path: "/truyen/a/chuong-1", think: 55 },
      { endpoint: "chapter", path: "/truyen/a/chuong-2", think: 83 },
    ]);
  });

  it("a crawler opens any chapter of any story", () => {
    const counts = { a: 10, f: 4 };
    assert.equal(crawlerPath(six, counts, sequence(0, 0)), "/truyen/a/chuong-1");
    assert.equal(crawlerPath(six, counts, sequence(0.9999, 0.9999)), "/truyen/f/chuong-4");
  });

  it("cold chapters: each once, the rarest story first, then none", () => {
    const entries = [story("top", 2), story("rare", 1)];
    const counts = { top: 2, rare: 3 };
    const walk = [0, 1, 2, 3, 4, 5].map((i) => coldChapter(entries, counts, i));
    assert.deepEqual(walk, [
      { slug: "rare", number: 1 },
      { slug: "rare", number: 2 },
      { slug: "rare", number: 3 },
      { slug: "top", number: 1 },
      { slug: "top", number: 2 },
      null,
    ]);
    assert.equal(entries[0].slug, "top", "the list is not reversed in place");
  });

  it("beacons: the expected count is the number of different reads", () => {
    const reads = Array.from({ length: 2501 }, (_, i) => beaconRead(i));
    assert.deepEqual(reads.slice(0, 10), [0, 1, 2, 0, 1, 3, 4, 5, 3, 4]);
    for (let n = 0; n <= 25; n++) assert.equal(uniqueReads(n), new Set(reads.slice(0, n)).size, `n=${n}`);
    assert.equal(uniqueReads(2500), 1500);
    assert.equal(new Set(reads).size, uniqueReads(2501));
  });

  it("device cookies are valid and new in every run", () => {
    const now = Date.parse("2026-12-23T10:00:00Z");
    const ids = [now, now + 1].flatMap((run) => [0, 1, 35, 36, 4000].map((device) => deviceId(run, device)));
    assert.equal(new Set(ids).size, ids.length);
    for (const id of ids) {
      const bytes = Buffer.from(id, "base64url");
      assert.equal(bytes.length, 16);
      assert.equal(bytes.toString("base64url"), id, "the server decodes and compares it exactly");
    }
  });

  it("PUBLISH_AT", () => {
    const now = Date.parse("2027-01-05T03:00:00Z");
    const wait = (PUBLISH_AT) => secondsUntilPublish({ PUBLISH_AT }, now);
    assert.equal(wait("2027-01-05T03:01:30Z"), 90);
    assert.equal(wait("2027-01-05T10:01:30.500+07:00"), 90.5);
    assert.equal(wait("2027-01-05T03:00:00Z"), 0);
    assert.equal(wait("2027-01-05T03:25:00Z"), 1500);
    assert.match(message(() => wait("2027-01-05T03:25:01Z")), /^PUBLISH_AT .* 25 minutes/);
    assert.match(message(() => wait("2027-01-05T02:59:59Z")), /^PUBLISH_AT .* past/);
    for (const bad of [undefined, "", "soon", "2027-01-05T03:01:30", "2027-01-05", "2027-01-05T99:00:00Z", "Tue Jan 05 2027 10:01:30 +07:00 (x)"]) {
      assert.match(message(() => wait(bad)), /^PUBLISH_AT must be .* zone/, String(bad));
    }
  });
});

describe("settings", () => {
  const good = { BASE_URL: "https://test.example", BASIC_AUTH: "u:p", LOAD_TEST_KEY: "k", CACHE_STATE: "cold" };

  it("the password is encoded as UTF-8 base64", () => {
    for (const auth of ["u:p", "us:pw", "usr:pw", "u:%41 ~!", "đọc:mật khẩu €😀", "u:>>>???"]) {
      const { headers } = settings({ ...good, BASIC_AUTH: auth });
      assert.equal(headers.Authorization, `Basic ${Buffer.from(auth).toString("base64")}`, auth);
    }
  });

  it("the address is only a scheme, a host and a port", () => {
    for (const url of ["https://test.example", "http://127.0.0.1:3000", "HTTPS://A-1.Test.Example:8443"]) {
      assert.equal(settings({ ...good, BASE_URL: url }).baseUrl, url);
      assert.equal(settings({ ...good, BASE_URL: `${url}//` }).baseUrl, url);
    }
    for (const url of [
      "test.example",
      "ftp://test.example",
      "x https://test.example",
      "https://",
      "https://user:secret@test.example",
      "https://test.example/path",
      "https://test.example:port",
      "https://test.example:80a",
      "https://test.example?x",
      "https://test.example\n",
      "https://thuvienvocuc%2Educkdns.org",
      "https://thuvienvocuc。duckdns.org",
      "https:\\\\test.example",
    ]) {
      const text = message(() => settings({ ...good, BASE_URL: url }));
      assert.match(text, /^BASE_URL must be only/, url);
      assert.doesNotMatch(text, /secret/);
    }
  });

  it("each message says what to do", () => {
    const text = (change) => message(() => settings({ ...good, ...change }));
    assert.equal(text({ LOAD_TEST_KEY: undefined }), "LOAD_TEST_KEY is not set (see load/README.md)");
    assert.match(text({ BASE_URL: "https://THUVIENVOCUC.duckdns.org" }), /^BASE_URL is the production site/);
    for (const bad of [":p", "u:", "up", ":u:p"]) assert.match(text({ BASIC_AUTH: bad }), /^BASIC_AUTH must have the form/, bad);
    for (const bad of ["warmer", "ice cold", "Cold"]) assert.match(text({ CACHE_STATE: bad }), /^CACHE_STATE must be cold or warm/, bad);
    assert.equal(settings(good).cache, "cold");
  });
});

describe("verdict", () => {
  const flat = (n, ms = 100) => Array.from({ length: n }, () => ms);

  it("ranks stay inside the samples", () => {
    assert.deepEqual(percentileIntervalRanks(1), [1, 1]);
    assert.deepEqual(percentileIntervalRanks(10), [8, 10]);
    assert.deepEqual(percentileIntervalRanks(3, 0.05), [1, 1]);
    assert.deepEqual(percentileIntervalRanks(2500, 0.5), [1201, 1299]);
  });

  it("p is used by the interval and by the batches", () => {
    const samplesMs = Array.from({ length: 2000 }, (_, i) => ((i * 7) % 2000) + 1);
    const r = evaluateStage({ samplesMs, barMs: 1500, cpuShare: 0.5, p: 0.5 });
    assert.equal(r.pass, true);
    assert.deepEqual(r.interval, { low: 956, high: 1044, lowRank: 956, highRank: 1044 });
    assert.ok(r.batches.high < 1300, "the p95 of the batches is near 1,900");
    assert.deepEqual(batchMeansInterval(samplesMs), batchMeansInterval(samplesMs, 0.95));
  });

  it("reasons carry the numbers", () => {
    const slow = evaluateStage({ samplesMs: flat(1999, 900), barMs: 800, cpuShare: 0.7512 });
    assert.deepEqual(slow.reasons, [
      "only 1999 samples, at least 2000 are needed",
      "interval of p95: the upper end 900 ms is not below 800 ms",
      "batch means of p95: the upper end 900.0 ms is not below 800 ms",
      "a container used 75.1% of its CPU limit, at most 70% is allowed",
    ]);
    const unknown = evaluateStage({ samplesMs: flat(2000), barMs: 800, cpuShare: null });
    assert.deepEqual([unknown.pass, unknown.reasons], [false, ["the CPU share is unknown"]]);
  });

  it("missing or broken data never passes", () => {
    const failed = (change) => evaluateStage({ samplesMs: flat(2000), barMs: 800, cpuShare: 0.5, ...change }).reasons.length;
    assert.equal(failed({}), 0);
    assert.equal(failed({ samplesMs: [] }), 3);
    assert.equal(failed({ barMs: undefined }), 2);
    assert.equal(failed({ barMs: NaN }), 2);
    assert.equal(failed({ cpuShare: "0.5" }), 1);
    assert.equal(failed({ cpuShare: Infinity }), 1);
    assert.equal(failed({ samplesMs: flat(2000).map((ms, i) => (i < 200 ? undefined : ms)) }), 2, "10% without a value");
  });

  it("k6 output: other lines are skipped", () => {
    const point = (change, tags = { endpoint: "story" }) =>
      JSON.stringify({ type: "Point", metric: "http_req_duration", data: { time: "2027-01-05T03:00:00Z", value: 7, tags }, ...change });
    const text = ["not json", "null", "", point({}), point({ type: "Metric" }), point({ metric: "iterations" }), point({}, {}), "{"].join("\n");
    assert.deepEqual(samplesFromK6(text), { story: [7] });
    assert.deepEqual(samplesFromK6(""), {});
    assert.deepEqual(Object.keys(samplesFromK6(point({}, { endpoint: "__proto__" }))), ["__proto__"]);
  });

  it("API log: a broken value makes the verdict worse, not better", () => {
    const line = (latency_ms) => JSON.stringify({ route: "/r", latency_ms });
    const samplesMs = samplesFromApiLog([...flat(1800, 1), ...flat(200, "x")].map(line).join("\n"), "/r");
    assert.equal(samplesMs.length, 2000);
    assert.equal(evaluateStage({ samplesMs, barMs: 5, cpuShare: 0.1 }).pass, false);
  });

  it("only 5xx answers make a burst", () => {
    const at = (time, status) => ({ time, status });
    assert.equal(longest5xxBurst([at(0, 500), at(600, 599), at(1200, 600)]), 0.6);
    assert.equal(longest5xxBurst([at(0, 499), at(600, 500), at(1200, 503)]), 0.6);
    assert.equal(longest5xxBurst([at(700, "502"), at(0, "502")]), 0.7, "k6 writes the status as text");
    assert.equal(longest5xxBurst([at(0, 500), at(800, 500), at(5000, 500), at(5300, 500)]), 0.8, "the longest, not the last");
  });
});

describe("command", () => {
  const verdict = path.join(HERE, "../verdict.mjs");
  const run = (...args) => {
    const { status, stdout, stderr } = spawnSync(process.execPath, [verdict, ...args], { encoding: "utf8" });
    return { status, stdout, stderr };
  };
  const inFolder = (fn) => {
    const folder = fs.mkdtempSync(path.join(os.tmpdir(), "vocuc-verdict-"));
    try {
      const write = (name, lines) => {
        fs.writeFileSync(path.join(folder, name), lines.map((l) => JSON.stringify(l)).join("\n")); // no newline at the end
        return path.join(folder, name);
      };
      fn(write, folder);
    } finally {
      fs.rmSync(folder, { recursive: true, force: true });
    }
  };
  const k6 = (endpoint, value, n = 1000) =>
    Array.from({ length: n }, (_, i) => ({
      type: "Point",
      metric: "http_req_duration",
      data: { time: new Date(1_800_000_000_000 + i).toISOString(), value, tags: { endpoint } },
    }));

  it("--help explains the arguments", () => {
    const { status, stdout, stderr } = run("--help");
    assert.deepEqual([status, stderr], [0, ""]);
    assert.match(stdout, /^Usage: node load\/verdict\.mjs --bar <ms> --cpu <share>/);
    for (const word of ["--endpoint", "--route", "Exit code: 0"]) assert.ok(stdout.includes(word), word);
  });

  it("wrong arguments and unreadable files exit with 2", () => {
    inFolder((write, folder) => {
      const file = write("k6.jsonl", k6("story", 100));
      for (const args of [[], ["--bar", "800", file], ["--cpu", "0.4", file], ["--bar", "800", "--cpu", "0.4"], ["--no", file]]) {
        const { status, stdout, stderr } = run(...args);
        assert.deepEqual([status, stdout], [2, ""], args.join(" "));
        assert.match(stderr, /\n\nUsage: /);
        if (args[0] !== "--no") assert.match(stderr, /^--bar, --cpu and a file are needed\n/);
      }
      assert.match(run("--bar", "1", "--cpu", "0.4", path.join(folder, "none")).stderr, /^ENOENT/);
    });
  });

  it("judges several runs together, all endpoints or the named ones", () => {
    inFolder((write) => {
      const files = [write("1.jsonl", [...k6("story", 100), ...k6("setup", 900)]), write("2.jsonl", k6("story", 100))];
      const good = run("--bar", "800", "--cpu", "0.4", "--endpoint", "story", ...files);
      assert.deepEqual([good.status, good.stderr], [0, ""]);
      const { story, ...others } = JSON.parse(good.stdout);
      assert.deepEqual([story.n, story.p95, story.cpuShare, story.pass, others], [2000, 100, 0.4, true, {}]);
      const all = run("--bar", "800", "--cpu", "0.4", ...files);
      assert.equal(all.status, 1, "one endpoint fails");
      assert.deepEqual(Object.keys(JSON.parse(all.stdout)), ["story", "setup"]);
      const missing = run("--bar", "800", "--cpu", "0.4", "--endpoint", "story", "--endpoint", "chapter", ...files);
      assert.equal(missing.status, 1);
      assert.equal(JSON.parse(missing.stdout).chapter.n, 0);
      assert.equal(run("--bar", "800", "--cpu", "0.4", write("none.jsonl", [])).status, 1, "no samples at all");
      assert.equal(run("--bar", "800", "--cpu", "high", "--endpoint", "story", ...files).status, 1);
    });
  });

  it("judges a route of the API log", () => {
    inFolder((write) => {
      const file = write("api.log", Array.from({ length: 2000 }, () => ({ fields: { route: "/api/v1/reads", latency_ms: 4 } })));
      assert.equal(run("--bar", "5", "--cpu", "0.4", "--route", "/api/v1/reads", file).status, 0);
      const strict = run("--bar", "4", "--cpu", "0.4", "--route", "/api/v1/reads", file);
      assert.equal(strict.status, 1);
      assert.equal(JSON.parse(strict.stdout)["/api/v1/reads"].reasons.length, 2);
    });
  });

  it("importing the module runs nothing", () => {
    const code = `await import(${JSON.stringify(path.resolve(verdict))})`;
    const { status, stdout, stderr } = spawnSync(process.execPath, ["--input-type=module", "-e", code], { encoding: "utf8" });
    assert.deepEqual([status, stdout, stderr], [0, "", ""]);
  });
});
