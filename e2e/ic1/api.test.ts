import { type ChildProcess, spawn, spawnSync } from "node:child_process";
import crypto from "node:crypto";
import fs from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { afterAll, beforeAll, describe, expect, it } from "vitest";

interface Schema {
  $ref?: string;
  type?: string | string[];
  required?: string[];
  properties?: Record<string, Schema>;
  items?: Schema;
  minimum?: number;
  format?: string;
}

interface OpenApiDoc {
  paths: Record<
    string,
    {
      get?: {
        responses: Record<
          string,
          {
            content?: {
              "application/json"?: {
                schema: Schema;
              };
            };
          }
        >;
      };
    }
  >;
  components?: {
    schemas?: Record<string, Schema>;
  };
}

interface SeedManifest {
  stories: Array<{ slug: string; weight: number }>;
}

interface StoryDto {
  id: string;
  slug: string;
  title: string;
  synopsis: string;
  author: { userId: string; penName: string };
  progress: string;
  publishedChapterCount: number;
  wordCount: number;
  lastChapterAt: string;
  chapters: Array<{ number: number; title: string; publishedAt: string }>;
}

interface ChapterDto {
  id: string;
  storyId: string;
  storySlug: string;
  storyTitle: string;
  number: number;
  title: string;
  publishedAt: string;
  wordCount: number;
  content: { version: number; blocks: unknown[] };
  prev?: number | null;
  next?: number | null;
}

const UUID_RE = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;
const RFC3339_RE = /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(\.\d+)?(Z|[+-]\d{2}:\d{2})$/;

function resolveRef(doc: OpenApiDoc, ref: string): Schema {
  const prefix = "#/components/schemas/";
  if (!ref.startsWith(prefix)) {
    throw new Error(`Unsupported $ref: ${ref}`);
  }
  const name = ref.slice(prefix.length);
  const target = doc.components?.schemas?.[name];
  if (!target) {
    throw new Error(`Unresolved schema ref: ${ref}`);
  }
  return target;
}

function validateValue(doc: OpenApiDoc, schema: Schema, value: unknown, at: string): void {
  if (schema.$ref) {
    validateValue(doc, resolveRef(doc, schema.$ref), value, at);
    return;
  }
  if (schema.type !== undefined) {
    const allowed = Array.isArray(schema.type) ? schema.type : [schema.type];
    const matches = allowed.some((t) => {
      if (t === "null") return value === null;
      if (t === "array") return Array.isArray(value);
      if (t === "object") return typeof value === "object" && value !== null && !Array.isArray(value);
      if (t === "integer") return typeof value === "number" && Number.isInteger(value);
      if (t === "number") return typeof value === "number" && Number.isFinite(value);
      if (t === "string") return typeof value === "string";
      if (t === "boolean") return typeof value === "boolean";
      return false;
    });
    expect(matches, `${at}: expected type ${JSON.stringify(allowed)}, got ${typeof value} (${JSON.stringify(value)})`).toBe(true);
    if (value === null) {
      return;
    }
  }
  if (typeof value === "number" && schema.minimum !== undefined) {
    expect(value, `${at}: ${value} < minimum ${schema.minimum}`).toBeGreaterThanOrEqual(schema.minimum);
  }
  if (typeof value === "string") {
    if (schema.format === "uuid") {
      expect(UUID_RE.test(value), `${at}: invalid uuid ${value}`).toBe(true);
    } else if (schema.format === "date-time") {
      expect(
        RFC3339_RE.test(value) && !Number.isNaN(Date.parse(value)),
        `${at}: invalid date-time ${value}`,
      ).toBe(true);
    }
  }
  if (schema.required && typeof value === "object" && value !== null) {
    const obj = value as Record<string, unknown>;
    for (const key of schema.required) {
      expect(Object.prototype.hasOwnProperty.call(obj, key) && obj[key] !== undefined, `${at}: missing required field "${key}"`).toBe(true);
    }
  }
  if (schema.properties && typeof value === "object" && value !== null) {
    const obj = value as Record<string, unknown>;
    for (const [key, propSchema] of Object.entries(schema.properties)) {
      if (Object.prototype.hasOwnProperty.call(obj, key) && obj[key] !== undefined) {
        validateValue(doc, propSchema, obj[key], `${at}.${key}`);
      }
    }
  }
  if (schema.items && Array.isArray(value)) {
    for (let i = 0; i < value.length; i += 1) {
      validateValue(doc, schema.items, value[i], `${at}[${i}]`);
    }
  }
}

