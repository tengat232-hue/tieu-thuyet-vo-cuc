// Cases of the budget check that the acceptance pack of M0-13a does not cover.
import { spawnSync } from "node:child_process";
import { copyFileSync, mkdirSync, mkdtempSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { gzipSync } from "node:zlib";
import { afterEach, beforeEach, expect, it } from "vitest";

const SCRIPT = path.resolve("scripts/check-budget.mjs");
const CHUNK = "static/chunks/app/page-1.js";
const size = (content) => gzipSync(content).length;

let dir;
beforeEach(() => {
  dir = mkdtempSync(path.join(tmpdir(), "check-budget-"));
  write("build-manifest.json", '{"rootMainFiles":["static/chunks/webpack-1.js"],"polyfillFiles":[]}');
  write("static/chunks/webpack-1.js", "webpack");
  write(CHUNK, "page");
  pages({ "/page": ["/", [["1", CHUNK]]] });
});
afterEach(() => rmSync(dir, { recursive: true, force: true }));

function write(file, content) {
  const target = path.join(dir, ".next", file);
  mkdirSync(path.dirname(target), { recursive: true });
  writeFileSync(target, content);
}

/** `entries`: entry -> [route, the `chunks` list of each client module]. */
function pages(entries) {
  const routes = Object.entries(entries).map(([entry, [route]]) => [entry, route]);
  write("app-path-routes-manifest.json", JSON.stringify(Object.fromEntries(routes)));
  for (const [entry, [, modules]] of Object.entries(entries)) {
    const clientModules = Object.fromEntries(modules.map((chunks, i) => [`module-${i}`, { chunks }]));
    manifest(entry, `globalThis.__RSC_MANIFEST["${entry}"]=${JSON.stringify({ clientModules })}`);
  }
}

const manifest = (entry, script) => write(`server/app${entry}_client-reference-manifest.js`, script);

const run = (args = ["--json"], script = SCRIPT) =>
  spawnSync(process.execPath, [script, ...args], { cwd: dir, encoding: "utf8" });

function check() {
  const { status, stdout } = run();
  const report = JSON.parse(stdout);
  expect(status).toBe(report.ok ? 0 : 1);
  return report;
}

it("charges a route for all pages that Next.js draws on it", () => {
  write("static/chunks/2-1.js", "the parallel page");
  pages({ "/page": ["/", [["1", CHUNK]]], "/@modal/page": ["/", [["2", "static/chunks/2-1.js"]]] });
  const { routes, onDemand } = check();
  expect(routes).toEqual({ "/": size("page") + size("the parallel page") });
  expect(onDemand).toEqual([]);
});

it("reads a manifest without running it", () => {
  const json = JSON.stringify({ clientModules: { "a;b": { chunks: ["1", CHUNK] } } });
  manifest("/page", `process.exit(0);globalThis.__RSC_MANIFEST["/page"]=${json};\n`);
  expect(check()).toEqual({ ok: true, violations: [], routes: { "/": size("page") }, onDemand: [] });
});

it("rejects a manifest that it does not understand", () => {
  pages({ "/page": ["/", [["1", CHUNK, "2"]]] });
  expect(check()).toEqual({
    ok: false,
    violations: [],
    error: "page / has no readable manifest: chunks are not pairs of id and file",
    routes: {},
    onDemand: [],
  });
  manifest("/page", 'globalThis.__RSC_MANIFEST["/other/page"]={"clientModules":{}}');
  expect(check().error).toBe("page / has no readable manifest: the entry is missing");
  for (const value of ["{}", '{"clientModules":{"a":{}}}', '{"clientModules":{}};more()']) {
    manifest("/page", `globalThis.__RSC_MANIFEST["/page"]=${value}`);
    expect(check().error, value).toContain("page / has no readable manifest");
  }
});

it("rejects a build whose framework files or pages are not listed", () => {
  for (const content of ['{"rootMainFiles":[],"polyfillFiles":[]}', '{"rootMainFiles":["a.js"]}']) {
    write("build-manifest.json", content);
    expect(check().error, content).toBe("build-manifest.json does not list the framework files");
  }
  write("build-manifest.json", '{"rootMainFiles":["a.js"],"polyfillFiles":[]}');
  rmSync(path.join(dir, ".next/app-path-routes-manifest.json"));
  expect(check().error).toContain("app-path-routes-manifest.json");
});

it("lists on-demand scripts by name, and only scripts", () => {
  for (const name of ["b.js", "a-main-1.js", "a.js.map", "framework-1.js", "main-1.js"]) {
    write(`static/chunks/${name}`, name);
  }
  expect(check().onDemand).toEqual([
    { file: "static/chunks/a-main-1.js", bytes: size("a-main-1.js") },
    { file: "static/chunks/b.js", bytes: size("b.js") },
  ]);
});

it("prints one line for each page, on-demand file and problem", () => {
  write("static/chunks/9-1.js", "lazy");
  const ok = run([]);
  expect(ok.status).toBe(0);
  expect(ok.stdout.split("\n")).toEqual([
    "/: 0.0 KB gzip (limit 80 KB)",
    "on demand, not counted: static/chunks/9-1.js: 0.0 KB gzip",
    "budget ok",
    "",
  ]);
  rmSync(path.join(dir, ".next", CHUNK));
  const failed = run([]);
  expect(failed.status).toBe(1);
  expect(failed.stdout).toBe("");
  expect(failed.stderr).toContain("BUDGET FAIL ");
  expect(failed.stderr).toContain(CHUNK);
});

it("also runs from a path with a space and through a link", () => {
  const copy = path.join(dir, "a b.mjs");
  const link = path.join(dir, "link.mjs");
  copyFileSync(SCRIPT, copy);
  symlinkSync(copy, link);
  rmSync(path.join(dir, ".next"), { recursive: true });
  for (const script of [copy, link]) expect(run([], script).status, script).toBe(1);
});
