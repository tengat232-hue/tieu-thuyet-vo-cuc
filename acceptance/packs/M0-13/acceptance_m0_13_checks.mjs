/**
 * Post-build config, ESLint, budget, and real standalone-server checks for M0-13.
 * Protected file owned by the M0-13 acceptance pack (ADR-048). Do not edit.
 */
import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync, statSync } from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { pathToFileURL } from "node:url";

const repoRoot = process.env.VOCUC_REPO_ROOT ?? path.resolve(import.meta.dirname, "..", "..");
const frontendDir = path.join(repoRoot, "frontend");
const EXACT_SEMVER = /^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$/;
const EXACT_PNPM = /^pnpm@\d+\.\d+\.\d+$/;
const EXACT_NODE = /^\d+\.\d+\.\d+$/;
const ALLOWED_LTS_MAJORS = new Set([22, 24, 26]);
const HOME_ROUTE_KEYS = ["/", "/page", "/(public)/page"];
const VIETNAMESE_DIACRITIC =
  /[àáạảãâầấậẩẫăằắặẳẵèéẹẻẽêềếệểễìíịỉĩòóọỏõôồốộổỗơờớợởỡùúụủũưừứựửữỳýỵỷỹđ]/i;

function run(cmd, args, options = {}) {
  return spawnSync(cmd, args, {
    cwd: frontendDir,
    encoding: "utf8",
    timeout: 60_000,
    ...options,
  });
}

function fail(label, detail) {
  throw new Error(`${label}: ${detail}`);
}

function checkLockfileAndPackageJson() {
  const lockPath = path.join(frontendDir, "pnpm-lock.yaml");
  assert.ok(existsSync(lockPath), "frontend/pnpm-lock.yaml must be committed");
  assert.ok(statSync(lockPath).size > 0, "frontend/pnpm-lock.yaml must be non-empty");

  const pkgPath = path.join(frontendDir, "package.json");
  assert.ok(existsSync(pkgPath), "frontend/package.json must exist");
  const pkg = JSON.parse(readFileSync(pkgPath, "utf8"));

  assert.equal(typeof pkg.packageManager, "string", "packageManager must be a string");
  assert.match(
    pkg.packageManager,
    EXACT_PNPM,
    `packageManager must be exact pnpm@x.y.z, got ${pkg.packageManager}`,
  );

  for (const field of ["dependencies", "devDependencies"]) {
    const deps = pkg[field] ?? {};
    for (const [name, version] of Object.entries(deps)) {
      assert.equal(
        typeof version,
        "string",
        `${field}.${name} must be a version string`,
      );
      assert.match(
        version,
        EXACT_SEMVER,
        `${field}.${name} must be pinned to an exact version (no ^ or ~), got ${version}`,
      );
    }
  }

  const allDeps = { ...(pkg.dependencies ?? {}), ...(pkg.devDependencies ?? {}) };
  const required = [
    "next",
    "react",
    "react-dom",
    "tailwindcss",
    "typescript",
    "vitest",
    "@testing-library/react",
    "@playwright/test",
    "@stryker-mutator/core",
    "@stryker-mutator/vitest-runner",
    "eslint",
  ];
  for (const name of required) {
    assert.ok(name in allDeps, `frontend/package.json must declare ${name}`);
  }
  assert.match(allDeps.react, /^19\./, `react must be 19.x, got ${allDeps.react}`);
  assert.match(allDeps["react-dom"], /^19\./, `react-dom must be 19.x, got ${allDeps["react-dom"]}`);
  assert.match(allDeps.tailwindcss, /^4\./, `tailwindcss must be 4.x, got ${allDeps.tailwindcss}`);
  console.log("ok: package.json exact versions, packageManager, pnpm-lock.yaml");
}

