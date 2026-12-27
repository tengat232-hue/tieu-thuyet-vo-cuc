import { execFileSync, spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { errorMessages } from "../../i18n/vi";
import { TAG_PATTERNS, tags } from "../cache-tags";
import { browserApi } from "./browser";
import { errorText } from "./errors";
import { serverApi } from "./server";

const STORY_SLUG = "truyen-kiem-hiep";
const SAMPLE_STORY = {
  id: "01940000-0000-7000-8000-000000000001",
  slug: STORY_SLUG,
  title: "Kiếm Hiệp Vô Song",
  synopsis: "Tóm tắt",
  author: {
    userId: "01940000-0000-7000-8000-000000000002",
    penName: "Tác giả",
  },
  progress: "ongoing",
  publishedChapterCount: 1, reads: 0, ratingAverage: null, ratingCount: 0,
  wordCount: 1200,
  lastChapterAt: "2026-12-22T00:00:00Z",
  chapters: [
    {
      number: 1,
      title: "Chương 1",
      publishedAt: "2026-12-22T00:00:00Z",
    },
  ],
};

function jsonResponse(body: unknown, status = 200, headers?: Record<string, string>): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: {
      "content-type": "application/json",
      ...headers,
    },
  });
}

function repoRoot(): string {
  return process.env.VOCUC_REPO_ROOT ?? path.resolve(process.cwd(), "..");
}

function runVocucJson(subcmd: "cache-tags" | "error-codes"): string[] {
  const root = repoRoot();
  const vocucBin = process.env.VOCUC_BIN;
  const res = vocucBin
    ? spawnSync(vocucBin, [subcmd, "--json"], {
        cwd: root,
        encoding: "utf8",
        timeout: 60_000,
      })
    : spawnSync(
        "cargo",
        ["run", "-q", "--manifest-path", path.join(root, "backend/Cargo.toml"), "-p", "server", "--", subcmd, "--json"],
        {
          cwd: root,
          encoding: "utf8",
          timeout: 60_000,
        },
      );
  expect(res.status, `${subcmd} --json failed: ${res.stderr}`).toBe(0);
  const parsed: unknown = JSON.parse(res.stdout);
  expect(Array.isArray(parsed)).toBe(true);
  return parsed as string[];
}

function headerValue(headers: HeadersInit | undefined, name: string): string | undefined {
  if (!headers) return undefined;
  const target = name.toLowerCase();
  if (headers instanceof Headers) {
    return headers.get(target) ?? undefined;
  }
  if (Array.isArray(headers)) {
    for (const [k, v] of headers) {
      if (k.toLowerCase() === target) return v;
    }
    return undefined;
  }
  for (const [k, v] of Object.entries(headers)) {
    if (k.toLowerCase() === target) return v;
  }
  return undefined;
}

