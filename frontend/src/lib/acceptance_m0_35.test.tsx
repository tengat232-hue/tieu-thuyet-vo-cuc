/**
 * Unit acceptance tests for M0-35: the home page with its list of stories.
 * Written by the chief engineer (ADR-048). PROTECTED: a module branch must not change it.
 */
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const cached = vi.hoisted(() => [] as Array<{ tags: string[]; revalidate: number | false }>);

vi.mock("next/cache", () => ({
  unstable_cache: (fn: () => Promise<unknown>, _key: string[], opts: { tags: string[]; revalidate: number | false }) => () => {
    cached.push(opts);
    return fn();
  },
}));

import Home from "../app/page";

const NOTICE = "Danh sách truyện tạm thời chưa tải được. Vui lòng thử lại sau ít phút.";
const EMPTY = "Chưa có truyện nào.";

const fetchMock = vi.fn();

function listed(slug: string, title: string, penName: string, publishedChapterCount: number) {
  const id = "0190b5a0-0000-7000-8000-000000000001";
  return { id, slug, title, author: { userId: id, penName }, progress: "ongoing", publishedChapterCount, reads: 0, ratingAverage: null, ratingCount: 0, lastChapterAt: "2026-12-20T10:00:00Z" };
}

function answer(status: number, body: unknown): void {
  fetchMock.mockImplementation(async () => new Response(JSON.stringify(body), { status }));
}

async function render(): Promise<Document> {
  const html = renderToStaticMarkup(await Home());
  return new DOMParser().parseFromString(html, "text/html");
}

const text = (node: ParentNode | null) => (node as Element | null)?.textContent?.replace(/\s+/g, " ").trim() ?? "";
const storyLinks = (doc: Document) => [...doc.querySelectorAll('a[href^="/truyen/"]')];

function expectBrand(doc: Document): void {
  expect(doc.querySelectorAll("h1")).toHaveLength(1);
  expect(text(doc.querySelector("h1"))).toBe("Tiểu Thuyết Vô Cực");
  expect([...doc.querySelectorAll("h2")].map(text)).toContain("Truyện mới cập nhật");
}

beforeEach(() => {
  cached.length = 0;
  fetchMock.mockReset();
  vi.stubGlobal("fetch", fetchMock);
  vi.stubEnv("VOCUC_INTERNAL_API_URL", "http://api.test/api/v1");
  // The reason of a failure belongs in the server log; it is expected here.
  vi.spyOn(console, "error").mockImplementation(() => {});
  vi.spyOn(console, "warn").mockImplementation(() => {});
});

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  vi.unstubAllEnvs();
});

describe("home-page", () => {
  it("lists_the_stories_in_order", async () => {
    answer(200, { items: [listed("zeta", "Truyện Z", "Bút Z", 3), listed("alpha", "Truyện A", "Bút A", 120)] });
    const doc = await render();
    expectBrand(doc);
    const links = storyLinks(doc);
    expect(links.map((a) => a.getAttribute("href"))).toEqual(["/truyen/zeta", "/truyen/alpha"]);
    expect(links.map(text)).toEqual([expect.stringContaining("Truyện Z"), expect.stringContaining("Truyện A")]);
    const items = [...doc.querySelectorAll("li")].map(text);
    expect(items).toHaveLength(2);
    expect(items[0]).toContain("Bút Z");
    expect(items[0]).toMatch(/(^|\D)3 chương/);
    expect(items[1]).toContain("Bút A");
    expect(items[1]).toMatch(/(^|\D)120 chương/);
    expect(text(doc.body)).not.toContain(NOTICE);
    expect(text(doc.body)).not.toContain(EMPTY);
    expect(text(doc.body)).not.toContain("khung đầu tiên");
  });

  it("texts_stay_plain_text", async () => {
    const hostile = `</a><script>alert(1)</script><b>"'&`;
    answer(200, { items: [listed("an-toan", hostile, hostile, 1)] });
    const doc = await render();
    expect(doc.querySelectorAll("script, li b")).toHaveLength(0);
    expect(text(doc.querySelector("li")).split(hostile)).toHaveLength(3);
  });

  it("cached_60s_with_both_tags", async () => {
    answer(200, { items: [] });
    await render();
    expect(cached.map((c) => ({ ...c, tags: [...c.tags].sort() }))).toEqual([{ tags: ["home", "latest"], revalidate: 60 }]);
    expect(fetchMock).toHaveBeenCalledTimes(1);
    const [url, init] = fetchMock.mock.calls[0] as [string, { next?: { revalidate?: unknown } }];
    expect(String(url)).toBe("http://api.test/api/v1/stories");
    expect(init.next?.revalidate).toBeUndefined();
  });

  it("empty_list_says_so", async () => {
    answer(200, { items: [] });
    const doc = await render();
    expectBrand(doc);
    expect(text(doc.body)).toContain(EMPTY);
    expect(text(doc.body)).not.toContain(NOTICE);
    expect(storyLinks(doc)).toHaveLength(0);
  });

  it("every_failure_still_gives_a_page", async () => {
    const failures: Array<[string, () => void]> = [
      ["404", () => answer(404, { error: { code: "server.not_found", message: "bí mật", requestId: "r" } })],
      ["500", () => answer(500, { error: { code: "internal.error", message: "bí mật", requestId: "r" } })],
      ["503", () => answer(503, { error: { code: "server.not_ready", message: "bí mật", requestId: "r" } })],
      ["no connection", () => fetchMock.mockRejectedValue(new TypeError("bí mật: connection refused"))],
      ["no address", () => vi.stubEnv("VOCUC_INTERNAL_API_URL", "")],
    ];
    for (const [name, fail] of failures) {
      cached.length = 0;
      fail();
      const doc = await render();
      expectBrand(doc);
      expect(text(doc.body), name).toContain(NOTICE);
      expect(text(doc.body), name).not.toContain(EMPTY);
      expect(text(doc.body), name).not.toContain("bí mật");
      expect(cached.map((c) => ({ ...c, tags: [...c.tags].sort() })), name).toEqual([{ tags: ["home", "latest"], revalidate: 10 }]);
    }
  });
});
