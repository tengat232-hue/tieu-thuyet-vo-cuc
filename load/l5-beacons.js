// L5: the read beacons of 3,000 readers for 10 min. Two of five repeat a read that must not be counted again.
import { sleep } from "k6";
import exec from "k6/execution";
import http from "k6/http";
import { api, stories, summary } from "./k6.js";
import { PLAN } from "./lib/plan.js";
import { beaconRead, deviceId, settings, uniqueReads } from "./lib/traffic.js";

export const options = PLAN.l5;
const site = settings(__ENV);

/** The first chapter of up to 20 stories, and a number that makes the devices of this run new ones. */
export function setup() {
  const chapters = api(site, stories.slice(0, 20).map(({ slug }) => `/stories/${slug}/chapters/1`));
  return { run: Date.now(), chapters: chapters.map(({ id }) => id) };
}

export function beacon({ run, chapters }) {
  const read = beaconRead(exec.scenario.iterationInTest);
  const body = { chapterId: chapters[read % chapters.length], ms: 60000, scrollPct: 90 };
  http.post(`${site.baseUrl}/api/v1/reads`, JSON.stringify(body), {
    headers: {
      ...site.headers,
      "Content-Type": "text/plain;charset=UTF-8",
      Cookie: `vc_dev=${deviceId(run, Math.floor(read / chapters.length))}`,
    },
    tags: { endpoint: "reads", name: "reads" },
    responseCallback: http.expectedStatuses(204),
  });
}

/** Only for `just load-smoke`, where --vus and --duration replace the plan. */
export default function (data) {
  beacon(data);
  sleep(1);
}

export function handleSummary(data) {
  const { passes: refused, fails: accepted } = data.metrics.http_req_failed?.values ?? { passes: 0, fails: 0 };
  // Exact only when every beacon was accepted: "failed" must be 0.
  return summary("l5", site, data, { expectedReads: uniqueReads(refused + accepted) });
}
