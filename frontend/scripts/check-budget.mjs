// JS budget: 50 KB gzip for a chapter page, 80 KB for any other page, on top of the framework.
// A page is charged for every chunk that its client reference manifest names (M0-13a).
import { gzipSync } from "node:zlib";
import { readdirSync, readFileSync, realpathSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

export const LIMITS = { chapter: 50 * 1024, other: 80 * 1024 };

const CHAPTER_ROUTE =
  /^(?:\/\(reader\))?\/truyen\/[^/]+\/(?:\[chapter\]|chuong-(?:\[[^\]]+\]|\d+))(?:\/page)?\/?$/;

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

const readJson = (file) => JSON.parse(readFileSync(file, "utf8"));

/** The chunk files that a page loads, from the script Next.js writes for it. The script is not run. */
function chunksOfPage(nextDir, entry) {
  const script = readFileSync(join(nextDir, `server/app${entry}_client-reference-manifest.js`), "utf8");
  const start = `__RSC_MANIFEST[${JSON.stringify(entry)}]=`;
  const at = script.indexOf(start);
  if (at < 0) throw new Error("the entry is missing");
  const { clientModules } = JSON.parse(script.slice(at + start.length).replace(/;\s*$/, ""));
  return Object.values(clientModules).flatMap(({ chunks }) => {
    if (chunks.length % 2 !== 0) throw new Error("chunks are not pairs of id and file");
    return chunks.filter((_, i) => i % 2 === 1).map(decodeURIComponent);
  });
}

/**
 * Size of the JavaScript of each page on top of the framework, and the code behind `import()`.
 * Throws when something cannot be measured; the message names the page or file.
 */
function measure(nextDir) {
  const { rootMainFiles, polyfillFiles } = readJson(join(nextDir, "build-manifest.json"));
  if (!rootMainFiles?.length || !Array.isArray(polyfillFiles)) {
    throw new Error("build-manifest.json does not list the framework files");
  }
  const framework = new Set([...rootMainFiles, ...polyfillFiles]);

  const pages = new Map(); // route -> its files; parallel routes share one route
  for (const [entry, route] of Object.entries(readJson(join(nextDir, "app-path-routes-manifest.json")))) {
    if (entry.endsWith("/route")) continue;
    const files = pages.get(route) ?? new Set();
    pages.set(route, files);
    try {
      for (const file of chunksOfPage(nextDir, entry)) if (!framework.has(file)) files.add(file);
    } catch (error) {
      throw new Error(`page ${route} has no readable manifest: ${error.message}`);
    }
  }

  const gzipSize = (file) => gzipSync(readFileSync(join(nextDir, file))).length;
  const routes = {};
  for (const [route, files] of pages) {
    routes[route] = [...files].reduce((sum, file) => sum + gzipSize(file), 0);
  }

  const named = new Set([...framework, ...[...pages.values()].flatMap((files) => [...files])]);
  const onDemand = readdirSync(join(nextDir, "static/chunks"))
    .filter((name) => name.endsWith(".js") && !/^(framework|main)-/.test(name))
    .map((name) => `static/chunks/${name}`)
    .filter((file) => !named.has(file))
    .sort()
    .map((file) => ({ file, bytes: gzipSize(file) }));
  return { routes, onDemand };
}

function report(nextDir) {
  try {
    const { routes, onDemand } = measure(nextDir);
    return { ...checkBudget({ routes }), routes, onDemand };
  } catch (error) {
    return { ok: false, violations: [], error: error.message, routes: {}, onDemand: [] };
  }
}

// Real paths: a link or a space in the path must not skip the check.
if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const json = process.argv.includes("--json");
  const result = report(join(process.cwd(), ".next"));
  if (json) {
    console.log(JSON.stringify(result));
  } else {
    for (const [route, bytes] of Object.entries(result.routes)) {
      console.log(
        `${route}: ${(bytes / 1024).toFixed(1)} KB gzip (limit ${limitFor(route) / 1024} KB)`,
      );
    }
    for (const { file, bytes } of result.onDemand) {
      console.log(`on demand, not counted: ${file}: ${(bytes / 1024).toFixed(1)} KB gzip`);
    }
    if (result.error) console.error(`BUDGET FAIL ${result.error}`);
    for (const v of result.violations) {
      console.error(`BUDGET FAIL ${v.route}: ${v.bytes} > ${v.limit}`);
    }
    if (result.ok) console.log("budget ok");
  }
  process.exit(result.ok ? 0 : 1);
}
