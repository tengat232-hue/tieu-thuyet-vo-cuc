import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { codesOutsideRegistry, errorMessages } from "../../i18n/vi";
import { browserApi } from "./browser";
import { errorText } from "./errors";
import { apiPath } from "./request";
import { serverApi } from "./server";

const json = (body: unknown, status = 200) => new Response(JSON.stringify(body), { status });
const fetchMock = vi.fn<typeof fetch>();
const story = () => browserApi.get("/api/v1/stories/{slug}", { slug: "demo" });

beforeEach(() => {
  fetchMock.mockReset();
  vi.stubGlobal("fetch", fetchMock);
  vi.stubEnv("VOCUC_INTERNAL_API_URL", "http://api:8080/api/v1");
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.unstubAllEnvs();
});

describe("apiPath", () => {
  it("adds the prefix only when it is missing", () => {
    expect(apiPath("/reads")).toBe("/api/v1/reads");
    expect(apiPath("/api/v1/reads")).toBe("/api/v1/reads");
    expect(apiPath("/api/v10/reads")).toBe("/api/v1/api/v10/reads");
  });

  it("fills and encodes every parameter", () => {
    const path = "/api/v1/stories/{slug}/chapters/{number}";
    expect(apiPath(path, { slug: "a?b/$&", number: 12 })).toBe("/api/v1/stories/a%3Fb%2F%24%26/chapters/12");
    expect(apiPath(path, { slug: "{number}", number: 12 })).toBe("/api/v1/stories/%7Bnumber%7D/chapters/12");
  });
});

describe("serverApi", () => {
  const chapter = () =>
    serverApi.get("/api/v1/stories/{slug}/chapters/{number}", { slug: "demo", number: 7 }, { tags: ["latest"] });

  it.each([
    "http://api:8080",
    "http://api:8080/",
    "http://api:8080/api/v1",
    "http://api:8080/api/v1/",
    "http://api:8080/api/v1//",
  ])("accepts the base URL %s", async (base) => {
    vi.stubEnv("VOCUC_INTERNAL_API_URL", base);
    fetchMock.mockResolvedValueOnce(json({ wordCount: 9 }));
    const res = await chapter();
    expect(fetchMock.mock.calls[0][0]).toBe("http://api:8080/api/v1/stories/demo/chapters/7");
    expect(fetchMock.mock.calls[0][1]).toHaveProperty("next", { tags: ["latest"] });
    const words: number | undefined = res.ok ? res.data.wordCount : undefined;
    expect(words).toBe(9);
  });

  it("reports a missing base URL instead of calling a wrong address", async () => {
    vi.stubEnv("VOCUC_INTERNAL_API_URL", "");
    await expect(chapter()).rejects.toThrow("VOCUC_INTERNAL_API_URL is not set");
    expect(fetchMock).not.toHaveBeenCalled();
  });

  it("leaves no timer behind after an answer or a failure", async () => {
    vi.useFakeTimers();
    fetchMock.mockResolvedValueOnce(json({})).mockRejectedValueOnce(new TypeError("fetch failed"));
    await chapter();
    await chapter();
    expect(vi.getTimerCount()).toBe(0);
  });

  it("the timeout also covers a body that stalls", async () => {
    vi.useFakeTimers();
    fetchMock.mockImplementationOnce(async (_url, init) => {
      const body = new ReadableStream({
        start: (stream) => init?.signal?.addEventListener("abort", () => stream.error(new Error("aborted"))),
      });
      return new Response(body);
    });
    const pending = chapter();
    await vi.advanceTimersByTimeAsync(5_000);
    expect(await pending).toMatchObject({ ok: false, error: { code: "network.unavailable", status: 0 } });
  });
});

describe.each([
  ["serverApi", "http://api:8080"],
  ["browserApi", ""],
] as const)("path parameters of %s", (client, origin) => {
  const chapterOf = (slug: string) => {
    const path = "/api/v1/stories/{slug}/chapters/{number}";
    const params = { slug, number: 5 };
    return client === "serverApi" ? serverApi.get(path, params, { tags: ["home"] }) : browserApi.get(path, params);
  };

  it.each(["", ".", ".."])("%j is not found, without a request", async (slug) => {
    expect(await chapterOf(slug)).toEqual({
      ok: false,
      error: {
        code: "server.not_found",
        message: errorMessages["server.not_found"],
        requestId: undefined,
        status: 404,
      },
    });
    expect(fetchMock).not.toHaveBeenCalled();
  });

  it.each(["...", "a..b"])("%j is sent unchanged", async (slug) => {
    fetchMock.mockResolvedValueOnce(json({}));
    expect((await chapterOf(slug)).ok).toBe(true);
    const url = String(fetchMock.mock.calls[0][0]);
    expect(url).toBe(`${origin}/api/v1/stories/${slug}/chapters/5`);
    expect(new URL(url, "http://site").pathname).toBe(`/api/v1/stories/${slug}/chapters/5`);
  });
});

describe("responses", () => {
  it("a 2xx body that is not JSON is an error, an empty or null one is not", async () => {
    fetchMock
      .mockResolvedValueOnce(new Response("<html>"))
      .mockResolvedValueOnce(new Response(null, { status: 204 }))
      .mockResolvedValueOnce(json(null));
    expect(await story()).toEqual({
      ok: false,
      error: { code: "internal.error", message: errorMessages["internal.error"], requestId: undefined, status: 200 },
    });
    expect(await story()).toEqual({ ok: true, data: undefined });
    expect(await story()).toEqual({ ok: true, data: null });
  });

  it.each([null, "text", { error: null }, { error: "text" }, { error: { code: 42 } }])(
    "an error body without a usable code (%j) becomes internal.error",
    async (body) => {
      fetchMock.mockResolvedValueOnce(json(body, 500));
      expect(await story()).toMatchObject({ ok: false, error: { code: "internal.error", status: 500 } });
    },
  );

  it("an empty error body is still an error", async () => {
    fetchMock.mockResolvedValueOnce(new Response("", { status: 503 }));
    expect(await story()).toMatchObject({ ok: false, error: { code: "internal.error", status: 503 } });
  });
});

describe("browserApi", () => {
  it("posts JSON", async () => {
    fetchMock.mockResolvedValueOnce(json({ id: 1 }, 201));
    expect(await browserApi.post("/reads", { ms: 5 })).toEqual({ ok: true, data: { id: 1 } });
    expect(fetchMock).toHaveBeenCalledWith("/api/v1/reads", {
      method: "POST",
      credentials: "same-origin",
      headers: { "content-type": "application/json" },
      body: '{"ms":5}',
    });
  });
});

describe("error texts", () => {
  it("does not mistake an inherited property for a text", () => {
    expect(errorText("constructor", "r1")).toBe("Đã có lỗi xảy ra. Mã yêu cầu: r1");
  });

  // `pnpm check:contracts` compares both lists with the codes the backend really declares.
  it("codesOutsideRegistry names each code once, and every code has a text", () => {
    expect(new Set(codesOutsideRegistry).size).toBe(codesOutsideRegistry.length);
    expect(Object.keys(errorMessages)).toEqual(expect.arrayContaining([...codesOutsideRegistry]));
    for (const [code, text] of Object.entries(errorMessages)) expect(text, code).toMatch(/\p{L}+.*\.$/u);
  });
});
