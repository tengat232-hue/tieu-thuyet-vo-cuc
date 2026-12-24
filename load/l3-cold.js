// L3: chapters that were never requested, faster and faster: how many can Next.js render per second?
import { sleep } from "k6";
import exec from "k6/execution";
import { Counter } from "k6/metrics";
import { chapterCounts, page, stories, summary } from "./k6.js";
import { PLAN } from "./lib/plan.js";
import { chapterPath, coldChapter, settings } from "./lib/traffic.js";

export const options = PLAN.l3;
const site = settings(__ENV);
const cached = new Counter("answers_from_a_cache");

export const setup = () => chapterCounts(site);

export function cold(counts) {
  const chapter = coldChapter(stories, counts, exec.scenario.iterationInTest);
  if (!chapter) exec.test.abort("every chapter has been requested once: there is no cold one left");
  const { headers } = page(site, { path: chapterPath(chapter), endpoint: "chapter" });
  // X-Cache-Status is from nginx, X-Nextjs-Cache from the web server.
  const hit = [headers["X-Cache-Status"], headers["X-Nextjs-Cache"]].some((state) => /HIT|STALE|UPDATING/.test(state));
  cached.add(hit ? 1 : 0);
}

/** Only for `just load-smoke`, where --vus and --duration replace the plan. */
export default function (counts) {
  cold(counts);
  sleep(1);
}

export const handleSummary = (data) =>
  // Not 0 means that the pages were not cold: empty the caches and run again.
  summary("l3", site, data, { answersFromACache: data.metrics.answers_from_a_cache?.values.count ?? 0 });
