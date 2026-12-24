// L4: a new chapter of the most popular story, and 2,700 readers within 60 s.
// Start it before PUBLISH_AT; at that time publish one chapter of the first story of the manifest (vocuc publish).
import { sleep } from "k6";
import { api, page, stories, summary } from "./k6.js";
import { PLAN } from "./lib/plan.js";
import { chapterPath, secondsUntilPublish, settings } from "./lib/traffic.js";

export const options = PLAN.l4;
const site = settings(__ENV);
const { slug } = stories[0];

/** Waits until the API knows the new chapter. The page is not asked: nginx would keep its 404 for 10 s. */
export function setup() {
  const wait = secondsUntilPublish(__ENV, Date.now());
  const newest = () => api(site, [`/stories/${slug}`])[0].publishedChapterCount;
  const number = newest() + 1;
  sleep(wait);
  for (let i = 0; i < 120; i++) {
    if (newest() >= number) return chapterPath({ slug, number });
    sleep(0.5);
  }
  throw new Error(`chapter ${number} of ${slug} did not appear within 60 s after PUBLISH_AT`);
}

export function spike(path) {
  page(site, { path, endpoint: "chapter" });
}

/** Only for `just load-smoke`, where --vus and --duration replace the plan. */
export default function (path) {
  spike(path);
  sleep(1);
}

export const handleSummary = (data) => summary("l4", site, data);
