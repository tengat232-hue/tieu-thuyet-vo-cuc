/**
 * Unit acceptance tests for M0-15: what the page asks of the cache, and when it fails.
 * Written by the chief engineer (ADR-048). PROTECTED: a module branch must not change it.
 */
import type { ComponentType } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const cacheCalls = vi.hoisted(
  () => [] as Array<{ key: string[]; opts: { tags: string[]; revalidate: number | false }; ran: boolean }>,
);

vi.mock("next/cache", () => ({
  unstable_cache: (
    fn: () => Promise<unknown>,
    key: string[],
    opts: { tags: string[]; revalidate: number | false },
  ) => {
    const call = { key, opts, ran: false };
    cacheCalls.push(call);
    return () => {
      call.ran = true;
      return fn();
    };
  },
}));

vi.mock("next/navigation", () => ({
  notFound: () => {
    throw new Error("NEXT_NOT_FOUND");
  },
}));

import StoryError from "../app/(public)/truyen/[story]/error";
import StoryPage, { generateMetadata, generateStaticParams } from "../app/(public)/truyen/[story]/page";
import { cachePage } from "./cache-page";

const ID = "0190b5a0-0000-7000-8000-000000000001";
const STORY = {
  id: ID,
  slug: "kiem-dao",
  title: "Kiếm Đạo",
  synopsis: "Tóm tắt.",
  author: { userId: ID, penName: "Mộng Sinh" },
  progress: "ongoing",
  publishedChapterCount: 2, reads: 0, ratingAverage: null, ratingCount: 0,
  wordCount: 10,
  lastChapterAt: "2026-12-20T10:00:00Z",
  chapters: [
    { number: 1, title: "Mở đầu", publishedAt: "2026-12-20T10:00:00Z" },
    { number: 7, title: "Gặp gỡ", publishedAt: "2026-12-20T10:00:00Z" },
  ],
};

const fetchMock = vi.fn();
const props = (story: string) => ({ params: Promise.resolve({ story }) });

function answer(status: number, body: unknown): void {
  fetchMock.mockImplementation(async () => new Response(JSON.stringify(body), { status }));
}

beforeEach(() => {
  cacheCalls.length = 0;
  fetchMock.mockReset();
  vi.stubGlobal("fetch", fetchMock);
  vi.stubEnv("VOCUC_INTERNAL_API_URL", "http://api.test/api/v1");
});

afterEach(() => {
  vi.unstubAllGlobals();
  vi.unstubAllEnvs();
});

describe("cache-page", () => {
  it("attaches_tags_and_lifetime", async () => {
    await cachePage({ tags: ["story:1", "latest"], revalidate: 300 });
    await cachePage({ tags: ["story:2"], revalidate: false });
    expect(cacheCalls.map((c) => c.opts)).toEqual([
      { tags: ["story:1", "latest"], revalidate: 300 },
      { tags: ["story:2"], revalidate: false },
    ]);
    expect(cacheCalls.every((c) => c.ran), "the cached function must run during the render").toBe(true);
  });

  it("distinct_keys", async () => {
    const variants = [
      { tags: ["a"], revalidate: 60 },
      { tags: ["b"], revalidate: 60 },
      { tags: ["a", "b"], revalidate: 60 },
      { tags: ["a"], revalidate: 300 },
      { tags: ["a"], revalidate: false as const },
    ];
    for (const v of variants) await cachePage(v);
    expect(new Set(cacheCalls.map((c) => JSON.stringify(c.key))).size).toBe(variants.length);
  });
});

