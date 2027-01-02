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

import ChapterError from "../../app/(reader)/truyen/[story]/[chapter]/error";
import ChapterNotFound, {
  metadata as notFoundMetadata,
} from "../../app/(reader)/truyen/[story]/[chapter]/not-found";
import ChapterPage, { generateMetadata } from "../../app/(reader)/truyen/[story]/[chapter]/page";

const HOSTILE = `</a><script>alert(1)</script>"'&`;
const ESCAPED = "&lt;/a&gt;&lt;script&gt;alert(1)&lt;/script&gt;&quot;&#x27;&amp;";
const CHAPTER = {
  id: "0190b5a0-0000-7000-8000-00000000000a",
  storyId: "0190b5a0-0000-7000-8000-00000000000b",
  storySlug: "javascript:alert(1)",
  storyTitle: `S${HOSTILE}`,
  number: 5,
  title: `C${HOSTILE}`,
  publishedAt: "2026-12-20T10:00:00Z",
  wordCount: 3,
  content: { version: 1, blocks: [{ id: "p1", type: "paragraph", text: `P${HOSTILE}`, marks: [] }] },
  prev: 3 as number | null,
  next: 6 as number | null,
};

const fetchMock = vi.fn();
const props = (chapter: string, story = "kiem-dao") => ({ params: Promise.resolve({ story, chapter }) });
const html = async () => renderToStaticMarkup(await ChapterPage(props("chuong-5")));

beforeEach(() => {
  vi.stubGlobal("fetch", fetchMock);
  vi.stubEnv("VOCUC_INTERNAL_API_URL", "http://api.test/api/v1");
  vi.spyOn(console, "log").mockImplementation(() => {});
});

afterEach(() => {
  fetchMock.mockReset();
  cached.mockReset();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  vi.unstubAllEnvs();
});

it("renders hostile text as text and builds links from the requested slug", async () => {
  fetchMock.mockResolvedValue(Response.json(CHAPTER));
  // UI-04 puts bars, signals and slots around the chapter, so the page is checked in parts.
  const page = await html();
  expect(page).toMatch(/^<main[ >]/);
  expect(page.match(/<h1[^>]*>.*?<\/h1>/g)?.map((h1) => h1.replace(/^<h1[^>]*>/, ""))).toEqual([`C${ESCAPED}</h1>`]);
  expect(page).toContain(`<p id="p-p1" data-pid="p1">P${ESCAPED}</p>`);
  expect(page).toContain(`S${ESCAPED}`);
  expect(page).not.toMatch(/<script|javascript:/);
  const links = new Set([...page.matchAll(/href="([^"]*)"/g)].map(([, href]) => href));
  expect([...links].filter((href) => !href.startsWith("#")).sort()).toEqual([
    "/truyen/kiem-dao",
    "/truyen/kiem-dao/chuong-3",
    "/truyen/kiem-dao/chuong-6",
  ]);
});

it("has no empty navigation when a story has one chapter", async () => {
  fetchMock.mockResolvedValue(Response.json({ ...CHAPTER, prev: null, next: null }));
  const page = await html();
  expect(page).not.toContain("/chuong-");
  const navigations = page.match(/<nav[\s>].*?<\/nav>/g) ?? [];
  expect(navigations.filter((nav) => !nav.includes("<a "))).toEqual([]);
});

it("sends nothing about the reader to the API", async () => {
  fetchMock.mockResolvedValue(Response.json(CHAPTER));
  await html();
  const [, init] = fetchMock.mock.calls[0] as [string, RequestInit & { next: unknown }];
  expect(init.headers).toBeUndefined();
  expect(init.credentials).toBe("omit");
  expect(init.next).toEqual({ tags: [] });
});

it("names the API failure for the server log", async () => {
  fetchMock.mockResolvedValue(
    Response.json({ error: { code: "server.not_ready", message: "x", requestId: "req-1" } }, { status: 503 }),
  );
  await expect(ChapterPage(props("chuong-5"))).rejects.toThrow(
    "chapter kiem-dao/5: the API answered 503 server.not_ready, request req-1",
  );
  fetchMock.mockRejectedValue(new TypeError("connection refused"));
  await expect(ChapterPage(props("chuong-5"))).rejects.toThrow(
    "chapter kiem-dao/5: the API answered 0 network.unavailable, request unknown",
  );
});

it("accepts one address for each chapter, and keeps any other 404 page for 60 s", async () => {
  const bad = ["chuong-0", "chuong-05", "chuong-100001", "chuong-999999", "chuong-1000000", "chuong-٥", "Chuong-5"];
  const slugs = ["", "Kiem-Dao", "kiem_dao", "a/b", "kiem-dao\n", "a".repeat(81)];
  for (const p of [...bad.map((s) => props(s)), ...slugs.map((slug) => props("chuong-5", slug))]) {
    cached.mockReset();
    await expect(ChapterPage(p), JSON.stringify(await p.params)).rejects.toThrow("NEXT_NOT_FOUND");
    expect(cached.mock.calls).toEqual([[{ tags: ["latest"], revalidate: 60 }]]);
  }
  expect(fetchMock).not.toHaveBeenCalled();
  fetchMock.mockImplementation(async () => Response.json(CHAPTER));
  for (const good of ["chuong-9", "chuong-99999", "chuong-100000"]) await ChapterPage(props(good));
  await ChapterPage(props("chuong-5", "a".repeat(80)));
  expect(fetchMock).toHaveBeenCalledTimes(4);
});

it("has no metadata for a missing chapter", async () => {
  fetchMock.mockResolvedValue(Response.json({}, { status: 404 }));
  await expect(generateMetadata(props("chuong-9"))).rejects.toThrow("NEXT_NOT_FOUND");
});

it("says that the chapter was not found and links to the home page", () => {
  expect(notFoundMetadata.title).toBe("Không tìm thấy chương — Tiểu Thuyết Vô Cực");
  expect(renderToStaticMarkup(<ChapterNotFound />)).toBe(
    "<main><h1>Không tìm thấy chương</h1><p>Chương này không tồn tại hoặc chưa được đăng.</p>" +
      '<a href="/">Về trang chủ</a></main>',
  );
});

it("offers to load the page again after an error", () => {
  const reload = vi.fn();
  vi.stubGlobal("location", { reload });
  const { container } = render(<ChapterError />);
  expect(container.innerHTML).toBe(
    "<main><h1>Đã có lỗi xảy ra</h1><p>Hiện chưa tải được chương này. Vui lòng thử lại sau ít phút.</p>" +
      '<button type="button">Thử lại</button></main>',
  );
  expect(reload).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "Thử lại" }));
  expect(reload).toHaveBeenCalledOnce();
});