describe("server", () => {
  const origBase = process.env.VOCUC_INTERNAL_API_URL;
  const origFetch = globalThis.fetch;

  beforeEach(() => {
    process.env.VOCUC_INTERNAL_API_URL = "http://api:8080/api/v1";
  });

  afterEach(() => {
    vi.useRealTimers();
    if (origBase === undefined) {
      delete process.env.VOCUC_INTERNAL_API_URL;
    } else {
      process.env.VOCUC_INTERNAL_API_URL = origBase;
    }
    globalThis.fetch = origFetch;
  });

  it("no_cookie_header", async () => {
    const fetchMock = vi.fn<typeof fetch>().mockResolvedValueOnce(jsonResponse(SAMPLE_STORY));
    globalThis.fetch = fetchMock;

    const res = await serverApi.get(
      "/api/v1/stories/{slug}",
      { slug: STORY_SLUG },
      { tags: [tags.story(SAMPLE_STORY.id)] },
    );

    expect(res.ok).toBe(true);
    if (res.ok) {
      expect(res.data.slug).toBe(STORY_SLUG);
    }
    expect(fetchMock).toHaveBeenCalledTimes(1);
    const [url, init] = fetchMock.mock.calls[0] as [string, RequestInit & { next?: { tags?: string[]; revalidate?: number | false } }];
    expect(String(url)).toBe(`http://api:8080/api/v1/stories/${STORY_SLUG}`);
    expect(init.method).toBe("GET");
    expect(init.credentials).toBe("omit");
    expect(headerValue(init.headers, "cookie")).toBeUndefined();
    expect("revalidate" in (init.next ?? {})).toBe(false);
  });

  it("passes_tags_and_revalidate", async () => {
    const fetchMock = vi
      .fn<typeof fetch>()
      .mockResolvedValueOnce(jsonResponse(SAMPLE_STORY))
      .mockResolvedValueOnce(jsonResponse(SAMPLE_STORY));
    globalThis.fetch = fetchMock;

    const storyTags = [tags.story(SAMPLE_STORY.id), tags.storyChapters(SAMPLE_STORY.id)];
    await serverApi.get(
      "/api/v1/stories/{slug}",
      { slug: "a/b c" },
      { tags: storyTags, revalidate: 300 },
    );
    await serverApi.get(
      "/api/v1/stories/{slug}",
      { slug: STORY_SLUG },
      { tags: storyTags, revalidate: false },
    );

    const [url1, init1] = fetchMock.mock.calls[0] as [string, RequestInit & { next?: { tags?: string[]; revalidate?: number | false } }];
    expect(url1).toBe("http://api:8080/api/v1/stories/a%2Fb%20c");
    expect(init1.next?.tags).toEqual(storyTags);
    expect(init1.next?.revalidate).toBe(300);

    const [, init2] = fetchMock.mock.calls[1] as [string, RequestInit & { next?: { tags?: string[]; revalidate?: number | false } }];
    expect(init2.next?.tags).toEqual(storyTags);
    expect(init2.next?.revalidate).toBe(false);

    // Base URL without trailing /api/v1 also resolves cleanly without duplicating the prefix.
    process.env.VOCUC_INTERNAL_API_URL = "http://api:8080///";
    fetchMock.mockResolvedValueOnce(jsonResponse(SAMPLE_STORY));
    await serverApi.get("/api/v1/stories/{slug}", { slug: STORY_SLUG }, { tags: ["home"] });
    expect(String(fetchMock.mock.calls[2][0])).toBe(`http://api:8080/api/v1/stories/${STORY_SLUG}`);
  });

  it("maps_error_envelope", async () => {
    const fetchMock = vi
      .fn<typeof fetch>()
      .mockResolvedValueOnce(
        jsonResponse(
          {
            error: {
              code: "catalog.story_not_found",
              message: "catalog.story_not_found",
              requestId: "req-404",
            },
          },
          404,
          { "x-request-id": "hdr-404" },
        ),
      )
      .mockResolvedValueOnce(
        jsonResponse(
          {
            error: {
              code: "catalog.bad_slug",
              message: "invalid",
            },
          },
          422,
          { "x-request-id": "hdr-422" },
        ),
      )
      .mockResolvedValueOnce(new Response("<html>502</html>", { status: 502, headers: { "x-request-id": "hdr-502" } }))
      .mockResolvedValueOnce(jsonResponse({}, 500, { "x-request-id": "hdr-500" }));
    globalThis.fetch = fetchMock;

    const r1 = await serverApi.get("/api/v1/stories/{slug}", { slug: "missing" }, { tags: ["home"] });
    expect(r1.ok).toBe(false);
    if (!r1.ok) {
      expect(r1.error.code).toBe("catalog.story_not_found");
      expect(r1.error.requestId).toBe("req-404");
      expect(r1.error.status).toBe(404);
      expect(r1.error.message).toBe(errorText("catalog.story_not_found", "req-404"));
    }

    const r2 = await serverApi.get("/api/v1/stories/{slug}", { slug: "BAD" }, { tags: ["home"] });
    expect(r2.ok).toBe(false);
    if (!r2.ok) {
      expect(r2.error.code).toBe("catalog.bad_slug");
      expect(r2.error.requestId).toBe("hdr-422");
      expect(r2.error.status).toBe(422);
    }

    const r3 = await serverApi.get("/api/v1/stories/{slug}", { slug: "boom" }, { tags: ["home"] });
    expect(r3.ok).toBe(false);
    if (!r3.ok) {
      expect(r3.error.code).toBe("internal.error");
      expect(r3.error.requestId).toBe("hdr-502");
      expect(r3.error.status).toBe(502);
      expect(r3.error.message).toBe(errorText("internal.error", "hdr-502"));
    }

    const r4 = await serverApi.get("/api/v1/stories/{slug}", { slug: "empty" }, { tags: ["home"] });
    expect(r4.ok).toBe(false);
    if (!r4.ok) {
      expect(r4.error.code).toBe("internal.error");
      expect(r4.error.requestId).toBe("hdr-500");
      expect(r4.error.status).toBe(500);
    }
  });

  it("network_error_code", async () => {
    const fetchMock = vi.fn<typeof fetch>().mockRejectedValueOnce(new TypeError("fetch failed"));
    globalThis.fetch = fetchMock;

    const res = await serverApi.get("/api/v1/stories/{slug}", { slug: STORY_SLUG }, { tags: ["home"] });
    expect(res.ok).toBe(false);
    if (!res.ok) {
      expect(res.error.code).toBe("network.unavailable");
      expect(res.error.status).toBe(0);
    }
  });

  it("timeout_5s", async () => {
    vi.useFakeTimers();
    let capturedSignal: AbortSignal | undefined;
    const fetchMock = vi.fn<typeof fetch>().mockImplementationOnce((_url, init) => {
      capturedSignal = init?.signal ?? undefined;
      return new Promise<Response>((_resolve, reject) => {
        if (!capturedSignal) {
          reject(new Error("missing abort signal"));
          return;
        }
        capturedSignal.addEventListener("abort", () => {
          reject(new DOMException("aborted", "AbortError"));
        });
      });
    });
    globalThis.fetch = fetchMock;

    const pending = serverApi.get("/api/v1/stories/{slug}", { slug: STORY_SLUG }, { tags: ["home"] });
    await vi.advanceTimersByTimeAsync(4999);
    expect(capturedSignal?.aborted).toBe(false);

    await vi.advanceTimersByTimeAsync(1);
    expect(capturedSignal?.aborted).toBe(true);
    const res = await pending;
    expect(res.ok).toBe(false);
    if (!res.ok) {
      expect(res.error.code).toBe("network.unavailable");
      expect(res.error.status).toBe(0);
    }
  });
});

