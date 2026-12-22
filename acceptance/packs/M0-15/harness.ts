/** Shared helpers of the page packs (M0-15, M0-16). Protected (ADR-048): do not edit. */
import { randomBytes, randomUUID } from "node:crypto";
import { readFileSync } from "node:fs";
import path from "node:path";
import { gzipSync } from "node:zlib";
import { expect } from "@playwright/test";

export const API = "http://127.0.0.1:8115";
export const WEB = "http://127.0.0.1:3115";

export interface MockState {
  calls: Record<string, number>;
  cookies: number;
  reads: Array<{ chapterId: string; ms: number; scrollPct: number }>;
}

export interface StoryFixture {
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

/** Unique per test, so a page cached by an earlier run can never be mistaken for a fresh one. */
export function uniqueSlug(prefix: string): string {
  return `${prefix}-${randomBytes(5).toString("hex")}`;
}

export function makeStory(slug: string, numbers: number[]): StoryFixture {
  return {
    id: randomUUID(),
    slug,
    title: `Kiếm Đạo & <b>Độc Tôn</b> ${slug}`,
    synopsis: `Một thiếu niên bước vào giang hồ (${slug}).`,
    author: { userId: randomUUID(), penName: `Bút danh ${slug}` },
    progress: "ongoing",
    publishedChapterCount: numbers.length,
    wordCount: 3000 * numbers.length,
    lastChapterAt: "2026-12-20T10:00:00Z",
    chapters: numbers.map((number) => ({
      number,
      title: `Tiêu đề ${number} của ${slug}`,
      publishedAt: "2026-12-20T10:00:00Z",
    })),
  };
}

export const storyApi = (slug: string) => `/api/v1/stories/${slug}`;
export const storyPage = (slug: string) => `/truyen/${slug}`;

export async function setMock(patch: {
  responses?: Record<string, unknown>;
  remove?: string[];
  down?: boolean;
}): Promise<void> {
  const res = await fetch(`${API}/_mock/set`, { method: "POST", body: JSON.stringify(patch) });
  expect(res.status, "mock API accepted the change").toBe(200);
}

export async function mockState(): Promise<MockState> {
  return (await (await fetch(`${API}/_mock/state`)).json()) as MockState;
}

export async function calls(apiPath: string): Promise<number> {
  return (await mockState()).calls[apiPath] ?? 0;
}

/** One request straight to the web server: no browser, no client cache. */
export async function get(
  pagePath: string,
  headers: Record<string, string> = {},
): Promise<{ status: number; html: string; cacheControl: string }> {
  const res = await fetch(`${WEB}${pagePath}`, { headers, redirect: "manual" });
  return { status: res.status, html: await res.text(), cacheControl: res.headers.get("cache-control") ?? "" };
}

export async function revalidate(...tags: string[]): Promise<void> {
  const res = await fetch(`${WEB}/api/revalidate`, {
    method: "POST",
    headers: { authorization: "Bearer pack-secret", "content-type": "application/json" },
    body: JSON.stringify({ tags }),
  });
  expect(res.status, `revalidate ${tags.join(", ")}`).toBe(200);
}

/** gzip size of the page's own scripts: chunks under static/chunks/app/ that its HTML loads. */
export async function firstPartyScriptBytes(html: string, part = ""): Promise<{ files: string[]; bytes: number }> {
  const files = [...new Set(html.match(/\/_next\/static\/chunks\/app\/[^"'\\\s]+?\.js/g) ?? [])].filter((f) => f.includes(part));
  let bytes = 0;
  for (const file of files) {
    const res = await fetch(`${WEB}${file}`);
    expect(res.status, file).toBe(200);
    bytes += gzipSync(Buffer.from(await res.arrayBuffer())).length;
  }
  return { files, bytes };
}

export function webLog(): string {
  return readFileSync(path.join(process.cwd(), ".next", "pack-web.log"), "utf8");
}
