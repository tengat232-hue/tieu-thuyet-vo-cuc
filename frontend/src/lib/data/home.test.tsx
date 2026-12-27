import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

const cached = vi.hoisted(() => vi.fn());
vi.mock("next/cache", () => ({
  unstable_cache: (fn: () => Promise<unknown>, _key: string[], opts: unknown) => {
    cached(opts);
    return fn;
  },
}));

import Home from "../../app/page";
import { getNewestStories } from "./home";

const STORY = {
  id: "0190b5a0-0000-7000-8000-000000000001",
  slug: "kiem-dao",
  title: "Kiếm Đạo",
  author: { userId: "0190b5a0-0000-7000-8000-000000000002", penName: "Mộng Sinh" },
  progress: "ongoing",
  publishedChapterCount: 12, reads: 0, ratingAverage: null, ratingCount: 0,
  lastChapterAt: "2026-12-20T10:00:00Z",
};
const NOTICE = "Danh sách truyện tạm thời chưa tải được. Vui lòng thử lại sau ít phút.";

const fetchMock = vi.fn();
const log = vi.fn();

beforeEach(() => {
  vi.stubGlobal("fetch", fetchMock);
  vi.stubEnv("VOCUC_INTERNAL_API_URL", "http://api.test/api/v1");
  vi.spyOn(console, "error").mockImplementation(log);
});

afterEach(() => {
  for (const mock of [fetchMock, cached, log]) mock.mockReset();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  vi.unstubAllEnvs();
});

it("gives the list and logs nothing", async () => {
  fetchMock.mockResolvedValue(Response.json({ items: [STORY] }));
  expect(await getNewestStories()).toEqual([STORY]);
  expect(log).not.toHaveBeenCalled();
});

it("names each link after its story and keeps the pen name and the count apart", async () => {
  fetchMock.mockResolvedValue(Response.json({ items: [STORY] }));
  const doc = new DOMParser().parseFromString(renderToStaticMarkup(await Home()), "text/html");
  expect(doc.querySelector("li a")?.textContent).toBe("Kiếm Đạo");
  expect(doc.querySelector("li p")?.textContent).toBe("Mộng Sinh 12 chương");
});

it("sends nothing about the reader to the API", async () => {
  fetchMock.mockResolvedValue(Response.json({ items: [] }));
  await getNewestStories();
  const [, init] = fetchMock.mock.calls[0] as [string, RequestInit & { next: unknown }];
  expect(init.headers).toBeUndefined();
  expect(init.credentials).toBe("omit");
  expect(init.next).toEqual({ tags: [] });
});

it.each<[string, () => void, string]>([
  [
    "an error with a request id",
    () => {
      const error = { code: "server.not_ready", message: "x", requestId: "req-1" };
      fetchMock.mockResolvedValue(Response.json({ error }, { status: 503 }));
    },
    "home: the API answered 503 server.not_ready, request req-1",
  ],
  [
    "no connection",
    () => fetchMock.mockRejectedValue(new TypeError("connection refused")),
    "home: the API answered 0 network.unavailable, request unknown",
  ],
  [
    "no API address",
    () => vi.stubEnv("VOCUC_INTERNAL_API_URL", ""),
    "home: Error: VOCUC_INTERNAL_API_URL is not set",
  ],
  ["a 200 without a body", () => fetchMock.mockResolvedValue(new Response("")), "home: the API sent no list"],
  ["a 200 without a list", () => fetchMock.mockResolvedValue(Response.json({})), "home: the API sent no list"],
])("names the reason in the server log only: %s", async (_name, fail, reason) => {
  fail();
  const html = renderToStaticMarkup(await Home());
  expect(html).toContain(NOTICE);
  expect(html).not.toContain("<li");
  expect(html).not.toContain(reason.replace("home: ", ""));
  expect(log.mock.calls).toEqual([[reason]]);
  expect(cached.mock.calls).toEqual([[{ tags: ["home", "latest"], revalidate: 10 }]]);
});
