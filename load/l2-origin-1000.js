// L2: origin-only reading with 1,000 readers, plus crawlers. It looks for the breaking point.
import { sleep } from "k6";
import { chapterCounts, page, stories, summary } from "./k6.js";
import { PLAN } from "./lib/plan.js";
import { crawlerPath, settings, visit } from "./lib/traffic.js";

export const options = PLAN.l2;
const site = settings(__ENV);

export const setup = () => chapterCounts(site);

export function reader(counts) {
  for (const { path, endpoint, think } of visit(stories, counts, Math.random)) {
    page(site, { path, endpoint });
    sleep(think);
  }
}

export function bot(counts) {
  page(site, { path: crawlerPath(stories, counts, Math.random), endpoint: "bot" });
}

/** Only for `just load-smoke`, where --vus and --duration replace the plan. */
export default function (counts) {
  bot(counts);
  reader(counts);
}

export const handleSummary = (data) => summary("l2", site, data);
