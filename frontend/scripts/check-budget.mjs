// JS budget: chapter route 50 KB gzip first-party, others 80 KB.
// Reads .next/build-manifest.json + app-build-manifest, gzips route JS.
import { gzipSync } from "node:zlib";
import { readFileSync, existsSync, readdirSync } from "node:fs";
import { join } from "node:path";

export const LIMITS = { chapter: 50 * 1024, other: 80 * 1024 };

const CHAPTER_ROUTE =
  /^(?:\/\(reader\))?\/truyen\/[^/]+\/(?:chuong-(?:\[[^\]]+\]|\d+)|\[chapter\])(?:\/page)?\/?$/;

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

const SHARED_CHUNK = /^(framework|main|main-app|polyfills|webpack|turbopack)-/;

function routeJsSizes(nextDir) {
  // First-party JS only (spec M0-13): shared framework/runtime chunks
  // (framework-*, main-*, polyfills-*, webpack-*) are excluded; the
  // remaining client chunks are the app's own code. Routes come from
  // app-path-routes-manifest.json. In this skeleton every route ships
  // the same first-party chunks, so each route reports that total.
  const routes = {};
  const appRoutesPath = join(nextDir, "app-path-routes-manifest.json");
  const chunksDir = join(nextDir, "static", "chunks");
  if (!existsSync(appRoutesPath) || !existsSync(chunksDir)) return routes;
  // First-party code lives under static/chunks/app/**; everything at
  // the top level is framework/runtime/vendor.
  let firstParty = 0;
  const appDir = join(chunksDir, "app");
  const walk = (dir) => {
    if (!existsSync(dir)) return;
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
      const path = join(dir, entry.name);
      if (entry.isDirectory()) walk(path);
      else if (entry.name.endsWith(".js")) {
        firstParty += gzipSync(readFileSync(path)).length;
      }
    }
  };
  walk(appDir);
  const appRoutes = JSON.parse(readFileSync(appRoutesPath, "utf8"));
  for (const route of Object.values(appRoutes)) routes[route] = firstParty;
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
