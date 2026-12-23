/**
 * Acceptance tests for M0-13a: every page is charged for the JavaScript it loads (#187).
 *
 * Written by the chief engineer (ADR-048). PROTECTED: do not edit.
 *
 * The tests write a small `.next` folder in the format of Next.js 16.5.3 (webpack) and run
 * `node scripts/check-budget.mjs --json` in it. File contents are random, so gzip cannot
 * shrink them and every size is known.
 */
import { spawnSync } from "node:child_process";
import { randomBytes } from "node:crypto";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { gzipSync } from "node:zlib";
import { afterEach, describe, expect, it } from "vitest";

type Report = {
  ok: boolean;
  routes: Record<string, number>;
  violations: { route: string; bytes: number; limit: number }[];
  onDemand: { file: string; bytes: number }[];
  error?: string;
};

const KB = 1024;
const SCRIPT = path.resolve(process.cwd(), "scripts/check-budget.mjs");
const folders: string[] = [];

afterEach(() => {
  for (const folder of folders.splice(0)) rmSync(folder, { recursive: true, force: true });
});

/** A `.next` folder with the four framework files that every page loads. */
class Build {
  readonly root = mkdtempSync(path.join(tmpdir(), "budget-"));
  private readonly entries: Record<string, string> = {};
  private readonly framework = ["webpack-1", "2586480f-1", "270-1", "main-app-1"].map(
    (name) => `static/chunks/${name}.js`,
  );

  constructor() {
    folders.push(this.root);
    for (const file of this.framework) this.file(file, 60 * KB);
    // Files of the old pages router: always built, never loaded by an app page.
    for (const name of ["framework-1", "main-1", "polyfills-1"]) this.file(`static/chunks/${name}.js`, 40 * KB);
    this.write(
      "build-manifest.json",
      JSON.stringify({ polyfillFiles: ["static/chunks/polyfills-1.js"], rootMainFiles: this.framework }),
    );
    this.write("app-path-routes-manifest.json", "{}");
  }

  write(file: string, content: string | Buffer) {
    const target = path.join(this.root, ".next", file);
    mkdirSync(path.dirname(target), { recursive: true });
    writeFileSync(target, content);
  }

  /** Writes a chunk of about `size` bytes; returns its exact gzip size. */
  file(file: string, size: number): number {
    const content = Buffer.from(`//${randomBytes(Math.ceil(size * 0.75)).toString("base64")}`);
    this.write(file, content);
    return gzipSync(content).length;
  }

  /** `modules`: the chunks of each client module, as paths below `.next`. */
  page(entry: string, route: string, modules: string[][], manifest = true) {
    this.route(entry, route);
    if (!manifest) return;
    const encoded = (file: string) => file.split("/").map(encodeURIComponent).join("/");
    const clientModules = Object.fromEntries(
      modules.map((files, i) => [
        `/app/src/module-${i}.tsx`,
        { id: i, name: "*", async: false, chunks: files.flatMap((file, n) => [String(100 * i + n), encoded(file)]) },
      ]),
    );
    this.write(
      `server/app${entry}_client-reference-manifest.js`,
      `globalThis.__RSC_MANIFEST=(globalThis.__RSC_MANIFEST||{});globalThis.__RSC_MANIFEST[${JSON.stringify(entry)}]=` +
        JSON.stringify({ moduleLoading: { prefix: "/_next/" }, clientModules, entryCSSFiles: {} }),
    );
  }

  route(entry: string, route: string) {
    this.entries[entry] = route;
    this.write("app-path-routes-manifest.json", JSON.stringify(this.entries));
  }

