// Minimal reference implementation for verify/m0-13-check (DO NOT MERGE).
// JS budget: chapter route 50 KiB gzip, others 80 KiB gzip.
import { existsSync, readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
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

function gzipFileSize(nextDir, relPath) {
  const cleaned = relPath.replace(/^\/_next\//, "").replace(/^\/+/, "");
  const candidates = [join(nextDir, cleaned), join(nextDir, relPath)];
  for (const full of candidates) {
    if (existsSync(full)) {
      return gzipSync(readFileSync(full)).length;
    }
  }
  return 0;
}

function listTree(dir, prefix = "", depth = 0, out = []) {
  if (!existsSync(dir) || depth > 3) return out;
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    if (entry.name === "cache" || entry.name === "standalone" || entry.name === "node_modules") {
      continue;
    }
    const rel = prefix ? `${prefix}/${entry.name}` : entry.name;
    out.push(rel);
    if (entry.isDirectory()) listTree(join(dir, entry.name), rel, depth + 1, out);
  }
  return out;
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

  // Next.js 16 (Turbopack) fallback: inspect app-path-routes-manifest +
  // per-page client-reference-manifest or build-manifest rootMainFiles.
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

  const frameworkFiles = new Set();
  for (const key of ["rootMainFiles", "polyfillFiles"]) {
    const arr = buildManifest[key];
    if (Array.isArray(arr)) {
      for (const f of arr) {
        if (typeof f === "string" && f.endsWith(".js")) {
          frameworkFiles.add(f.replace(/^\/_next\//, "").replace(/^\/+/, ""));
        }
      }
    }
  }
  console.error("DIAG: buildManifest:", JSON.stringify(buildManifest, null, 2));
  console.error("DIAG: appPaths:", JSON.stringify(appPaths));
  console.error("DIAG: appRoutes:", JSON.stringify(appRoutes));
  const indexHtmlPath = join(nextDir, "server", "app", "index.html");
  if (existsSync(indexHtmlPath)) {
    const html = readFileSync(indexHtmlPath, "utf8");
    const scripts = html.match(/\/_next\/static\/[^"'\s]+\.js/g) ?? [];
    console.error("DIAG: index.html scripts:", JSON.stringify([...new Set(scripts)]));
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
        const text = readFileSync(crmPath, "utf8");
        console.error(`DIAG: crm(${publicRoute}) len=${text.length} sample=${text.slice(0, 400)}`);
        const matches = text.match(/\/_next\/static\/[^"'\s]+\.js|static\/chunks\/[^"'\s]+\.js/g);
        if (matches) {
          for (const m of matches) {
            jsFiles.add(m.replace(/^\/_next\//, "").replace(/^\/+/, ""));
          }
        }
      }
    }
    const bmPages = buildManifest.pages?.[publicRoute] ?? buildManifest.pages?.[info.key];
    if (Array.isArray(bmPages)) {
      for (const f of bmPages) {
        if (f.endsWith(".js")) {
          jsFiles.add(f.replace(/^\/_next\//, "").replace(/^\/+/, ""));
        }
      }
    }
    const firstParty = [...jsFiles].filter((f) => !frameworkFiles.has(f));
    let totalAll = 0;
    for (const f of jsFiles) totalAll += gzipFileSize(nextDir, f);
    let totalFirstParty = 0;
    for (const f of firstParty) totalFirstParty += gzipFileSize(nextDir, f);
    console.error(
      `DIAG: route=${publicRoute} allFiles=${jsFiles.size} (${totalAll} B) firstParty=${firstParty.length} (${totalFirstParty} B) files=${JSON.stringify([...jsFiles])}`,
    );
    routes[publicRoute] = totalFirstParty;
  }

  if (Object.keys(routes).length === 0) {
    console.error("DIAG: .next tree:", listTree(nextDir));
  }
  return routes;
}

const isMain =
  process.argv[1] !== undefined && import.meta.url === pathToFileURL(process.argv[1]).href;

if (isMain) {
  const jsonMode = process.argv.includes("--json");
  const nextDir = join(process.cwd(), ".next");
  const routes = routeJsSizes(nextDir);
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