describe("browser", () => {
  const origFetch = globalThis.fetch;
  const origSendBeacon = navigator.sendBeacon;

  afterEach(() => {
    globalThis.fetch = origFetch;
    Object.defineProperty(navigator, "sendBeacon", {
      value: origSendBeacon,
      configurable: true,
      writable: true,
    });
  });

  it("same_origin_credentials", async () => {
    const fetchMock = vi
      .fn<typeof fetch>()
      .mockResolvedValueOnce(jsonResponse(SAMPLE_STORY))
      .mockResolvedValueOnce(new Response(null, { status: 204 }))
      .mockResolvedValueOnce(new Response("nope", { status: 404, headers: { "x-request-id": "br-404" } }));
    globalThis.fetch = fetchMock;

    const rGet = await browserApi.get("/api/v1/stories/{slug}", { slug: STORY_SLUG });
    expect(rGet.ok).toBe(true);
    if (rGet.ok) {
      expect((rGet.data as typeof SAMPLE_STORY).slug).toBe(STORY_SLUG);
    }
    const [getUrl, getInit] = fetchMock.mock.calls[0];
    expect(String(getUrl)).toBe(`/api/v1/stories/${STORY_SLUG}`);
    expect(getInit?.method).toBe("GET");
    expect(getInit?.credentials).toBe("same-origin");

    const rPost = await browserApi.post("/api/v1/reads", {
      chapterId: "01940000-0000-7000-8000-000000000003",
      ms: 5000,
      scrollPct: 50,
    });
    expect(rPost.ok).toBe(true);
    if (rPost.ok) {
      expect(rPost.data).toBeUndefined();
    }

    const rErr = await browserApi.get("/api/v1/stories/{slug}", { slug: "missing" });
    expect(rErr.ok).toBe(false);
    if (!rErr.ok) {
      expect(rErr.error.code).toBe("internal.error");
      expect(rErr.error.requestId).toBe("br-404");
      expect(rErr.error.status).toBe(404);
      expect(rErr.error.message).toBe(errorText("internal.error", "br-404"));
    }
    const [postUrl, postInit] = fetchMock.mock.calls[1];
    expect(String(postUrl)).toBe("/api/v1/reads");
    expect(postInit?.method).toBe("POST");
    expect(postInit?.credentials).toBe("same-origin");
    expect(headerValue(postInit?.headers, "content-type")).toContain("application/json");
  });

  it("beacon_uses_sendBeacon", async () => {
    const beaconMock = vi.fn().mockReturnValue(true);
    Object.defineProperty(navigator, "sendBeacon", {
      value: beaconMock,
      configurable: true,
      writable: true,
    });

    const payload = {
      chapterId: "01940000-0000-7000-8000-000000000003",
      ms: 12000,
      scrollPct: 75,
    };
    const ok = browserApi.beacon("/reads", payload);
    expect(ok).toBe(true);
    expect(beaconMock).toHaveBeenCalledTimes(1);
    const [url, data] = beaconMock.mock.calls[0];
    expect(String(url)).toBe("/api/v1/reads");
    expect(data).toBeInstanceOf(Blob);
    const text = await new Promise<string>((resolve, reject) => {
      const reader = new FileReader();
      reader.onload = () => resolve(String(reader.result ?? ""));
      reader.onerror = () => reject(reader.error ?? new Error("FileReader failed"));
      reader.readAsText(data as Blob);
    });
    expect(JSON.parse(text)).toEqual(payload);
    expect((data as Blob).type).toContain("text/plain");

    // Prefix is not duplicated when caller already includes /api/v1.
    beaconMock.mockReturnValueOnce(false);
    const ok2 = browserApi.beacon("/api/v1/reads", payload);
    expect(ok2).toBe(false);
    expect(String(beaconMock.mock.calls[1][0])).toBe("/api/v1/reads");
  });
});

