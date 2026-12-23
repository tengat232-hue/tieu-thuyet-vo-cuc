// Load test of POST /api/v1/reads (M0-31): 1,000 beacons/s for 60 s, 40% of them repeats.
//
//   1. Start `vocuc serve` on a database with `vocuc seed --test-data`.
//   2. BASE_URL=http://127.0.0.1:8080 CHAPTERS=<20 published chapter ids, comma-separated> k6 run reads.js
//   3. Wait for one flush, then compare the sum of stats.chapter_stats_daily.reads over
//      these chapters with the number this script prints (on a database without other reads).
import encoding from "k6/encoding";
import exec from "k6/execution";
import http from "k6/http";
import { check } from "k6";

const CHAPTERS = __ENV.CHAPTERS.split(",");
const RATE = 1000;
const SECONDS = 60;
const BEACONS = RATE * SECONDS;
const UNIQUE = BEACONS * 0.6;

export const options = {
  discardResponseBodies: true,
  scenarios: {
    beacons: {
      executor: "constant-arrival-rate",
      rate: RATE,
      timeUnit: "1s",
      duration: `${SECONDS}s`,
      preAllocatedVUs: 50,
      maxVUs: 200,
    },
  },
  thresholds: {
    http_req_duration: ["p(95)<5"],
    checks: ["rate==1"],
    dropped_iterations: ["count==0"],
  },
};

function deviceCookie(number) {
  const bytes = new Uint8Array(16);
  new DataView(bytes.buffer).setUint32(0, number);
  return `vc_dev=${encoding.b64encode(bytes.buffer, "rawurl")}`;
}

export default function () {
  const read = exec.scenario.iterationInTest % UNIQUE;
  const body = JSON.stringify({ chapterId: CHAPTERS[read % CHAPTERS.length], ms: 45000, scrollPct: 85 });
  const headers = {
    "Content-Type": "text/plain;charset=UTF-8",
    Cookie: deviceCookie(Math.floor(read / CHAPTERS.length)),
  };
  const response = http.post(`${__ENV.BASE_URL}/api/v1/reads`, body, { headers });
  check(response, { "is 204": (r) => r.status === 204 });
}

export function handleSummary({ metrics }) {
  const time = metrics.http_req_duration.values;
  const sent = metrics.iterations.values.count;
  return {
    stdout: `beacons ${sent}, not 204: ${metrics.checks.values.fails}, avg ${time.avg.toFixed(2)} ms, p95 ${time["p(95)"].toFixed(2)} ms, max ${time.max.toFixed(2)} ms
expected reads in the database: ${Math.min(sent, UNIQUE)}
`,
  };
}