describe("story-page", () => {
  it("found_uses_story_tags_300s", async () => {
    answer(200, STORY);
    const html = renderToStaticMarkup(await StoryPage(props("kiem-dao")));
    expect(html).toContain("Kiếm Đạo");
    expect(html).toContain("Mộng Sinh");
    expect(html).toContain("Tóm tắt.");
    expect(html).toMatch(/2\s+chương/i);
    expect(html).toMatch(/href="\/truyen\/kiem-dao\/chuong-1"[^>]*>[^<]*(<[^/][^>]*>[^<]*)*Mở đầu/);
    expect(html).toMatch(/href="\/truyen\/kiem-dao\/chuong-7"/);
    expect(cacheCalls.length).toBeGreaterThan(0);
    for (const { opts } of cacheCalls) {
      expect([...opts.tags].sort()).toEqual([`story-chapters:${ID}`, `story:${ID}`]);
      expect(opts.revalidate).toBe(300);
    }
    const [url, init] = fetchMock.mock.calls[0] as [string, { next?: { tags?: string[]; revalidate?: unknown } }];
    expect(String(url)).toBe("http://api.test/api/v1/stories/kiem-dao");
    expect(init.next?.revalidate, "the fetch itself must not be stored without its id tag").toBeUndefined();
  });

  it("missing_uses_latest_60s", async () => {
    answer(404, { error: { code: "catalog.story_not_found", message: "x", requestId: "r" } });
    await expect(StoryPage(props("nope"))).rejects.toThrow("NEXT_NOT_FOUND");
    expect(cacheCalls.length).toBeGreaterThan(0);
    for (const { opts } of cacheCalls) expect(opts).toEqual({ tags: ["latest"], revalidate: 60 });
  });

  it("malformed_slug_not_found_without_api", async () => {
    answer(200, STORY);
    for (const bad of ["Kiem-Dao", "ki%E1%BA%BFm", "a_b", "", "a".repeat(81), "ok\nx"]) {
      await expect(StoryPage(props(bad)), JSON.stringify(bad)).rejects.toThrow("NEXT_NOT_FOUND");
    }
    expect(fetchMock).not.toHaveBeenCalled();
    for (const good of ["a", "a".repeat(80), "tien-hiep-2"]) await StoryPage(props(good));
    expect(fetchMock).toHaveBeenCalledTimes(3);
  });

  it("other_errors_throw", async () => {
    for (const status of [400, 429, 500, 503]) {
      cacheCalls.length = 0;
      answer(status, { error: { code: "internal.error", message: "x", requestId: "r" } });
      const failure = await StoryPage(props(`loi-${status}`)).then(
        () => "rendered",
        (e: Error) => e.message,
      );
      expect(failure, `status ${status}`).not.toBe("rendered");
      expect(failure, `status ${status}`).not.toBe("NEXT_NOT_FOUND");
      expect(cacheCalls, `status ${status} must not be stored`).toEqual([]);
    }
    fetchMock.mockRejectedValue(new TypeError("connection refused"));
    await expect(StoryPage(props("mat-mang"))).rejects.not.toThrow("NEXT_NOT_FOUND");
  });

  it("metadata_title_and_indexable_flag", async () => {
    answer(200, STORY);
    for (const [flag, indexable] of [
      [undefined, false],
      ["false", false],
      ["1", false],
      ["true", true],
    ] as const) {
      vi.stubEnv("VOCUC_PUBLIC_INDEXABLE", flag);
      const meta = await generateMetadata(props("kiem-dao"));
      expect(meta.title).toBe("Kiếm Đạo — Tiểu Thuyết Vô Cực");
      expect(/noindex|"index":false/.test(JSON.stringify(meta.robots ?? "")), `flag ${flag}`).toBe(!indexable);
    }
  });

  it("nothing_prebuilt", async () => {
    expect(await generateStaticParams()).toEqual([]);
  });

  it("error_page_speaks_vietnamese", () => {
    const ErrorPage = StoryError as ComponentType<{ error: Error; reset: () => void }>;
    const html = renderToStaticMarkup(<ErrorPage error={new Error("bí mật nội bộ")} reset={() => {}} />);
    expect(html).toMatch(/lỗi/i);
    expect(html, "never shows the internal message").not.toContain("bí mật");
  });
});