describe("errors", () => {
  it("unknown_code_fallback_with_request_id", () => {
    const reqId = "req-xyz-999";
    const text = errorText("nonexistent.code", reqId);
    expect(text).toBe(`Đã có lỗi xảy ra. Mã yêu cầu: ${reqId}`);
    expect(errorText("catalog.story_not_found", reqId)).toBe(errorMessages["catalog.story_not_found"]);
    expect(errorText("catalog.story_not_found", reqId).length).toBeGreaterThan(0);
    expect(errorText("nonexistent.code")).toBe("Đã có lỗi xảy ra. Mã yêu cầu: không rõ");
  });
});

describe("contracts", () => {
  it("detects_tag_drift", () => {
    const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "vocuc-m0-32-tags-"));
    try {
      const script = path.resolve(process.cwd(), "scripts/check-contracts.mjs");
      const baseTags = ["story:{uuid}", "home"];
      const cacheTagsPath = path.join(tmp, "cache-tags.json");
      const errorCodesPath = path.join(tmp, "error-codes.json");
      const tagsTsPath = path.join(tmp, "cache-tags.ts");
      const viTsPath = path.join(tmp, "vi.ts");

      fs.writeFileSync(cacheTagsPath, JSON.stringify(baseTags));
      fs.writeFileSync(errorCodesPath, JSON.stringify(["catalog.story_not_found"]));
      fs.writeFileSync(
        tagsTsPath,
        'export const TAG_PATTERNS = ["story:{uuid}", "home"] as const;\n',
      );
      fs.writeFileSync(
        viTsPath,
        'export const errorMessages: Record<string, string> = { "catalog.story_not_found": "Không tìm thấy." };\n',
      );

      const okRes = spawnSync(
        process.execPath,
        [
          script,
          "--cache-tags-file",
          cacheTagsPath,
          "--error-codes-file",
          errorCodesPath,
          "--tags-file",
          tagsTsPath,
          "--vi-file",
          viTsPath,
        ],
        { encoding: "utf8" },
      );
      expect(okRes.status, `baseline failed: ${okRes.stdout}${okRes.stderr}`).toBe(0);

      fs.writeFileSync(cacheTagsPath, JSON.stringify([...baseTags, "extra:{id}"]));
      const driftRes = spawnSync(
        process.execPath,
        [
          script,
          "--cache-tags-file",
          cacheTagsPath,
          "--error-codes-file",
          errorCodesPath,
          "--tags-file",
          tagsTsPath,
          "--vi-file",
          viTsPath,
        ],
        { encoding: "utf8" },
      );
      expect(driftRes.status).not.toBe(0);
      expect(`${driftRes.stdout}${driftRes.stderr}`).toContain("extra:{id}");

      // Drift on the frontend side only must also fail.
      fs.writeFileSync(cacheTagsPath, JSON.stringify(baseTags));
      fs.writeFileSync(
        tagsTsPath,
        'export const TAG_PATTERNS = ["story:{uuid}", "home", "fe-only:{id}"] as const;\n',
      );
      const feDriftRes = spawnSync(
        process.execPath,
        [
          script,
          "--cache-tags-file",
          cacheTagsPath,
          "--error-codes-file",
          errorCodesPath,
          "--tags-file",
          tagsTsPath,
          "--vi-file",
          viTsPath,
        ],
        { encoding: "utf8" },
      );
      expect(feDriftRes.status).not.toBe(0);
      expect(`${feDriftRes.stdout}${feDriftRes.stderr}`).toContain("fe-only:{id}");
    } finally {
      fs.rmSync(tmp, { recursive: true, force: true });
    }
  });

  it("detects_missing_error_text", () => {
    const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "vocuc-m0-32-errs-"));
    try {
      const script = path.resolve(process.cwd(), "scripts/check-contracts.mjs");
      const cacheTagsPath = path.join(tmp, "cache-tags.json");
      const errorCodesPath = path.join(tmp, "error-codes.json");
      const tagsTsPath = path.join(tmp, "cache-tags.ts");
      const viTsPath = path.join(tmp, "vi.ts");

      fs.writeFileSync(cacheTagsPath, JSON.stringify(["home"]));
      fs.writeFileSync(
        errorCodesPath,
        JSON.stringify(["catalog.story_not_found", "stats.missing_text"]),
      );
      fs.writeFileSync(tagsTsPath, 'export const TAG_PATTERNS = ["home"] as const;\n');
      fs.writeFileSync(
        viTsPath,
        'export const errorMessages: Record<string, string> = { "catalog.story_not_found": "Không tìm thấy." };\n',
      );

      const res = spawnSync(
        process.execPath,
        [
          script,
          "--cache-tags-file",
          cacheTagsPath,
          "--error-codes-file",
          errorCodesPath,
          "--tags-file",
          tagsTsPath,
          "--vi-file",
          viTsPath,
        ],
        { encoding: "utf8" },
      );
      expect(res.status).not.toBe(0);
      expect(`${res.stdout}${res.stderr}`).toContain("stats.missing_text");
    } finally {
      fs.rmSync(tmp, { recursive: true, force: true });
    }
  });

  it(
    "cli_matches_tags_and_errors",
    () => {
      const backendTags = runVocucJson("cache-tags");
      expect([...TAG_PATTERNS]).toEqual(backendTags);

      expect(tags.story("s1")).toBe("story:s1");
      expect(tags.chapter("c1")).toBe("chapter:c1");
      expect(tags.storyChapters("s1")).toBe("story-chapters:s1");
      expect(tags.genre(3)).toBe("genre:3");
      expect(tags.tag("t1")).toBe("tag:t1");
      expect(tags.home).toBe("home");
      expect(tags.rankings("hot")).toBe("rankings:hot");
      expect(tags.latest).toBe("latest");
      expect(tags.announcement).toBe("announcement");

      const backendErrors = runVocucJson("error-codes");
      const requiredCodes = [
        ...backendErrors,
        "catalog.story_not_found",
        "catalog.chapter_not_found",
        "catalog.bad_slug",
        "catalog.bad_chapter_number",
        "stats.bad_beacon",
        "stats.bad_origin",
        "server.not_ready",
        "server.timeout",
        "server.body_too_large",
        "server.not_found",
        "internal.error",
        "network.unavailable",
      ];
      for (const code of requiredCodes) {
        const msg = errorMessages[code];
        expect(typeof msg, `missing vi.ts entry for ${code}`).toBe("string");
        expect(msg.trim().length, `empty vi.ts entry for ${code}`).toBeGreaterThan(0);
      }

      // Check scripts and justfile wiring.
      const pkg = JSON.parse(
        fs.readFileSync(path.resolve(process.cwd(), "package.json"), "utf8"),
      ) as { scripts?: Record<string, string> };
      expect(pkg.scripts?.["gen:api"]).toContain("openapi-typescript");
      expect(pkg.scripts?.["gen:api"]).toContain("schema.ts");
      expect(pkg.scripts?.["check:contracts"]).toBeTruthy();

      const justfile = fs.readFileSync(path.join(repoRoot(), "justfile"), "utf8");
      const driftSection = justfile.split("check-drift:")[1]?.split("\n\n")[0] ?? "";
      expect(driftSection).toContain("check:contracts");

      // Check schema.ts exposes every OpenAPI path.
      const openapi = JSON.parse(
        fs.readFileSync(path.join(repoRoot(), "backend/openapi.json"), "utf8"),
      ) as { paths: Record<string, unknown> };
      const schemaText = fs.readFileSync(
        path.resolve(process.cwd(), "src/lib/api/schema.ts"),
        "utf8",
      );
      for (const p of Object.keys(openapi.paths)) {
        expect(schemaText, `schema.ts missing path ${p}`).toContain(`"${p}"`);
      }
    },
    60_000,
  );
});