function repoRoot(): string {
  return process.env.VOCUC_REPO_ROOT ?? path.resolve(process.cwd(), "..");
}

function withDatabase(baseUrl: string, dbName: string): string {
  const u = new URL(baseUrl);
  u.pathname = `/${dbName}`;
  return u.toString();
}

function findFreePort(): Promise<number> {
  return new Promise((resolve, reject) => {
    const srv = net.createServer();
    srv.on("error", reject);
    srv.listen(0, "127.0.0.1", () => {
      const addr = srv.address();
      if (!addr || typeof addr === "string") {
        srv.close();
        reject(new Error("failed to bind ephemeral port"));
        return;
      }
      const { port } = addr;
      srv.close((err) => (err ? reject(err) : resolve(port)));
    });
  });
}

function runPsql(adminUrl: string, sql: string): void {
  const res = spawnSync("psql", [adminUrl, "-v", "ON_ERROR_STOP=1", "-c", sql], {
    encoding: "utf8",
    timeout: 15_000,
  });
  if (res.status !== 0) {
    throw new Error(`psql failed (${res.status}): ${res.stderr}`);
  }
}

function ensureVocucBin(root: string): string {
  if (process.env.VOCUC_BIN) {
    return process.env.VOCUC_BIN;
  }
  const candidate = path.join(root, "backend/target/debug/vocuc");
  if (fs.existsSync(candidate)) {
    return candidate;
  }
  const build = spawnSync("cargo", ["build", "--manifest-path", path.join(root, "backend/Cargo.toml"), "-p", "server"], {
    cwd: root,
    encoding: "utf8",
    timeout: 180_000,
  });
  if (build.status !== 0) {
    throw new Error(`cargo build -p server failed: ${build.stderr}`);
  }
  return candidate;
}

async function fetchWithTimeout(url: string, headers?: Record<string, string>): Promise<Response> {
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), 5_000);
  try {
    return await fetch(url, { headers, signal: controller.signal });
  } finally {
    clearTimeout(timer);
  }
}

async function waitForReady(baseUrl: string): Promise<void> {
  const deadline = Date.now() + 15_000;
  let lastStatus = "no response";
  while (Date.now() < deadline) {
    try {
      const res = await fetchWithTimeout(`${baseUrl}/ready`);
      if (res.status === 200) {
        return;
      }
      lastStatus = `HTTP ${res.status}`;
    } catch (err) {
      lastStatus = err instanceof Error ? err.message : String(err);
    }
    await new Promise((r) => setTimeout(r, 100));
  }
  throw new Error(`vocuc serve did not become ready within 15s (last: ${lastStatus})`);
}

async function stopProcess(proc: ChildProcess | undefined): Promise<void> {
  if (!proc || proc.exitCode !== null) return;
  proc.kill("SIGTERM");
  await new Promise<void>((resolve) => {
    const timer = setTimeout(() => {
      if (proc.exitCode === null) proc.kill("SIGKILL");
      resolve();
    }, 5_000);
    proc.once("exit", () => {
      clearTimeout(timer);
      resolve();
    });
  });
}

