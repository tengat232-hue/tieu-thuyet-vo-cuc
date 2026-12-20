// Minimal reference implementation for verify/m0-13-check (DO NOT MERGE).
// JS budget: chapter route 50 KiB gzip, others 80 KiB gzip (first-party on top
// of the Next.js/React framework runtime, FRONTEND-ARCHITECTURE §7 / ADR-004).
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import vm from "node:vm";
import { gzipSync } from "node:zlib";

export const LIMITS = { chapter: 50 * 1024, other: 80 * 1024 };

const CHAPTER_ROUTE_RE =
  /^(?:\/\(reader\))?\/truyen\/[^/]+\/chuong-(?:\[[^\]]+\]|\d+)(?:\/page)?\/?$/;

export function limitFor(route) {
  return CHAPTER_ROUTE_RE.test(route) ? LIMITS.chapter : LIMITS.other;
}

export function checkBudget(manifest) {
  const routes = manifest?.routes;
  if (!routes || typeof routes !== "object" || Array.isArray(routes)) {
    return { ok: false, violations: [], error: "manifest.routes must be an object" };
  }
  const entries = Object.entries(routes);
  if (entries.length === 0) {
    return { ok: false, violations: [], error: "no routes measured in build output" };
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
    if (bytes > limit) {
      violations.push({ route, bytes, limit });
    }
  }
  return { ok: violations.length === 0, violations };
}

function normalizeChunk(relPath) {
  return relPath.replace(/^\/_next\//, "").replace(/^\/+/, "");
}

function gzipFileSize(nextDir, relPath) {
  const full = join(nextDir, normalizeChunk(relPath));
  if (!existsSync(full)) return 0;
  return gzipSync(readFileSync(full)).length;
}

function readClientReferenceChunks(crmPath) {
  const chunks = new Set();
  const code = readFileSync(crmPath, "utf8");
  const rscManifest = {};
  const sandbox = { globalThis: { __RSC_MANIFEST: rscManifest }, __RSC_MANIFEST: rscManifest };
  vm.runInNewContext(code, sandbox, { filename: crmPath, timeout: 1_000 });
  for (const entry of Object.values(sandbox.globalThis.__RSC_MANIFEST ?? {})) {
    for (const files of Object.values(entry?.entryJSFiles ?? {})) {
      if (Array.isArray(files)) {
        for (const f of files) {
          if (typeof f === "string" && f.endsWith(".js") && !f.startsWith("server/")) {
            chunks.add(normalizeChunk(f));
          }
        }
      }
    }
    for (const mod of Object.values(entry?.clientModules ?? {})) {
      if (Array.isArray(mod?.chunks)) {
        for (const f of mod.chunks) {
          if (typeof f === "string" && f.endsWith(".js") && !f.startsWith("server/")) {
            chunks.add(normalizeChunk(f));
          }
        }
      }
    }
  }
  return chunks;
}

function routeJsSizes(nextDir) {
  const routes = {};
  const appManifestPath = join(nextDir, "app-build-manifest.json");
  if (existsSync(appManifestPath)) {
    const manifest = JSON.parse(readFileSync(appManifestPath, "utf8"));
    for (const [route, files] of Object.entries(manifest.pages ?? {})) {
      const seen = new Set();
      let total = 0;
      for (const file of files) {
        if (!file.endsWith(".js") || seen.has(file)) continue;
        seen.add(file);
        total += gzipFileSize(nextDir, file);
      }
      routes[route] = total;
    }
    if (Object.keys(routes).length > 0) return routes;
  }

  const appPathsFile = join(nextDir, "server", "app-paths-manifest.json");
  const appRoutesFile = join(nextDir, "app-path-routes-manifest.json");
  const buildManifestFile = join(nextDir, "build-manifest.json");
  if (!existsSync(appPathsFile) && !existsSync(appRoutesFile)) {
    return routes;
  }

  const appPaths = existsSync(appPathsFile)
    ? JSON.parse(readFileSync(appPathsFile, "utf8"))
    : {};
  const appRoutes = existsSync(appRoutesFile)
    ? JSON.parse(readFileSync(appRoutesFile, "utf8"))
    : {};
  const buildManifest = existsSync(buildManifestFile)
    ? JSON.parse(readFileSync(buildManifestFile, "utf8"))
    : {};

  const frameworkFiles = new Set();
  for (const key of ["rootMainFiles", "polyfillFiles"]) {
    const arr = buildManifest[key];
    if (Array.isArray(arr)) {
      for (const f of arr) {
        if (typeof f === "string" && f.endsWith(".js")) {
          frameworkFiles.add(normalizeChunk(f));
        }
      }
    }
  }

  const routeMap = new Map();
  for (const [key, val] of Object.entries(appPaths)) {
    if (typeof val === "string" && key.endsWith("/page")) {
      const publicRoute = appRoutes[key] ?? (key === "/page" ? "/" : key);
      routeMap.set(publicRoute, { key, serverFile: val });
    }
  }
  for (const [key, publicRoute] of Object.entries(appRoutes)) {
    if (key.endsWith("/page") && !routeMap.has(publicRoute)) {
      routeMap.set(publicRoute, { key, serverFile: appPaths[key] ?? "" });
    }
  }

  for (const [publicRoute, info] of routeMap.entries()) {
    const jsFiles = new Set();
    if (info.serverFile) {
      const crmPath = join(
        nextDir,
        "server",
        info.serverFile.replace(/\.js$/, "_client-reference-manifest.js"),
      );
      if (existsSync(crmPath)) {
        for (const f of readClientReferenceChunks(crmPath)) {
          jsFiles.add(f);
        }
      }
    }
    const bmPages = buildManifest.pages?.[publicRoute] ?? buildManifest.pages?.[info.key];
    if (Array.isArray(bmPages)) {
      for (const f of bmPages) {
        if (f.endsWith(".js")) jsFiles.add(normalizeChunk(f));
      }
    }
    let total = 0;
    for (const f of jsFiles) {
      if (!frameworkFiles.has(f)) {
        total += gzipFileSize(nextDir, f);
      }
    }
    routes[publicRoute] = total;
  }

  return routes;
}

const isMain =
  process.argv[1] !== undefined && import.meta.url === pathToFileURL(process.argv[1]).href;

if (isMain) {
  const jsonMode = process.argv.includes("--json");
  const routes = routeJsSizes(join(process.cwd(), ".next"));
  const result = checkBudget({ routes });
  if (jsonMode) {
    console.log(JSON.stringify({ ...result, routes }));
  } else {
    for (const [route, bytes] of Object.entries(routes)) {
      console.log(
        `${route}: ${(bytes / 1024).toFixed(1)} KB gzip (limit ${limitFor(route) / 1024} KB)`,
      );
    }
    if (!result.ok) {
      if (result.error) console.error(`BUDGET FAIL: ${result.error}`);
      for (const v of result.violations) {
        console.error(`BUDGET FAIL ${v.route}: ${v.bytes} > ${v.limit}`);
      }
    } else {
      console.log("budget ok");
    }
  }
  if (!result.ok) process.exit(1);
}