describe("types", () => {
  it(
    "wrong_field_fails",
    () => {
      const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "vocuc-m0-32-tsc-"));
      const frontendRoot = process.env.VOCUC_REPO_ROOT
        ? path.join(process.env.VOCUC_REPO_ROOT, "frontend")
        : process.cwd();
      const tscBin = path.resolve(frontendRoot, "node_modules/.bin/tsc");
      const serverPath = path.resolve(frontendRoot, "src/lib/api/server.ts");
      try {
        const writeFixture = (fileName: string, body: string) => {
          const tsconfigPath = path.join(tmp, `${fileName}.tsconfig.json`);
          const targetPath = path.join(tmp, `${fileName}.ts`);
          fs.writeFileSync(targetPath, body);
          fs.writeFileSync(
            tsconfigPath,
            JSON.stringify({
              compilerOptions: {
                target: "ES2022",
                module: "esnext",
                moduleResolution: "bundler",
                strict: true,
                noEmit: true,
                allowImportingTsExtensions: true,
                skipLibCheck: true,
                typeRoots: [path.resolve(frontendRoot, "node_modules/@types")],
                types: ["node"],
              },
              files: [targetPath],
            }),
          );
          return tsconfigPath;
        };

        const validCfg = writeFixture(
          "valid",
          `import { serverApi } from ${JSON.stringify(serverPath.replace(/\.ts$/, ""))};\n` +
            `export async function ok() {\n` +
            `  const res = await serverApi.get("/api/v1/stories/{slug}", { slug: "demo" }, { tags: ["home"] });\n` +
            `  if (res.ok) { const s: string = res.data.slug; const n: number = res.data.chapters[0].number; return s + String(n); }\n` +
            `  return res.error.code;\n` +
            `}\n`,
        );
        execFileSync(tscBin, ["--noEmit", "-p", validCfg], { encoding: "utf8", timeout: 30_000 });

        const badCfg = writeFixture(
          "bad",
          `import { serverApi } from ${JSON.stringify(serverPath.replace(/\.ts$/, ""))};\n` +
            `export async function bad() {\n` +
            `  const res = await serverApi.get("/api/v1/stories/{slug}", { slug: "demo" }, { tags: ["home"] });\n` +
            `  if (res.ok) { return res.data.nonExistentField; }\n` +
            `  return "";\n` +
            `}\n`,
        );
        const badRes = spawnSync(tscBin, ["--noEmit", "-p", badCfg], {
          encoding: "utf8",
          timeout: 30_000,
        });
        expect(badRes.status).not.toBe(0);
        expect(`${badRes.stdout}${badRes.stderr}`).toContain("nonExistentField");
      } finally {
        fs.rmSync(tmp, { recursive: true, force: true });
      }
    },
    60_000,
  );
});