  check(): { status: number | null; report: Report } {
    const run = spawnSync(process.execPath, [SCRIPT, "--json"], { cwd: this.root, encoding: "utf8" });
    expect(run.stdout, `one JSON object on stdout; stderr: ${run.stderr}`).toMatch(/^\{/);
    const report = JSON.parse(run.stdout) as Report;
    expect(run.status === 0, "the exit code agrees with ok").toBe(report.ok);
    return { status: run.status, report };
  }
}

const LAYOUT = "static/chunks/app/layout-1.js";
const CHAPTER = "/(reader)/truyen/[story]/[chapter]";

describe("route-budget", () => {
  it("a_library_counts_for_its_page_only", () => {
    const build = new Build();
    const layout = build.file(LAYOUT, 2 * KB);
    const library = build.file("static/chunks/57433833-1.js", 300 * KB);
    const own = build.file("static/chunks/app/studio/page-1.js", 5 * KB);
    build.page("/page", "/", [[LAYOUT]]);
    build.page("/studio/page", "/studio", [
      [LAYOUT],
      ["static/chunks/57433833-1.js", "static/chunks/app/studio/page-1.js"],
    ]);
    const { report } = build.check();
    expect(report.routes).toEqual({ "/": layout, "/studio": layout + library + own });
    expect(report.violations.map((v) => v.route)).toEqual(["/studio"]);
    expect(report.ok).toBe(false);
  });

  it("shared_code_counts_once_for_each_page", () => {
    const build = new Build();
    const shared = build.file("static/chunks/352-1.js", 20 * KB);
    const first = build.file("static/chunks/app/truyen/[story]/page-1.js", 3 * KB);
    const second = build.file(`static/chunks/app${CHAPTER}/page-1.js`, 4 * KB);
    // Two modules of one page name the same file: it is downloaded once.
    build.page("/truyen/[story]/page", "/truyen/[story]", [
      ["static/chunks/352-1.js", "static/chunks/app/truyen/[story]/page-1.js"],
      ["static/chunks/352-1.js"],
    ]);
    build.page(`${CHAPTER}/page`, "/truyen/[story]/[chapter]", [
      ["static/chunks/352-1.js", `static/chunks/app${CHAPTER}/page-1.js`],
    ]);
    const { report } = build.check();
    expect(report.routes).toEqual({
      "/truyen/[story]": shared + first,
      "/truyen/[story]/[chapter]": shared + second,
    });
    expect(report.ok).toBe(true);
  });

  it("framework_files_do_not_count", () => {
    const build = new Build();
    const layout = build.file(LAYOUT, 2 * KB);
    build.page("/page", "/", [[LAYOUT], ["static/chunks/270-1.js", "static/chunks/2586480f-1.js"]]);
    build.page("/tinh/page", "/tinh", []);
    const { report } = build.check();
    expect(report.routes).toEqual({ "/": layout, "/tinh": 0 });
    expect(report.ok).toBe(true);
  });

  it("a_page_over_its_limit_fails", () => {
    const build = new Build();
    const big = build.file("static/chunks/900-1.js", 110 * KB);
    const small = build.file("static/chunks/901-1.js", 60 * KB);
    build.page("/tim-kiem/page", "/tim-kiem", [["static/chunks/900-1.js"]]);
    build.page("/page", "/", [["static/chunks/901-1.js"]]);
    const { status, report } = build.check();
    expect(status).toBe(1);
    expect(big).toBeGreaterThan(80 * KB);
    expect(small).toBeLessThan(80 * KB);
    expect(report.violations).toEqual([{ route: "/tim-kiem", bytes: big, limit: 80 * KB }]);
  });

  it("route_handlers_have_no_budget", () => {
    const build = new Build();
    const layout = build.file(LAYOUT, 2 * KB);
    build.page("/page", "/", [[LAYOUT]]);
    build.route("/api/revalidate/route", "/api/revalidate");
    const { report } = build.check();
    expect(report.routes).toEqual({ "/": layout });
    expect(report.ok).toBe(true);
  });

  it("on_demand_code_is_listed_not_counted", () => {
    const build = new Build();
    const layout = build.file(LAYOUT, 2 * KB);
    const lazy = build.file("static/chunks/928.1.js", 200 * KB);
    build.page("/page", "/", [[LAYOUT]]);
    const { report } = build.check();
    expect(report.routes).toEqual({ "/": layout });
    expect(report.ok).toBe(true);
    expect(report.onDemand, "neither framework nor page files").toEqual([
      { file: "static/chunks/928.1.js", bytes: lazy },
    ]);
  });

  it("unknown_sizes_fail", () => {
    const noManifest = new Build();
    noManifest.file(LAYOUT, 2 * KB);
    noManifest.page("/page", "/", [[LAYOUT]]);
    noManifest.page("/studio/page", "/studio", [], false);

    const noFile = new Build();
    noFile.page("/page", "/", [["static/chunks/da-mat-1.js"]]);

    const unreadable = new Build();
    unreadable.page("/page", "/", []);
    unreadable.write("server/app/page_client-reference-manifest.js", "globalThis.__RSC_MANIFEST={};");

    const noFrameworkList = new Build();
    noFrameworkList.file(LAYOUT, 2 * KB);
    noFrameworkList.page("/page", "/", [[LAYOUT]]);
    noFrameworkList.write("build-manifest.json", "{}");

    for (const [build, name] of [
      [noManifest, "/studio"],
      [noFile, "da-mat-1.js"],
      [unreadable, "/"],
      [noFrameworkList, "build-manifest.json"],
    ] as const) {
      const { report } = build.check();
      expect(report.ok, name).toBe(false);
      expect(report.error, "the error names the page or file").toContain(name);
    }
  });

  it("a_build_without_pages_fails", () => {
    const build = new Build();
    build.route("/api/revalidate/route", "/api/revalidate");
    expect(build.check().report.ok).toBe(false);

    const empty = mkdtempSync(path.join(tmpdir(), "budget-"));
    folders.push(empty);
    const run = spawnSync(process.execPath, [SCRIPT, "--json"], { cwd: empty, encoding: "utf8" });
    expect(run.status).toBe(1);
    expect((JSON.parse(run.stdout) as Report).ok).toBe(false);
  });
});
