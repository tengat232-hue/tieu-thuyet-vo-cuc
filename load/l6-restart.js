// L6: 300 readers for 10 min, while the operator restarts `web` at minute 3 and `api` at minute 6.
import { sleep } from "k6";
import { chapterCounts, page, stories, summary } from "./k6.js";
import { PLAN } from "./lib/plan.js";
import { settings, visit } from "./lib/traffic.js";

export const options = PLAN.l6;
const site = settings(__ENV);

export const setup = () => chapterCounts(site);

export function reader(counts) {
  for (const { path, endpoint, think } of visit(stories, counts, Math.random)) {
    page(site, { path, endpoint });
    sleep(think);
  }
}

/** Only for `just load-smoke`, where --vus and --duration replace the plan. */
export default reader;

export const handleSummary = (data) => summary("l6", site, data);
