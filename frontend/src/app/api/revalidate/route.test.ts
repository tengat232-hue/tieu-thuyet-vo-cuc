import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const revalidateTag = vi.hoisted(() => vi.fn());
vi.mock("next/cache", () => ({ revalidateTag }));

import { GET, OPTIONS, POST } from "./route";

const SECRET = "route-test-secret";
const LIMIT = 8 * 1024;

function post(body: BodyInit | null, authorization = `Bearer ${SECRET}`): Request {
  return new Request("http://127.0.0.1/api/revalidate", {
    method: "POST",
    headers: { authorization },
    body,
    duplex: "half",
  } as RequestInit);
}

/** A valid body of exactly `bytes` bytes. */
const bodyOf = (bytes: number) => '{"tags":["home"]}'.padEnd(bytes, " ");

const info = vi.fn();

beforeEach(() => {
  vi.stubEnv("REVALIDATE_SECRET", SECRET);
  vi.spyOn(console, "info").mockImplementation(info);
  info.mockClear();
  revalidateTag.mockClear();
});

afterEach(() => {
  vi.unstubAllEnvs();
  vi.restoreAllMocks();
});

async function expectInvalid(req: Request) {
  const res = await POST(req);
  expect(res.status).toBe(422);
  expect(await res.json()).toEqual({ error: "invalid_tags", bad: [] });
  expect(revalidateTag).not.toHaveBeenCalled();
  expect(info).not.toHaveBeenCalled();
}

describe("the secret", () => {
  it.each(["", SECRET, `Basic ${SECRET}`, `Bearer ${SECRET}x`, `Bearer ${SECRET.slice(1)}`, "Bearer", "Bearer undefined"])(
    "refuses the header %j",
    async (header) => {
      const res = await POST(post(bodyOf(20), header));
      expect(res.status).toBe(401);
      expect(revalidateTag).not.toHaveBeenCalled();
    },
  );

  it("is off when the secret is empty, whatever the header says", async () => {
    vi.stubEnv("REVALIDATE_SECRET", "");
    for (const header of ["Bearer ", "Bearer", ""]) {
      expect((await POST(post(bodyOf(20), header))).status).toBe(503);
    }
  });

  it("is checked before the body is read", async () => {
    const wrong = post(bodyOf(20), "Bearer wrong");
    expect((await POST(wrong)).status).toBe(401);
    expect(wrong.bodyUsed).toBe(false);
    vi.stubEnv("REVALIDATE_SECRET", "");
    const disabled = post(bodyOf(20));
    expect((await POST(disabled)).status).toBe(503);
    expect(disabled.bodyUsed).toBe(false);
  });
});

describe("the body", () => {
  it("may have 8 KB and not one byte more", async () => {
    expect((await POST(post(bodyOf(LIMIT)))).status).toBe(200);
    revalidateTag.mockClear();
    info.mockClear();
    await expectInvalid(post(bodyOf(LIMIT + 1)));
  });

  it("is not read further than the limit", async () => {
    let sent = 0;
    const cancel = vi.fn();
    const endless = new ReadableStream<Uint8Array>({
      pull(controller) {
        sent += 1024;
        controller.enqueue(new Uint8Array(1024).fill(32));
      },
      cancel,
    });
    await expectInvalid(post(endless));
    expect(sent).toBeLessThan(2 * LIMIT);
    expect(cancel).toHaveBeenCalledOnce();
  });

  it("may arrive in pieces, also in the middle of a character", async () => {
    const bytes = new TextEncoder().encode('{"note":"Vô Cực","tags":["home"]}');
    const pieces = new ReadableStream<Uint8Array>({
      start(controller) {
        for (const byte of bytes) controller.enqueue(Uint8Array.of(byte));
        controller.close();
      },
    });
    expect((await POST(post(pieces))).status).toBe(200);
    expect(revalidateTag.mock.calls).toEqual([["home", { expire: 0 }]]);
  });

  it.each(["", "{", "null", "5", "[]", '"home"', "{}", '{"tags":"home"}', '{"tags":{"length":1}}'])(
    "refuses %j",
    async (text) => expectInvalid(post(text)),
  );

  it("may be missing or break off", async () => {
    await expectInvalid(post(null));
    const broken = new ReadableStream({
      pull(controller) {
        controller.error(new Error("connection lost"));
      },
    });
    await expectInvalid(post(broken));
  });
});

describe("the answer", () => {
  it("logs only the number of tags and the time", async () => {
    vi.spyOn(performance, "now").mockReturnValueOnce(5_000).mockReturnValueOnce(5_012.4);
    await POST(post('{"tags":["home","latest"]}'));
    expect(info.mock.calls).toEqual([["revalidate: 2 tags in 12ms"]]);
  });

  it("is never stored, whatever the status", async () => {
    const answers = [await POST(post(bodyOf(20))), await POST(post("{}")), await POST(post("{}", "")), GET()];
    expect(answers.map((res) => [res.status, res.headers.get("cache-control")])).toEqual(
      [200, 422, 401, 405].map((status) => [status, "no-store"]),
    );
  });

  it("names the only method", async () => {
    for (const res of [GET(), OPTIONS()]) {
      expect(res.status).toBe(405);
      expect(res.headers.get("allow")).toBe("POST");
      expect(await res.json()).toEqual({ error: "method_not_allowed" });
    }
  });
});
