import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { constantTimeEqual, validateTags } from "../../../lib/revalidate/validate";

const revalidateTagMock = vi.fn();

vi.mock("next/cache", () => ({
  revalidateTag: (...args: unknown[]) => revalidateTagMock(...args),
}));

import { GET, POST, dynamic } from "./route";

const SECRET = "super-secret-revalidate-token-value";
const UUID1 = "01940000-0000-7000-8000-000000000001";

function postReq(body: unknown, auth?: string): Request {
  const headers = new Headers({ "content-type": "application/json" });
  if (auth !== undefined) {
    headers.set("authorization", auth);
  }
  return new Request("http://localhost:3000/api/revalidate", {
    method: "POST",
    headers,
    body: JSON.stringify(body),
  });
}

describe("revalidate", () => {
  const originalSecret = process.env.REVALIDATE_SECRET;

  beforeEach(() => {
    process.env.REVALIDATE_SECRET = SECRET;
    revalidateTagMock.mockClear();
  });

  afterEach(() => {
    if (originalSecret === undefined) {
      delete process.env.REVALIDATE_SECRET;
    } else {
      process.env.REVALIDATE_SECRET = originalSecret;
    }
  });

  it("ok_calls_each_tag", async () => {
    expect(dynamic).toBe("force-dynamic");
    const logSpy = vi.spyOn(console, "info").mockImplementation(() => {});
    try {
      const tags = [
        `chapter:${UUID1}`,
        `story-chapters:${UUID1}`,
        `story:${UUID1}`,
        "home",
        "latest",
        "announcement",
        "rankings:hot",
        `genre:${UUID1}`,
        `tag:${UUID1}`,
      ];
      const res = await POST(postReq({ tags }, `Bearer ${SECRET}`));
      expect(res.status).toBe(200);
      expect(await res.json()).toEqual({ revalidated: tags.length });
      expect(revalidateTagMock).toHaveBeenCalledTimes(tags.length);
      for (const tag of tags) {
        expect(revalidateTagMock).toHaveBeenCalledWith(tag, { expire: 0 });
      }
      const logged = logSpy.mock.calls.flat().join(" ");
      expect(logged).not.toContain(SECRET);
      expect(logged).toContain(String(tags.length));
      const msMatch = /(\d+)ms/.exec(logged);
      expect(msMatch).not.toBeNull();
      expect(Number(msMatch?.[1] ?? 9999)).toBeLessThan(1000);

      // Boundary counts: 1 tag and 50 tags are both accepted.
      revalidateTagMock.mockClear();
      const oneRes = await POST(postReq({ tags: ["home"] }, `Bearer ${SECRET}`));
      expect(oneRes.status).toBe(200);
      expect(await oneRes.json()).toEqual({ revalidated: 1 });
      const fifty = Array.from({ length: 50 }, () => "latest");
      const fiftyRes = await POST(postReq({ tags: fifty }, `Bearer ${SECRET}`));
      expect(fiftyRes.status).toBe(200);
      expect(await fiftyRes.json()).toEqual({ revalidated: 50 });
    } finally {
      logSpy.mockRestore();
    }
  });

  it("wrong_secret_401", async () => {
    const res = await POST(postReq({ tags: ["home"] }, "Bearer wrong-secret"));
    expect(res.status).toBe(401);
    expect(await res.json()).toEqual({ error: "unauthorized" });
    expect(revalidateTagMock).not.toHaveBeenCalled();
  });

  it("missing_header_401", async () => {
    const res = await POST(postReq({ tags: ["home"] }));
    expect(res.status).toBe(401);
    expect(await res.json()).toEqual({ error: "unauthorized" });
    expect(revalidateTagMock).not.toHaveBeenCalled();
  });

  it("invalid_tag_422", async () => {
    const res = await POST(
      postReq(
        {
          tags: [
            "home",
            "bad:tag",
            "../secret",
            "story:",
            "xhome",
            "homex",
            `story:${UUID1}/evil`,
          ],
        },
        `Bearer ${SECRET}`,
      ),
    );
    expect(res.status).toBe(422);
    const data = (await res.json()) as { error: string; bad: string[] };
    expect(data.error).toBe("invalid_tags");
    expect(data.bad).toEqual([
      "bad:tag",
      "../secret",
      "story:",
      "xhome",
      "homex",
      `story:${UUID1}/evil`,
    ]);
    expect(revalidateTagMock).not.toHaveBeenCalled();
  });

  it("too_many_422", async () => {
    const tags = Array.from({ length: 51 }, (_, i) => (i % 2 === 0 ? "home" : "latest"));
    const res = await POST(postReq({ tags }, `Bearer ${SECRET}`));
    expect(res.status).toBe(422);
    expect(await res.json()).toEqual({ error: "invalid_tags", bad: [] });
    expect(revalidateTagMock).not.toHaveBeenCalled();
  });

  it("empty_422", async () => {
    const res = await POST(postReq({ tags: [] }, `Bearer ${SECRET}`));
    expect(res.status).toBe(422);
    expect(await res.json()).toEqual({ error: "invalid_tags", bad: [] });
    expect(revalidateTagMock).not.toHaveBeenCalled();
  });

  it("disabled_503", async () => {
    delete process.env.REVALIDATE_SECRET;
    const res = await POST(postReq({ tags: ["home"] }, `Bearer ${SECRET}`));
    expect(res.status).toBe(503);
    expect(await res.json()).toEqual({ error: "revalidate.disabled" });
    expect(revalidateTagMock).not.toHaveBeenCalled();
  });

  it("get_405", async () => {
    const res = await GET();
    expect(res.status).toBe(405);
    expect(await res.json()).toEqual({ error: "method_not_allowed" });
  });
});

describe("validate", () => {
  it("constant_time_compare", () => {
    expect(constantTimeEqual("abc", "abc")).toBe(true);
    expect(constantTimeEqual("abc", "abd")).toBe(false);
    expect(constantTimeEqual("abc", "abcd")).toBe(false);
    expect(constantTimeEqual("", "")).toBe(true);
    expect(constantTimeEqual("", "a")).toBe(false);
    expect(validateTags(["home", "rankings:weekly", `story:${UUID1}`])).toEqual({
      ok: true,
      bad: [],
    });
    expect(validateTags(["unknown", 42 as unknown as string])).toEqual({
      ok: false,
      bad: ["unknown", "42"],
    });
    expect(validateTags([{ toString: () => "home" } as unknown as string])).toEqual({
      ok: false,
      bad: ["home"],
    });
  });
});
