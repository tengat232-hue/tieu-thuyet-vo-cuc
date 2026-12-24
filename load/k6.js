// What the six scenarios share. It imports k6, so Node cannot load it: whatever can be wrong is in lib/.
import http from "k6/http";
import { loadWeights } from "./lib/traffic.js";

// "./" is the folder of the scenario files.
export const stories = loadWeights(JSON.parse(open("./seed-manifest.json")));

/** A page, as a browser asks for it. Any answer but 200 counts as failed. */
export function page(site, { path, endpoint }) {
  return http.get(`${site.baseUrl}${path}`, {
    // Without this header nginx would have to unpack every page: work that no real reader causes.
    headers: { ...site.headers, "Accept-Encoding": "gzip" },
    tags: { endpoint, name: endpoint, type: "page" },
    responseCallback: http.expectedStatuses(200),
  });
}

/** Several questions to the API, for setup() only. They are not in http_req_failed; an answer but 200 stops the test. */
export function api(site, paths) {
  const params = {
    headers: site.headers,
    tags: { endpoint: "setup", name: "setup" },
    responseType: "text",
    responseCallback: null,
  };
  const answers = http.batch(paths.map((path) => ["GET", `${site.baseUrl}/api/v1${path}`, null, params]));
  return answers.map((answer, i) => {
    if (answer.status !== 200) throw new Error(`GET /api/v1${paths[i]}: status ${answer.status} ${answer.error}`);
    return answer.json();
  });
}

/** { slug: number of chapters } of every story. Stops the test when the manifest is not the one of this site. */
export function chapterCounts(site) {
  const found = api(site, stories.map(({ slug }) => `/stories/${slug}`));
  return Object.fromEntries(found.map((story) => [story.slug, story.publishedChapterCount]));
}

/** What k6 prints at the end: one JSON object, with the state of the caches. `more` adds to it. */
export function summary(scenario, site, { metrics }, more = {}) {
  const failed = metrics.http_req_failed?.values ?? { passes: 0, fails: 0 };
  const time = (metrics["http_req_duration{type:page}"] ?? metrics.http_req_duration)?.values ?? {};
  const report = {
    scenario,
    cache: site.cache,
    requests: failed.passes + failed.fails,
    failed: failed.passes,
    notSent: metrics.dropped_iterations?.values.count ?? 0,
    clientMs: { median: time.med, p95: time["p(95)"], max: time.max },
    ...more,
  };
  return { stdout: `${JSON.stringify(report, null, 2)}\n` };
}
