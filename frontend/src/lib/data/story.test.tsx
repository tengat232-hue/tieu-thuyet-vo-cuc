import { fireEvent, render, screen } from "@testing-library/react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

const cached = vi.hoisted(() => vi.fn());
vi.mock("next/cache", () => ({
  unstable_cache: (fn: () => Promise<unknown>, _key: string[], opts: unknown) => {
    cached(opts);
    return fn;
  },
}));
vi.mock("next/navigation", () => ({
  notFound: () => {
    throw new Error("NEXT_NOT_FOUND");
  },
}));

import StoryError from "../../app/(public)/truyen/[story]/error";
import StoryNotFound, { metadata as notFoundMetadata } from "../../app/(public)/truyen/[story]/not-found";
import StoryPage, { generateMetadata } from "../../app/(public)/truyen/[story]/page";

const HOSTILE = `</a><script>alert(1)</script>"'&`;
const ESCAPED = "&lt;/a&gt;&lt;script&gt;alert(1)&lt;/script&gt;&quot;&#x27;&amp;";
const STORY = {
  id: "0190b5a0-0000-7000-8000-000000000001",
  slug: "javascript:alert(1)",
  title: `T${HOSTILE}`,
  synopsis: `S${HOSTILE}`,
  author: { userId: "u", penName: `P${HOSTILE}` },
  progress: "ongoing",
  publishedChapterCount: 2, reads: 0, ratingAverage: null, ratingCount: 0,
  wordCount: 10,
  lastChapterAt: "2026-12-20T10:00:00Z",
  chapters: [
    { number: 1, title: `C${HOSTILE}`, publishedAt: "2026-12-20T10:00:00Z" },
    { number: 7, title: "Gặp gỡ", publishedAt: "2026-12-20T10:00:00Z" },
  ],
};

const fetchMock = vi.fn();
const props = (story: string) => ({ params: Promise.resolve({ story }) });

beforeEach(() => {
  vi.stubGlobal("fetch", fetchMock);
  vi.stubEnv("VOCUC_INTERNAL_API_URL", "http://api.test/api/v1");
});

afterEach(() => {
  fetchMock.mockReset();
  cached.mockReset();
  vi.unstubAllGlobals();
  vi.unstubAllEnvs();
});

it("renders hostile text as text and builds links from the requested slug", async () => {
  fetchMock.mockResolvedValue(Response.json(STORY));
  expect(renderToStaticMarkup(await StoryPage(props("kiem-dao")))).toBe(
    `<main><h1>T${ESCAPED}</h1><p>Tác giả: P${ESCAPED}</p><p>S${ESCAPED}</p>` +
      "<h2>Danh sách chương</h2><p>2 chương</p><ul>" +
      `<li><a href="/truyen/kiem-dao/chuong-1">Chương 1: C${ESCAPED}</a></li>` +
      '<li><a href="/truyen/kiem-dao/chuong-7">Chương 7: Gặp gỡ</a></li></ul></main>',
  );
});

it("sends nothing about the reader to the API", async () => {
  fetchMock.mockResolvedValue(Response.json(STORY));
  await StoryPage(props("kiem-dao"));
  const [, init] = fetchMock.mock.calls[0] as [string, RequestInit & { next: unknown }];
  expect(init.headers).toBeUndefined();
  expect(init.credentials).toBe("omit");
  expect(init.next).toEqual({ tags: [] });
});

it("names the API failure for the server log", async () => {
  fetchMock.mockResolvedValue(
    Response.json({ error: { code: "server.not_ready", message: "x", requestId: "req-1" } }, { status: 503 }),
  );
  await expect(StoryPage(props("kiem-dao"))).rejects.toThrow(
    "story kiem-dao: the API answered 503 server.not_ready, request req-1",
  );
  fetchMock.mockRejectedValue(new TypeError("connection refused"));
  await expect(StoryPage(props("kiem-dao"))).rejects.toThrow(
    "story kiem-dao: the API answered 0 network.unavailable, request unknown",
  );
});

it("keeps the 404 page of a malformed slug for 60 s, like any other 404 page", async () => {
  await expect(StoryPage(props("Kiem-Dao"))).rejects.toThrow("NEXT_NOT_FOUND");
  expect(cached.mock.calls).toEqual([[{ tags: ["latest"], revalidate: 60 }]]);
});

it("has no metadata for a missing story", async () => {
  fetchMock.mockResolvedValue(Response.json({}, { status: 404 }));
  await expect(generateMetadata(props("khong-co"))).rejects.toThrow("NEXT_NOT_FOUND");
});

it("says that the story was not found and links to the home page", () => {
  expect(notFoundMetadata.title).toBe("Không tìm thấy truyện — Tiểu Thuyết Vô Cực");
  expect(renderToStaticMarkup(<StoryNotFound />)).toBe(
    "<main><h1>Không tìm thấy truyện</h1><p>Truyện này không tồn tại hoặc chưa được đăng.</p>" +
      '<a href="/">Về trang chủ</a></main>',
  );
});

it("offers to load the page again after an error", () => {
  const reload = vi.fn();
  vi.stubGlobal("location", { reload });
  const { container } = render(<StoryError />);
  expect(container.innerHTML).toBe(
    "<main><h1>Đã có lỗi xảy ra</h1><p>Hiện chưa tải được truyện này. Vui lòng thử lại sau ít phút.</p>" +
      '<button type="button">Thử lại</button></main>',
  );
  expect(reload).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "Thử lại" }));
  expect(reload).toHaveBeenCalledOnce();
});
