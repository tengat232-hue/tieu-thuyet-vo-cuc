/**
 * Acceptance tests for FE-01: the fake API and the borders between features.
 * Written by the chief engineer (ADR-048). PROTECTED: a module branch must not change this file.
 */
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { ESLint } from "eslint";
import { afterEach, describe, expect, it } from "vitest";
import { browserApi } from "./lib/api/browser";
import { fakeApi, fakeError, type FakeApi } from "./test/api";

const ROOT = process.env.VOCUC_REPO_ROOT ? path.join(process.env.VOCUC_REPO_ROOT, "frontend") : process.cwd();

/** A whole answer: CT-01 makes every one of these fields required. */
const STORY = {
  id: "01940000-0000-7000-8000-000000000001",
  slug: "kiem-hiep",
  title: "Kiếm Hiệp Vô Song",
  synopsis: "Tóm tắt",
  author: { userId: "01940000-0000-7000-8000-000000000002", penName: "Tác giả", handle: null },
  cover: null,
  genres: [],
  tags: [],
  progress: "ongoing",
  publishedChapterCount: 0,
  wordCount: 0,
  firstPublishedAt: "2026-12-22T00:00:00Z",
  lastChapterAt: "2026-12-22T00:00:00Z",
  totalReads: 0,
  followerCount: 0,
  commentCount: 0,
  ratingAvg: null,
  ratingCount: 0,
  chapters: [],
};

/** Type errors of a file that gives `answer` for the story route. */
function typeErrors(dir: string, name: string, answers: string): string {
  const file = path.join(dir, `${name}.ts`);
  const config = path.join(dir, `${name}.json`);
  fs.writeFileSync(
    file,
    `import { fakeApi, fakeError } from ${JSON.stringify(path.join(ROOT, "src/test/api"))};\n` +
      `const story = ${JSON.stringify(STORY)};\n` +
      `export const api = fakeApi({ ${answers} });\nexport { fakeError, story };\n`,
  );
  const compilerOptions = {
    target: "ES2022",
    lib: ["dom", "dom.iterable", "esnext"],
    module: "esnext",
    moduleResolution: "bundler",
    strict: true,
    noEmit: true,
    allowImportingTsExtensions: true,
    skipLibCheck: true,
    typeRoots: [path.join(ROOT, "node_modules/@types")],
    types: ["node"],
  };
  fs.writeFileSync(config, JSON.stringify({ compilerOptions, files: [file] }));
  const run = spawnSync(path.join(ROOT, "node_modules/.bin/tsc"), ["-p", config], { encoding: "utf8" });
  return run.stdout + run.stderr;
}

describe("testapi", () => {
  let api: FakeApi | undefined;
  afterEach(() => {
    api?.stop();
    api = undefined;
  });

  it("typed_answers", async () => {
    const before = globalThis.fetch;
    api = fakeApi({
      "GET /api/v1/stories/{slug}": ({ slug }) =>
        slug === "kiếm hiệp" ? { ...STORY, title: slug } : fakeError(404, "catalog.story_not_found"),
    });
    const found = await browserApi.get("/api/v1/stories/{slug}", { slug: "kiếm hiệp" });
    expect(found.ok && found.data.title).toBe("kiếm hiệp");
    const missing = await browserApi.get("/api/v1/stories/{slug}", { slug: "khac" });
    expect(!missing.ok && missing.error).toMatchObject({ status: 404, code: "catalog.story_not_found" });
    expect(api.calls.map(({ route, params }) => [route, params])).toEqual([
      ["GET /api/v1/stories/{slug}", { slug: "kiếm hiệp" }],
      ["GET /api/v1/stories/{slug}", { slug: "khac" }],
    ]);
    api.stop();
    expect(globalThis.fetch).toBe(before);

    // A request nobody planned must not pass unnoticed: the client hides a failed fetch.
    const strict = fakeApi({});
    await browserApi.get("/api/v1/stories/{slug}", { slug: "demo" });
    expect(() => strict.stop()).toThrow("GET /api/v1/stories/demo");
    expect(globalThis.fetch).toBe(before);

    const dir = fs.mkdtempSync(path.join(os.tmpdir(), "vocuc-fe-01-"));
    try {
      const route = `"GET /api/v1/stories/{slug}"`;
      expect(typeErrors(dir, "plain", `${route}: story`)).toBe("");
      expect(typeErrors(dir, "call", `${route}: () => fakeError(404, "catalog.story_not_found")`)).toBe("");
      for (const [name, answers, code] of [
        ["missing", `${route}: { ...story, title: undefined }`, "TS2322"],
        ["wrong", `${route}: () => ({ ...story, wordCount: "12" })`, "TS2322"],
        ["route", `"GET /api/v1/story/{slug}": story`, "TS2353"],
        ["method", `"POST /api/v1/stories/{slug}": story`, "TS2353"],
      ]) {
        // 2322: the value does not fit. 2353: the key does not exist.
        expect(typeErrors(dir, name, answers), name).toContain(`error ${code}`);
      }
    } finally {
      fs.rmSync(dir, { recursive: true, force: true });
    }
  }, 120_000);
});

describe("features", () => {
  it("no_import_from_another_feature", async () => {
    const eslint = new ESLint({ cwd: ROOT });
    const complaints = async (file: string, from: string) => {
      const [result] = await eslint.lintText(`import { x } from "${from}";\nexport const y = x;\n`, {
        filePath: path.join(ROOT, "src", file),
      });
      return result.messages.filter((m) => m.ruleId === "vocuc/feature-borders").length;
    };
    for (const [file, from] of [
      ["features/search/Form.tsx", "../library/shelf"],
      ["features/search/hooks/useForm.ts", "../../library/shelf"],
      ["features/search/Form.tsx", "@/features/library/shelf"],
      ["components/ui/Button.tsx", "../../features/search/Form"],
      ["lib/api/browser.ts", "@/features/search/Form"],
    ]) {
      expect(await complaints(file, from), `${file} <- ${from}`).toBe(1);
    }
    for (const [file, from] of [
      ["features/search/hooks/useForm.ts", "../texts"],
      ["features/search/Form.tsx", "./texts"],
      ["features/search/Form.tsx", "@/features/search/texts"],
      ["features/search/Form.tsx", "../../components/ui/Button"],
      ["features/search/Form.tsx", "react"],
      ["app/(public)/tim-kiem/page.tsx", "../../../features/search/Form"],
    ]) {
      expect(await complaints(file, from), `${file} <- ${from}`).toBe(0);
    }
  }, 60_000);
});
