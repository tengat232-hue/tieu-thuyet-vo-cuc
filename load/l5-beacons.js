// Outline only: enough for the pack; the module writes the real k6 script.
import { PLAN } from "./lib/plan.js";
import { settings } from "./lib/traffic.js";
export const options = PLAN.l5;
const site = settings(__ENV);
export const tags = { endpoint: "chapter", type: "page", cache: site.cache };
// POST /api/v1/reads