describe("ic1", () => {
  const root = repoRoot();
  let openapi: OpenApiDoc;
  let storySchema: Schema;
  let chapterSchema: Schema;
  let manifest: SeedManifest;
  let tempDir = "";
  let dbName = "";
  let adminUrl = "";
  let baseUrl = "";
  let serverProc: ChildProcess | undefined;
  let serverStderr = "";

  beforeAll(async () => {
    const rawAdmin = process.env.VOCUC_TEST_DATABASE_URL;
    if (!rawAdmin) {
      throw new Error("VOCUC_TEST_DATABASE_URL must be set for IC-1");
    }
    adminUrl = withDatabase(rawAdmin, "postgres");
    dbName = `vocuc_ic1_${crypto.randomBytes(6).toString("hex")}`;
    tempDir = fs.mkdtempSync(path.join(os.tmpdir(), "vocuc-ic1-"));

    const openapiRaw = fs.readFileSync(path.join(root, "backend/openapi.json"), "utf8");
    openapi = JSON.parse(openapiRaw) as OpenApiDoc;
    const sSchema =
      openapi.paths["/api/v1/stories/{slug}"]?.get?.responses["200"]?.content?.["application/json"]?.schema;
    const cSchema =
      openapi.paths["/api/v1/stories/{slug}/chapters/{number}"]?.get?.responses["200"]?.content?.[
        "application/json"
      ]?.schema;
    if (!sSchema || !cSchema) {
      throw new Error("backend/openapi.json missing story or chapter 200 schema");
    }
    storySchema = sSchema;
    chapterSchema = cSchema;

    const bin = ensureVocucBin(root);
    runPsql(adminUrl, `CREATE DATABASE ${dbName}`);
    const dbUrl = withDatabase(rawAdmin, dbName);
    const port = await findFreePort();
    baseUrl = `http://127.0.0.1:${port}`;
    const env = {
      ...process.env,
      VOCUC_DATABASE_URL: dbUrl,
      VOCUC_PUBLIC_ORIGIN: baseUrl,
      VOCUC_BIND: `127.0.0.1:${port}`,
      VOCUC_LOG_LEVEL: "error",
    };

    const mig = spawnSync(bin, ["migrate"], { cwd: tempDir, env, encoding: "utf8", timeout: 60_000 });
    if (mig.status !== 0) {
      throw new Error(`vocuc migrate failed: ${mig.stdout}\n${mig.stderr}`);
    }

    const seed = spawnSync(
      bin,
      ["seed", "--test-data", "--stories", "20", "--chapters", "5", "--seed", "7"],
      { cwd: tempDir, env, encoding: "utf8", timeout: 60_000 },
    );
    if (seed.status !== 0) {
      throw new Error(`vocuc seed failed: ${seed.stdout}\n${seed.stderr}`);
    }

    manifest = JSON.parse(
      fs.readFileSync(path.join(tempDir, "seed-manifest.json"), "utf8"),
    ) as SeedManifest;

    serverProc = spawn(bin, ["serve"], {
      cwd: tempDir,
      env,
      stdio: ["ignore", "pipe", "pipe"],
    });
    serverProc.stderr?.on("data", (chunk: Buffer) => {
      serverStderr += chunk.toString("utf8");
    });

    try {
      await waitForReady(baseUrl);
    } catch (err) {
      await stopProcess(serverProc);
      throw new Error(`${String(err)}\nserver stderr:\n${serverStderr}`);
    }
  }, 240_000);

  afterAll(async () => {
    await stopProcess(serverProc);
    if (dbName && adminUrl) {
      try {
        runPsql(adminUrl, `DROP DATABASE IF EXISTS ${dbName} WITH (FORCE)`);
      } catch (err) {
        console.error("cleanup drop db failed:", err);
      }
    }
    if (tempDir) {
      fs.rmSync(tempDir, { recursive: true, force: true });
    }
  }, 30_000);

  it("all_stories_schema_valid", async () => {
    expect(manifest.stories.length).toBe(20);
    for (const entry of manifest.stories) {
      const res = await fetchWithTimeout(`${baseUrl}/api/v1/stories/${encodeURIComponent(entry.slug)}`);
      expect(res.status, `story ${entry.slug}`).toBe(200);
      expect(res.headers.get("content-type")).toContain("application/json");
      expect(res.headers.get("cache-control")).toContain("s-maxage=60");
      const body = (await res.json()) as StoryDto;
      validateValue(openapi, storySchema, body, `story(${entry.slug})`);
      expect(body.slug).toBe(entry.slug);
      expect(body.publishedChapterCount).toBe(5);
      expect(body.chapters.length).toBe(5);
    }
  }, 60_000);

  it("all_chapters_schema_valid", async () => {
    let checked = 0;
    for (const entry of manifest.stories) {
      const sRes = await fetchWithTimeout(`${baseUrl}/api/v1/stories/${encodeURIComponent(entry.slug)}`);
      expect(sRes.status).toBe(200);
      const story = (await sRes.json()) as StoryDto;
      for (const chItem of story.chapters) {
        const res = await fetchWithTimeout(
          `${baseUrl}/api/v1/stories/${encodeURIComponent(entry.slug)}/chapters/${chItem.number}`,
        );
        expect(res.status, `${entry.slug} ch ${chItem.number}`).toBe(200);
        expect(res.headers.get("content-type")).toContain("application/json");
        expect(res.headers.get("cache-control")).toContain("s-maxage=60");
        const ch = (await res.json()) as ChapterDto;
        validateValue(openapi, chapterSchema, ch, `chapter(${entry.slug}#${chItem.number})`);
        expect(ch.storySlug).toBe(entry.slug);
        expect(ch.number).toBe(chItem.number);
        expect(ch.wordCount).toBeGreaterThan(0);
        expect(ch.content.blocks.length).toBeGreaterThan(0);
        checked += 1;
      }
    }
    expect(checked).toBe(100);
  }, 60_000);

  it("prev_next_chain", async () => {
    for (const entry of manifest.stories) {
      const forward: number[] = [];
      let cur: number | null | undefined = 1;
      const seen = new Set<number>();
      let prevExpected: number | null = null;

      while (cur !== null && cur !== undefined) {
        expect(seen.has(cur), `${entry.slug}: cycle at chapter ${cur}`).toBe(false);
        seen.add(cur);
        const res = await fetchWithTimeout(
          `${baseUrl}/api/v1/stories/${encodeURIComponent(entry.slug)}/chapters/${cur}`,
        );
        expect(res.status).toBe(200);
        const ch = (await res.json()) as ChapterDto;
        expect(ch.prev ?? null, `${entry.slug} ch ${cur} prev`).toBe(prevExpected);
        forward.push(ch.number);
        prevExpected = ch.number;
        cur = ch.next;
      }
      expect(forward, `${entry.slug} forward`).toEqual([1, 2, 3, 4, 5]);

      const backward: number[] = [];
      let backCur: number | null | undefined = 5;
      const backSeen = new Set<number>();
      let nextExpected: number | null = null;

      while (backCur !== null && backCur !== undefined) {
        expect(backSeen.has(backCur), `${entry.slug}: backward cycle at ${backCur}`).toBe(false);
        backSeen.add(backCur);
        const res = await fetchWithTimeout(
          `${baseUrl}/api/v1/stories/${encodeURIComponent(entry.slug)}/chapters/${backCur}`,
        );
        expect(res.status).toBe(200);
        const ch = (await res.json()) as ChapterDto;
        expect(ch.next ?? null, `${entry.slug} ch ${backCur} next`).toBe(nextExpected);
        backward.push(ch.number);
        nextExpected = ch.number;
        backCur = ch.prev;
      }
      expect(backward, `${entry.slug} backward`).toEqual([5, 4, 3, 2, 1]);
    }
  }, 60_000);

  it("not_found_envelope", async () => {
    const missingSlug = "khong-ton-tai-ic1";
    const sRes = await fetchWithTimeout(`${baseUrl}/api/v1/stories/${missingSlug}`);
    expect(sRes.status).toBe(404);
    expect(sRes.headers.get("cache-control")).toContain("s-maxage=30");
    const sBody = (await sRes.json()) as {
      error: { code: string; message: string; requestId: string };
    };
    expect(sBody.error.code).toBe("catalog.story_not_found");
    expect(sBody.error.message.length).toBeGreaterThan(0);
    expect(sBody.error.requestId.length).toBeGreaterThan(0);

    const existingSlug = manifest.stories[0].slug;
    const cRes = await fetchWithTimeout(`${baseUrl}/api/v1/stories/${existingSlug}/chapters/999`);
    expect(cRes.status).toBe(404);
    expect(cRes.headers.get("cache-control")).toContain("s-maxage=30");
    const cBody = (await cRes.json()) as {
      error: { code: string; message: string; requestId: string };
    };
    expect(cBody.error.code).toBe("catalog.chapter_not_found");
    expect(cBody.error.message.length).toBeGreaterThan(0);
    expect(cBody.error.requestId.length).toBeGreaterThan(0);
  });

  it("bad_number_envelope", async () => {
    const existingSlug = manifest.stories[0].slug;
    for (const bad of ["0", "abc", "-1", "100001"]) {
      const res = await fetchWithTimeout(`${baseUrl}/api/v1/stories/${existingSlug}/chapters/${bad}`);
      expect(res.status, `chapter=${bad}`).toBe(422);
      const body = (await res.json()) as {
        error: { code: string; message: string; requestId: string; fields?: Record<string, string> };
      };
      expect(body.error.code).toBe("catalog.bad_chapter_number");
      expect(body.error.fields?.number).toBeTruthy();
      expect(body.error.requestId.length).toBeGreaterThan(0);
    }

    const badSlugRes = await fetchWithTimeout(`${baseUrl}/api/v1/stories/BAD_SLUG`);
    expect(badSlugRes.status).toBe(422);
    const badSlugBody = (await badSlugRes.json()) as {
      error: { code: string; fields?: Record<string, string>; requestId: string };
    };
    expect(badSlugBody.error.code).toBe("catalog.bad_slug");
    expect(badSlugBody.error.fields?.slug).toBeTruthy();
    expect(badSlugBody.error.requestId.length).toBeGreaterThan(0);
  });

  it("request_id_matches_header", async () => {
    const existingSlug = manifest.stories[0].slug;
    const customId = "ic1-req-check-001";

    const okRes = await fetchWithTimeout(`${baseUrl}/api/v1/stories/${existingSlug}`, {
      "x-request-id": customId,
    });
    expect(okRes.status).toBe(200);
    expect(okRes.headers.get("x-request-id")).toBe(customId);

    for (const [urlPath, expectedStatus] of [
      [`/api/v1/stories/khong-ton-tai-ic1`, 404],
      [`/api/v1/stories/${existingSlug}/chapters/0`, 422],
    ] as const) {
      const customRes = await fetchWithTimeout(`${baseUrl}${urlPath}`, {
        "x-request-id": customId,
      });
      expect(customRes.status).toBe(expectedStatus);
      expect(customRes.headers.get("x-request-id")).toBe(customId);
      const customBody = (await customRes.json()) as { error: { requestId: string } };
      expect(customBody.error.requestId).toBe(customId);

      const autoRes = await fetchWithTimeout(`${baseUrl}${urlPath}`);
      expect(autoRes.status).toBe(expectedStatus);
      const headerId = autoRes.headers.get("x-request-id");
      expect(headerId).toBeTruthy();
      const autoBody = (await autoRes.json()) as { error: { requestId: string } };
      expect(autoBody.error.requestId).toBe(headerId);
    }
  });
});
