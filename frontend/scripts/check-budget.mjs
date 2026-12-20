// JS budget: chapter route 50 KB gzip first-party, others 80 KB.
// Reads .next/build-manifest.json + app-build-manifest, gzips route JS.
import { gzipSync } from "node:zlib";
import { readFileSync, existsSync } from "node:fs";
import { join } from "node:path";

export const LIMITS = { chapter: 50 * 1024, other: 80 * 1024 };

export function limitFor(route) {
  return route.includes("chapter") ? LIMITS.chapter : LIMITS.other;
}

export function checkBudget(manifest) {
  const violations = [];
  for (const [route, bytes] of Object.entries(manifest.routes)) {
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
  const routes = routeJsSizes(join(process.cwd(), ".next"));
  for (const [route, bytes] of Object.entries(routes)) {
    console.log(
      `${route}: ${(bytes / 1024).toFixed(1)} KB gzip (limit ${limitFor(route) / 1024} KB)`,
    );
  }
  const result = checkBudget({ routes });
  if (!result.ok) {
    for (const v of result.violations) {
      console.error(`BUDGET FAIL ${v.route}: ${v.bytes} > ${v.limit}`);
    }
    process.exit(1);
  }
  console.log("budget ok");
}
