// JS budget: chapter route 50 KB gzip first-party, others 80 KB.
// Reads .next/build-manifest.json + app-build-manifest, gzips route JS.
import { gzipSync } from "node:zlib";
import { readFileSync, existsSync } from "node:fs";
import { join } from "node:path";

export const LIMITS = { chapter: 50 * 1024, other: 80 * 1024 };

const CHAPTER_ROUTE =
  /^(?:\/\(reader\))?\/truyen\/[^/]+\/chuong-(?:\[[^\]]+\]|\d+)(?:\/page)?\/?$/;

export function limitFor(route) {
  return CHAPTER_ROUTE.test(route) ? LIMITS.chapter : LIMITS.other;
}

export function checkBudget(manifest) {
  const routes = manifest?.routes ?? {};
  const entries = Object.entries(routes);
  if (entries.length === 0) {
    return { ok: false, violations: [], error: "no routes measured" };
  }
  const violations = [];
  for (const [route, bytes] of entries) {
    if (typeof bytes !== "number" || !Number.isFinite(bytes) || bytes < 0) {
      return {
        ok: false,
        violations,
        error: `invalid byte count for route ${route}: ${String(bytes)}`,
      };
    }
    const limit = limitFor(route);
    if (bytes > limit) violations.push({ route, bytes, limit });
  }
  return { ok: violations.length === 0, violations };
}

function routeJsSizes(nextDir) {
  const appManifestPath = join(nextDir, "app-build-manifest.json");
  const routes = {};
  if (!existsSync(appManifestPath)) return routes;
  const manifest = JSON.parse(readFileSync(appManifestPath, "utf8"));
  for (const [route, files] of Object.entries(manifest.pages ?? {})) {
    let total = 0;
    for (const file of files) {
      if (!file.endsWith(".js")) continue;
      const path = join(nextDir, file);
      if (existsSync(path)) total += gzipSync(readFileSync(path)).length;
    }
    routes[route] = total;
  }
  return routes;
}

if (import.meta.url === `file://${process.argv[1]}`) {
  const json = process.argv.includes("--json");
  const routes = routeJsSizes(join(process.cwd(), ".next"));
  const result = checkBudget({ routes });
  if (json) {
    console.log(JSON.stringify({ ...result, routes }));
  } else {
    for (const [route, bytes] of Object.entries(routes)) {
      console.log(
        `${route}: ${(bytes / 1024).toFixed(1)} KB gzip (limit ${limitFor(route) / 1024} KB)`,
      );
    }
    if (result.error) console.error(`BUDGET FAIL ${result.error}`);
    for (const v of result.violations) {
      console.error(`BUDGET FAIL ${v.route}: ${v.bytes} > ${v.limit}`);
    }
    if (result.ok) console.log("budget ok");
  }
  process.exit(result.ok ? 0 : 1);
}
