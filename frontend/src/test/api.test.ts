import { afterEach, describe, expect, it } from "vitest";
import { fakeApi, fakeError, noContent, type FakeApi } from "./api";

describe("fakeApi", () => {
  let api: FakeApi | undefined;
  afterEach(() => {
    try {
      api?.stop();
    } catch {
      // The unplanned-request test asserts the throw itself.
    }
    api = undefined;
  });

  it("answers 204 only through noContent and records the body", async () => {
    api = fakeApi({ "POST /api/v1/reads": noContent });
    const response = await fetch("/api/v1/reads", {
      method: "POST",
      body: JSON.stringify({ chapterId: "abc" }),
    });
    expect(response.status).toBe(204);
    expect(api.calls).toEqual([
      { route: "POST /api/v1/reads", params: {}, body: { chapterId: "abc" } },
    ]);
  });

  it("decodes path parameters and serves errors in the envelope", async () => {
    api = fakeApi({
      "GET /api/v1/stories/{slug}": ({ slug }) => fakeError(404, `missing:${slug}`),
    });
    const response = await fetch(`/api/v1/stories/${encodeURIComponent("kiếm hiệp")}`);
    expect(response.status).toBe(404);
    expect(await response.json()).toMatchObject({ error: { code: "missing:kiếm hiệp" } });
    expect(api.calls[0].params).toEqual({ slug: "kiếm hiệp" });
  });

  it("stop throws naming an unplanned request and restores fetch", async () => {
    const before = globalThis.fetch;
    api = fakeApi({});
    await fetch("/api/v1/stories", { method: "GET" });
    expect(() => api?.stop()).toThrow("GET /api/v1/stories");
    expect(globalThis.fetch).toBe(before);
    api = undefined;
  });
});