function checkNodeVersion() {
  const nodeVersionPath = path.join(frontendDir, ".node-version");
  assert.ok(existsSync(nodeVersionPath), "frontend/.node-version must exist");
  const raw = readFileSync(nodeVersionPath, "utf8").trim();
  assert.match(raw, EXACT_NODE, `.node-version must be exact x.y.z, got ${JSON.stringify(raw)}`);
  const major = Number.parseInt(raw.split(".")[0], 10);
  assert.ok(
    ALLOWED_LTS_MAJORS.has(major),
    `.node-version must pin a supported LTS major (${[...ALLOWED_LTS_MAJORS].join(", ")}), got ${raw}`,
  );
  console.log(`ok: .node-version (${raw})`);
}

function checkTscStrict() {
  const res = run("pnpm", ["exec", "tsc", "--showConfig"]);
  if (res.status !== 0) {
    fail("tsc --showConfig failed", `${res.stdout}\n${res.stderr}`);
  }
  const cfg = JSON.parse(res.stdout);
  assert.equal(cfg.compilerOptions?.strict, true, "TypeScript compilerOptions.strict must be true");
  console.log("ok: tsc --showConfig has strict: true");
}

function checkEslintRules() {
  const lintRes = run("pnpm", ["lint"]);
  if (lintRes.status !== 0) {
    fail("pnpm lint failed (scripts/fixtures must be ignored)", `${lintRes.stdout}\n${lintRes.stderr}`);
  }

  const dangerRes = run("pnpm", [
    "exec",
    "eslint",
    "--no-ignore",
    "--format",
    "json",
    "scripts/fixtures/danger.tsx",
  ]);
  assert.notEqual(dangerRes.status, 0, "eslint must fail on scripts/fixtures/danger.tsx");
  const dangerReport = JSON.parse(dangerRes.stdout);
  assert.ok(
    Array.isArray(dangerReport) && dangerReport.length > 0,
    "eslint JSON output for danger.tsx must contain a file report",
  );
  const dangerErrors = dangerReport[0].errorCount ?? 0;
  assert.ok(dangerErrors >= 1, `expected >= 1 ESLint error on danger.tsx, got ${dangerErrors}`);
  const hasDangerRule = (dangerReport[0].messages ?? []).some(
    (m) =>
      m.ruleId === "react/no-danger" ||
      /dangerouslySetInnerHTML/i.test(String(m.message ?? "")),
  );
  assert.ok(
    hasDangerRule,
    `danger.tsx failure must be due to dangerouslySetInnerHTML / react/no-danger, got: ${JSON.stringify(dangerReport[0].messages)}`,
  );

  const cleanRes = run("pnpm", [
    "exec",
    "eslint",
    "--no-ignore",
    "--format",
    "json",
    "scripts/fixtures/clean.tsx",
  ]);
  if (cleanRes.status !== 0) {
    fail("eslint must pass on clean.tsx control fixture", `${cleanRes.stdout}\n${cleanRes.stderr}`);
  }
  const cleanReport = JSON.parse(cleanRes.stdout);
  assert.equal(cleanReport[0]?.errorCount, 0, "clean.tsx control fixture must have 0 ESLint errors");
  console.log("ok: eslint ignores scripts/fixtures, blocks dangerouslySetInnerHTML, passes clean.tsx");
}

async function checkStrykerConfig() {
  const strykerPath = path.join(frontendDir, "stryker.config.mjs");
  assert.ok(existsSync(strykerPath), "frontend/stryker.config.mjs must exist");
  const mod = await import(pathToFileURL(strykerPath).href);
  const cfg = mod.default ?? mod;
  assert.equal(cfg.testRunner, "vitest", "stryker testRunner must be 'vitest'");
  assert.ok(
    Array.isArray(cfg.plugins) && cfg.plugins.includes("@stryker-mutator/vitest-runner"),
    "stryker plugins must include '@stryker-mutator/vitest-runner'",
  );
  assert.equal(typeof cfg.thresholds?.break, "number", "stryker thresholds.break must be a number");
  assert.ok(
    cfg.thresholds.break >= 85,
    `stryker thresholds.break must be >= 85, got ${cfg.thresholds.break}`,
  );
  assert.ok(
    Array.isArray(cfg.reporters) && cfg.reporters.includes("html"),
    "stryker reporters must include 'html'",
  );
  console.log(`ok: stryker.config.mjs (vitest runner, break=${cfg.thresholds.break})`);
}

