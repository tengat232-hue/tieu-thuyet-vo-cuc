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

describe("fakeApi edges", () => {
  it("method mismatch and unknown path are missed; stop twice is safe", async () => {
    const api = fakeApi({ "GET /api/v1/stories": { stories: [] } as never });
    const wrong = await fetch("/api/v1/stories", { method: "POST" });
    expect(wrong.status).toBe(404);
    expect(() => api.stop()).toThrow("POST /api/v1/stories");
    expect(() => api.stop()).not.toThrow();
  });

  it("accepts URL and Request inputs and a plain-text body", async () => {
    const api = fakeApi({
      "POST /api/v1/reads": (_params, body) => {
        expect(body).toBe("không phải json");
        return noContent;
      },
      "GET /api/v1/stories": { stories: [] } as never,
    });
    const posted = await fetch(new Request("http://x.test/api/v1/reads", { method: "POST", body: "không phải json" }));
    expect(posted.status).toBe(204);
    const listed = await fetch(new URL("http://x.test/api/v1/stories"));
    expect(listed.status).toBe(200);
    expect(api.calls.map((call) => call.route)).toEqual(["POST /api/v1/reads", "GET /api/v1/stories"]);
    api.stop();
  });

  it("a value answer and an error answer both serve", async () => {
    const api = fakeApi({
      "GET /api/v1/stories/{slug}": fakeError(422, "catalog.bad_slug"),
    });
    const response = await fetch("/api/v1/stories/ABC");
    expect(response.status).toBe(422);
    expect(await response.json()).toMatchObject({ error: { code: "catalog.bad_slug" } });
    api.stop();
  });
});