function checkBuildConfig() {
  const serverJs = path.join(frontendDir, ".next", "standalone", "server.js");
  assert.ok(existsSync(serverJs), ".next/standalone/server.js must exist after pnpm build");

  const reqFilesPath = path.join(frontendDir, ".next", "required-server-files.json");
  assert.ok(existsSync(reqFilesPath), ".next/required-server-files.json must exist after pnpm build");
  const reqFiles = JSON.parse(readFileSync(reqFilesPath, "utf8"));
  assert.equal(
    reqFiles.config?.output,
    "standalone",
    `next.config output must be 'standalone', got ${JSON.stringify(reqFiles.config?.output)}`,
  );
  assert.equal(
    reqFiles.config?.images?.unoptimized,
    true,
    `next.config images.unoptimized must be true, got ${JSON.stringify(reqFiles.config?.images?.unoptimized)}`,
  );
  console.log("ok: .next/standalone/server.js and required-server-files.json");
}

function checkRealBudget() {
  const budgetScript = path.join(frontendDir, "scripts", "check-budget.mjs");
  assert.ok(existsSync(budgetScript), "frontend/scripts/check-budget.mjs must exist");

  const realRes = run("node", [budgetScript, "--json"]);
  if (realRes.status !== 0) {
    fail("check-budget.mjs --json failed on real build", `${realRes.stdout}\n${realRes.stderr}`);
  }
  const report = JSON.parse(realRes.stdout);
  assert.equal(report.ok, true, "real build budget report ok must be true");
  assert.ok(Array.isArray(report.violations), "budget report violations must be an array");
  assert.equal(report.violations.length, 0, "real build must have no budget violations");
  assert.ok(
    report.routes !== null && typeof report.routes === "object" && !Array.isArray(report.routes),
    "budget report routes must be an object",
  );
  const entries = Object.entries(report.routes);
  assert.ok(entries.length >= 1, "real build budget report must measure at least one route");
  for (const [route, bytes] of entries) {
    assert.ok(
      Number.isInteger(bytes) && bytes >= 0,
      `measured bytes for route ${route} must be a non-negative integer, got ${String(bytes)}`,
    );
  }
  const homeEntry = HOME_ROUTE_KEYS.map((k) => [k, report.routes[k]]).find(
    ([, val]) => typeof val === "number",
  );
  assert.ok(
    homeEntry !== undefined,
    `real build budget report must include a home route (${HOME_ROUTE_KEYS.join(", ")}), got keys: ${Object.keys(report.routes).join(", ")}`,
  );
  assert.ok(
    homeEntry[1] > 0,
    `home route ${homeEntry[0]} must report bytes > 0, got ${homeEntry[1]}`,
  );

  const emptyDir = mkdtempSync(path.join(os.tmpdir(), "vocuc-empty-budget-"));
  try {
    const emptyRes = run("node", [budgetScript, "--json"], { cwd: emptyDir });
    assert.notEqual(
      emptyRes.status,
      0,
      "check-budget.mjs --json must fail (non-zero exit) when no routes are built",
    );
    const emptyReport = JSON.parse(emptyRes.stdout);
    assert.equal(emptyReport.ok, false, "empty build budget report ok must be false");
  } finally {
    rmSync(emptyDir, { recursive: true, force: true });
  }
  console.log(`ok: check-budget.mjs --json (${entries.length} route(s), home ${homeEntry[0]}=${homeEntry[1]} bytes; empty build fails)`);
}

function getFreePort() {
  return new Promise((resolve, reject) => {
    const server = net.createServer();
    server.once("error", reject);
    server.listen(0, "127.0.0.1", () => {
      const addr = server.address();
      if (!addr || typeof addr === "string") {
        server.close(() => reject(new Error("failed to allocate TCP port")));
        return;
      }
      const { port } = addr;
      server.close((err) => (err ? reject(err) : resolve(port)));
    });
  });
}

function stripNonVisible(html) {
  return html
    .replace(/<script[\s\S]*?<\/script>/gi, " ")
    .replace(/<style[\s\S]*?<\/style>/gi, " ")
    .replace(/<[^>]+>/g, " ")
    .replace(/\s+/g, " ")
    .trim();
}

async function waitForServer(url, proc, stderrBuf) {
  const deadline = Date.now() + 15_000;
  let lastErr = "";
  while (Date.now() < deadline) {
    if (proc.exitCode !== null) {
      throw new Error(`standalone server exited early (${proc.exitCode}): ${stderrBuf.text}`);
    }
    try {
      const res = await fetch(url, { signal: AbortSignal.timeout(2_000) });
      return res;
    } catch (err) {
      lastErr = err instanceof Error ? err.message : String(err);
      await new Promise((resolve) => setTimeout(resolve, 100));
    }
  }
  throw new Error(`standalone server did not respond within 15s: ${lastErr}\n${stderrBuf.text}`);
}

async function stopProcess(proc) {
  if (proc.exitCode !== null) return;
  proc.kill("SIGTERM");
  await new Promise((resolve) => {
    const timer = setTimeout(() => {
      if (proc.exitCode === null) proc.kill("SIGKILL");
      resolve();
    }, 3_000);
    proc.once("exit", () => {
      clearTimeout(timer);
      resolve();
    });
  });
}

async function checkStandaloneServer() {
  const port = await getFreePort();
  const baseUrl = `http://127.0.0.1:${port}`;
  const stderrBuf = { text: "" };
  const proc = spawn("node", [".next/standalone/server.js"], {
    cwd: frontendDir,
    env: {
      ...process.env,
      PORT: String(port),
      HOSTNAME: "127.0.0.1",
      NODE_ENV: "production",
    },
    stdio: ["ignore", "pipe", "pipe"],
  });
  proc.stderr.on("data", (chunk) => {
    stderrBuf.text += chunk.toString("utf8");
  });

  try {
    const homeRes = await waitForServer(`${baseUrl}/`, proc, stderrBuf);
    const homeHtml = await homeRes.text();
    assert.equal(homeRes.status, 200, `GET / must return 200, got ${homeRes.status}`);
    assert.match(homeHtml, /<html[^>]*\blang=["']vi["']/i, "GET / must render <html lang=\"vi\">");
    assert.ok(homeHtml.includes("Tiểu Thuyết Vô Cực"), "GET / must include 'Tiểu Thuyết Vô Cực'");

    const missingRes = await fetch(`${baseUrl}/khong-ton-tai-m0-13-acceptance-404`, {
      signal: AbortSignal.timeout(5_000),
    });
    const missingHtml = await missingRes.text();
    assert.equal(missingRes.status, 404, `GET unknown path must return 404, got ${missingRes.status}`);
    assert.match(missingHtml, /<html[^>]*\blang=["']vi["']/i, "404 page must render <html lang=\"vi\">");
    const visible404 = stripNonVisible(missingHtml);
    assert.match(visible404, VIETNAMESE_DIACRITIC, "404 page must contain Vietnamese text");
    assert.ok(
      !visible404.includes("This page could not be found"),
      "404 page must not use default English text",
    );
    console.log(`ok: standalone server (GET / -> ${homeRes.status}, GET unknown -> ${missingRes.status})`);
  } finally {
    await stopProcess(proc);
  }
}

async function main() {
  checkLockfileAndPackageJson();
  checkNodeVersion();
  checkTscStrict();
  checkEslintRules();
  await checkStrykerConfig();
  checkBuildConfig();
  checkRealBudget();
  await checkStandaloneServer();
  console.log("all M0-13 checks passed");
}

main().catch((err) => {
  console.error(err instanceof Error ? err.message : err);
  process.exit(1);
});
