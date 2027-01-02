/**
 * Acceptance tests for FE-02: requests, session, wishes and autosave.
 * Written by claude-test-author (ADR-048). PROTECTED: a module branch must not change this file.
 */
import { act, cleanup, render, screen } from "@testing-library/react";
import * as fc from "fast-check";
import fs from "node:fs";
import path from "node:path";
import { useEffect, useState } from "react";
import { renderToString } from "react-dom/server";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const REPO = process.env.VOCUC_REPO_ROOT ?? path.join(process.cwd(), "..");
const STORY_ID = "01940000-0000-7000-8000-000000000001";
const CSRF = "__Host-vc_csrf";
/** The fixed clock of docs/release-1/tests/README.md §2. */
const NOW = new Date("2027-01-15T10:00:00Z");

const ME = {
  id: "01940000-0000-7000-8000-00000000000b",
  handle: "binh",
  displayName: "Bình <b>Đọc</b>",
  bio: "",
  capabilities: ["library.manage", "comment.create"],
  roles: ["reader"],
  mfaEnabled: false,
  verified: true,
};

// ---- A browser's cookies, without the rules for `__Host-` that need https.
let jar = new Map<string, string>();

function installCookies() {
  jar = new Map();
  Object.defineProperty(document, "cookie", {
    configurable: true,
    get: () => [...jar].map(([name, value]) => `${name}=${value}`).join("; "),
    set: (line: string) => {
      const [pair, ...attributes] = line.split(";").map((part) => part.trim());
      const at = pair.indexOf("=");
      const gone = attributes.some((attribute) => {
        const [key, value = ""] = attribute.split("=");
        if (/^max-age$/i.test(key)) return Number(value) <= 0;
        return /^expires$/i.test(key) && Date.parse(value) <= Date.now();
      });
      if (gone) jar.delete(pair.slice(0, at));
      else jar.set(pair.slice(0, at), pair.slice(at + 1));
    },
  });
}

// ---- A server that sees everything a request carries.
type Seen = { route: string; query: string; headers: Headers; body: unknown; keepalive: boolean };
type Answer = (seen: Seen) => Response | Promise<Response>;
let seen: Seen[] = [];
let unplanned: string[] = [];
let routes: Record<string, Answer> = {};

const json = (body: unknown, status = 200, headers: Record<string, string> = {}) =>
  new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json", ...headers } });
const refuse = (status: number, code: string, extra: object = {}, headers: Record<string, string> = {}) =>
  json({ error: { code, message: code, requestId: "req-1", ...extra } }, status, headers);
const empty = () => new Response(null, { status: 204 });
const count = (route: string) => seen.filter((call) => call.route === route).length;

function installServer() {
  seen = [];
  unplanned = [];
  routes = {};
  vi.stubGlobal("fetch", async (input: RequestInfo | URL, init: RequestInit = {}) => {
    const url = new URL(String(input instanceof Request ? input.url : input), "http://localhost:3000");
    const route = `${(init.method ?? "GET").toUpperCase()} ${url.pathname}`;
    const text = typeof init.body === "string" ? init.body : undefined;
    const call = {
      route,
      query: url.search,
      headers: new Headers(init.headers),
      body: text === undefined ? init.body : (JSON.parse(text) as unknown),
      keepalive: init.keepalive ?? false,
    };
    seen.push(call);
    const answer = routes[route];
    if (answer) return answer(call);
    unplanned.push(route);
    return refuse(404, "server.not_found");
  });
}

let visibility: DocumentVisibilityState = "visible";
async function show(next: DocumentVisibilityState) {
  visibility = next;
  await act(async () => {
    document.dispatchEvent(new Event("visibilitychange"));
    await vi.advanceTimersByTimeAsync(0);
  });
}
const pass = (ms: number) => act(async () => void (await vi.advanceTimersByTimeAsync(ms)));

beforeEach(() => {
  vi.resetModules(); // each test is a new tab
  installCookies();
  installServer();
  visibility = "visible";
  Object.defineProperty(document, "visibilityState", { configurable: true, get: () => visibility });
  Object.defineProperty(document, "hidden", { configurable: true, get: () => visibility === "hidden" });
  vi.useFakeTimers({ now: NOW });
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.unstubAllEnvs();
  for (const name of ["cookie", "visibilityState", "hidden"]) Reflect.deleteProperty(document, name);
  localStorage.clear();
  sessionStorage.clear();
  expect(unplanned, "requests that nobody planned").toEqual([]);
});

/** Small repeatable random numbers (mulberry32). */
function random(seed: number) {
  let a = seed;
  return () => {
    a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

describe("api", () => {
  it("fields_details_retry_after", async () => {
    vi.stubEnv("VOCUC_INTERNAL_API_URL", "http://localhost:3000");
    const { browserApi } = await import("./lib/api/browser");
    const { serverApi } = await import("./lib/api/server");
    const { ApiFailure, fieldText, unwrap } = await import("./lib/api/errors");
    const { fakeApi, fakeError } = await import("./test/api");
    const route = "/api/v1/stories/{slug}" as const;
    const clients = {
      browser: () => browserApi.get(route, { slug: "demo" }),
      server: () => serverApi.get(route, { slug: "demo" }, { tags: [] }),
    };
    const details = { current: { title: "Kiếm Tôn", chapters: [1, 2] } };
    for (const [name, get] of Object.entries(clients)) {
      const answer = async (response: Response) => {
        routes["GET /api/v1/stories/demo"] = () => response;
        const result = await get();
        if (result.ok) throw new Error(`${name}: the error was taken for a success`);
        return result.error;
      };
      const fields = { title: "too_short", "3.title": "required", a: 3, b: null, c: { d: "x" }, e: ["x"] };
      expect(await answer(refuse(422, "request.invalid", { fields })), name).toMatchObject({
        status: 422,
        code: "request.invalid",
        requestId: "req-1",
        fields: { title: "too_short", "3.title": "required" },
      });
      expect(Object.keys((await answer(refuse(422, "x.y", { fields }))).fields ?? {}).sort()).toEqual(["3.title", "title"]);
      for (const none of [["required"], "required", null, 7, {}, { a: 1 }]) {
        expect((await answer(refuse(422, "x.y", { fields: none }))).fields, JSON.stringify(none)).toBeUndefined();
      }
      expect((await answer(refuse(412, "request.version_conflict", { details }))).details, name).toEqual(details);
      expect((await answer(refuse(412, "request.version_conflict"))).details, name).toBeUndefined();
      for (const [header, want] of [["7", 7], ["0", 0], ["3600", 3600], ["1.5", undefined], ["-1", undefined], ["soon", undefined], ["Fri, 15 Jan 2027 10:00:07 GMT", undefined]] as const) {
        const error = await answer(refuse(429, "request.rate_limited", {}, { "retry-after": header }));
        expect(error.retryAfter, `${name}: Retry-After ${header}`).toBe(want);
      }
      expect((await answer(refuse(429, "request.rate_limited"))).retryAfter, name).toBeUndefined();

      // The fake API sends the same things.
      const fake = fakeApi({
        "GET /api/v1/stories/{slug}": fakeError(412, "request.version_conflict", { fields: { title: "duplicate" }, details, retryAfter: 9 }),
      });
      const result = await get();
      fake.stop();
      expect(!result.ok && result.error, name).toMatchObject({ status: 412, fields: { title: "duplicate" }, details, retryAfter: 9 });
    }

    // For code that wants an exception (useWish, useAutosave, TanStack Query).
    expect(unwrap({ ok: true, data: 5 })).toBe(5);
    const error = { code: "server.busy", message: "Hệ thống đang bận.", status: 503 };
    let thrown: unknown;
    try {
      unwrap({ ok: false, error });
    } catch (caught) {
      thrown = caught;
    }
    expect(thrown).toBeInstanceOf(ApiFailure);
    expect(thrown).toBeInstanceOf(Error);
    expect(thrown).toMatchObject({ error, message: error.message });

    // Every reason of API §1 has a text of its own.
    const line = /Reasons: (.+?)\. A place/.exec(fs.readFileSync(path.join(REPO, "docs/API.md"), "utf8"));
    const reasons = [...(line?.[1] ?? "").matchAll(/`([a-z_]+)`/g)].map((match) => match[1]);
    expect(reasons).toEqual(expect.arrayContaining(["required", "too_short", "duplicate", "invalid"]));
    const unknown = "Giá trị chưa đúng";
    const texts = reasons.filter((reason) => reason !== "invalid").map(fieldText);
    expect(new Set([...texts, unknown]).size, texts.join(" | ")).toBe(reasons.length);
    for (const text of texts) expect(text).toMatch(/^\p{Lu}[^_]+$/u);
    for (const reason of ["", "khac", "constructor", "__proto__", "toString"]) expect(fieldText(reason), reason).toBe(unknown);
  });

  it("csrf_once_per_tab_and_once_after_a_refusal", async () => {
    const { browserApi } = await import("./lib/api/browser");
    const rate = (id = STORY_ID) => browserApi.put("/api/v1/stories/{id}/rating", { score: 4 }, { params: { id } });
    const url = `PUT /api/v1/stories/${STORY_ID}/rating`;
    const tokens = () => seen.filter((call) => call.route === url).map((call) => call.headers.get("x-csrf-token"));
    let round = 0;

    // The token cannot be fetched: nothing is sent, and the next wish asks again.
    routes["GET /api/v1/auth/csrf"] = () => refuse(503, "server.busy");
    routes[url] = empty;
    expect(await rate()).toMatchObject({ ok: false, error: { status: 503, code: "server.busy" } });
    expect(count(url)).toBe(0);

    routes["GET /api/v1/auth/csrf"] = () => {
      round += 1;
      jar.set(CSRF, `token-${round}`);
      return empty();
    };
    seen = [];
    expect((await Promise.all([rate(), rate(), rate()])).map((result) => result.ok)).toEqual([true, true, true]);
    expect(count("GET /api/v1/auth/csrf"), "one token for the whole tab").toBe(1);
    expect(tokens()).toEqual(["token-1", "token-1", "token-1"]);

    // The cookie belongs to all tabs: what another tab was given counts here too.
    jar.set(CSRF, "token-of-another-tab");
    await rate();
    expect(tokens().at(-1)).toBe("token-of-another-tab");
    expect(count("GET /api/v1/auth/csrf")).toBe(1);

    // A refused token: fetched again, and the same request once more.
    seen = [];
    routes[url] = ({ headers }) =>
      headers.get("x-csrf-token") === "token-2" ? json({ ok: 1 }, 200, { etag: '"7"' }) : refuse(403, "auth.csrf");
    const again = await browserApi.put(
      "/api/v1/stories/{id}/rating",
      { score: 5 },
      { params: { id: STORY_ID }, idempotencyKey: "key-1", ifMatch: '"6"', keepalive: true },
    );
    expect(again).toMatchObject({ ok: true, etag: '"7"' });
    expect(seen.map((call) => call.route)).toEqual([url, "GET /api/v1/auth/csrf", url]);
    for (const call of [seen[0], seen[2]]) {
      expect(call.body).toEqual({ score: 5 });
      expect(call.headers.get("idempotency-key")).toBe("key-1");
      expect(call.headers.get("if-match")).toBe('"6"');
      expect(call.headers.get("content-type")).toBe("application/json");
      expect(call.keepalive, "survives the closing of the page").toBe(true);
    }

    // Refused again: the page hears of it. Never a third time.
    seen = [];
    routes[url] = () => refuse(403, "auth.csrf");
    expect(await rate()).toMatchObject({ ok: false, error: { status: 403, code: "auth.csrf" } });
    expect([count(url), count("GET /api/v1/auth/csrf")]).toEqual([2, 1]);

    // Any other refusal is an answer, not a reason to repeat.
    seen = [];
    routes[url] = () => refuse(403, "auth.forbidden");
    expect(await rate()).toMatchObject({ ok: false, error: { code: "auth.forbidden" } });
    expect([count(url), count("GET /api/v1/auth/csrf")]).toEqual([1, 0]);
  });

  it("writes_and_queries_reach_the_right_address", async () => {
    const { browserApi } = await import("./lib/api/browser");
    routes["GET /api/v1/auth/csrf"] = () => {
      jar.set(CSRF, "t");
      return empty();
    };
    const last = () => seen[seen.length - 1];
    const comment = `/api/v1/comments/${encodeURIComponent("a/../b?c")}`;
    routes[`DELETE ${comment}`] = empty;
    routes[`PATCH ${comment}`] = empty;
    const decide = `/api/v1/mod/cases/${encodeURIComponent("a/../b?c")}/decide`;
    routes[`POST ${decide}`] = empty;
    expect(await browserApi.delete("/api/v1/comments/{id}", { params: { id: "a/../b?c" } })).toMatchObject({ ok: true });
    expect(last().headers.get("x-csrf-token")).toBe("t");
    expect(last().headers.has("content-type"), "no body, no type").toBe(false);
    expect(last().headers.has("if-match")).toBe(false);
    expect(last().keepalive, "only when asked for").toBe(false);
    expect(last().headers.has("idempotency-key")).toBe(false);
    await browserApi.patch("/api/v1/comments/{id}", { body: "Chào" }, { params: { id: "a/../b?c" } });
    expect(last()).toMatchObject({ route: `PATCH ${comment}`, body: { body: "Chào" } });
    await browserApi.post("/api/v1/mod/cases/{id}/decide", { note: "Chào" } as never, { params: { id: "a/../b?c" } });
    expect(last()).toMatchObject({ route: `POST ${decide}`, body: { note: "Chào" } });

    routes["GET /api/v1/search"] = () => json({ items: [], nextCursor: null });
    await browserApi.get("/api/v1/search", {}, { query: { q: "kiếm & tôn=#", genre: undefined, limit: 20 } });
    expect([...new URLSearchParams(last().query)]).toEqual([["q", "kiếm & tôn=#"], ["limit", "20"]]);
    expect(last().headers.has("x-csrf-token"), "reading needs no token").toBe(false);

    // Files go as they are.
    routes["POST /api/v1/media"] = () => json({ id: "1" }, 202);
    const picture = new Blob(["x"], { type: "image/png" });
    await browserApi.post("/api/v1/media", picture as never);
    expect(last().body).toBe(picture);
    expect(last().headers.get("content-type") ?? "image/png").toBe("image/png");

    // The two open routes carry no token and ask for none.
    seen = [];
    routes["POST /api/v1/reads"] = empty;
    routes["POST /api/v1/presence"] = empty;
    await browserApi.post("/api/v1/reads", { chapterId: STORY_ID, ms: 5, scrollPct: 1 });
    await browserApi.post("/api/v1/presence", {} as never);
    expect(seen.map((call) => [call.route, call.headers.has("x-csrf-token")])).toEqual([
      ["POST /api/v1/reads", false],
      ["POST /api/v1/presence", false],
    ]);

    // A parameter that would change the address asks nobody.
    seen = [];
    for (const id of ["", ".", ".."]) {
      for (const result of [
        await browserApi.delete("/api/v1/comments/{id}", { params: { id } }),
        await browserApi.patch("/api/v1/comments/{id}", { body: "x" }, { params: { id } }),
        await browserApi.put("/api/v1/stories/{id}/rating", { score: 1 }, { params: { id } }),
        await browserApi.post("/api/v1/mod/cases/{id}/decide", {} as never, { params: { id } }),
      ]) {
        expect(result, `id "${id}"`).toMatchObject({ ok: false, error: { status: 404, code: "server.not_found" } });
      }
    }
    expect(seen).toEqual([]);
  });
});

describe("session", () => {
  /** Two places of one page that look at the session, and one gate. */
  async function tab() {
    const { useMe, refreshMe } = await import("./lib/auth/me");
    const { CapabilityGate } = await import("./lib/auth/CapabilityGate");
    const { browserApi } = await import("./lib/api/browser");
    function Place({ name }: { name: string }) {
      const { state, me } = useMe();
      return <p data-testid={name}>{`${state} ${me?.displayName ?? "-"}`}</p>;
    }
    const page = (
      <>
        <Place name="a" />
        <Place name="b" />
        <CapabilityGate cap="comment.create">có quyền</CapabilityGate>
        <CapabilityGate cap="user.ban">không có quyền</CapabilityGate>
      </>
    );
    return { page, refreshMe, browserApi };
  }
  const places = () => [screen.getByTestId("a").textContent, screen.getByTestId("b").textContent];
  const both = (text: string) => [text, text];
  const member = (name = ME.displayName) => both(`member ${name}`);

  it("one_state_for_the_whole_tab", async () => {
    // The server knows nothing, whatever cookie is there: the same HTML for everybody.
    const { page, refreshMe } = await tab();
    const guestHtml = renderToString(page);
    jar.set("vc_li", "1");
    expect(renderToString(page)).toBe(guestHtml);
    expect(guestHtml).toContain("loading -");
    expect(guestHtml).not.toContain("quyền");
    jar.clear();

    // A guest asks nothing, also not later.
    render(page);
    await pass(0);
    expect(places()).toEqual(both("guest -"));
    await pass(600_000);
    await show("hidden");
    await show("visible");
    expect(seen).toEqual([]);

    // Logged in without a new page: one request for all places.
    jar.set("vc_li", "1");
    routes["GET /api/v1/me"] = async () => {
      await new Promise((done) => setTimeout(done, 1_000));
      return json(ME);
    };
    act(() => refreshMe());
    await pass(999);
    expect(places()).toEqual(both("loading -"));
    await pass(1);
    expect(places()).toEqual(member());
    expect(count("GET /api/v1/me")).toBe(1);
    expect(screen.queryByText("có quyền")).not.toBeNull();
    expect(screen.queryByText("không có quyền")).toBeNull();

    // Nothing personal stays in the browser's storage.
    expect(JSON.stringify([{ ...localStorage }, { ...sessionStorage }])).not.toContain("Bình");
  });

  it("only_the_hint_with_value_1_counts", async () => {
    const { page } = await tab();
    jar.set("vc_li", "0");
    jar.set("xvc_li", "1");
    render(page);
    await pass(0);
    expect(places()).toEqual(both("guest -"));
    expect(seen).toEqual([]);
  });

  it("ends_in_the_middle", async () => {
    const { page, browserApi } = await tab();
    routes["GET /api/v1/me"] = () => json(ME);

    // The hint goes with any such answer, also on a page where nobody uses `useMe`.
    routes["GET /api/v1/me/library"] = () => refuse(401, "auth.required");
    jar.set("vc_li", "1");
    await browserApi.get("/api/v1/me/library", {});
    expect(jar.has("vc_li"), "after reading").toBe(false);
    jar.set("vc_li", "1");
    jar.set(CSRF, "t");
    routes["GET /api/v1/auth/csrf"] = empty;
    routes[`PUT /api/v1/stories/${STORY_ID}/rating`] = () => refuse(401, "auth.required");
    await browserApi.put("/api/v1/stories/{id}/rating", { score: 4 }, { params: { id: STORY_ID } });
    expect(jar.has("vc_li"), "after writing").toBe(false);
    expect(count("GET /api/v1/me")).toBe(0);

    jar.set("vc_li", "1");
    render(page);
    await pass(0);
    expect(places()).toEqual(member());

    // A wrong password is a 401 too, but the session lives.
    routes["GET /api/v1/me/library"] = () => refuse(401, "auth.bad_credentials");
    await act(async () => void (await browserApi.get("/api/v1/me/library", {})));
    expect(places()).toEqual(member());
    expect(jar.get("vc_li")).toBe("1");

    routes["GET /api/v1/me/library"] = () => refuse(401, "auth.required");
    await act(async () => void (await browserApi.get("/api/v1/me/library", {})));
    expect(places()).toEqual(both("guest -"));
    expect(jar.has("vc_li"), "the hint is gone, so the next page asks nothing").toBe(false);
    expect(screen.queryByText("có quyền")).toBeNull();
    expect(count("GET /api/v1/me")).toBe(1);
  });

  it("old_hint_and_broken_server", async () => {
    const { page } = await tab();
    jar.set("vc_li", "1");
    routes["GET /api/v1/me"] = () => refuse(503, "server.busy");
    render(page);
    await pass(0);
    expect(places(), "unknown is not guest").toEqual(both("loading -"));
    expect(jar.get("vc_li")).toBe("1");
    await show("hidden");
    await show("visible");
    expect(count("GET /api/v1/me"), "asked again when the tab is looked at").toBe(2);
    expect(places()).toEqual(both("loading -"));

    routes["GET /api/v1/me"] = () => refuse(401, "auth.required");
    await show("hidden");
    await show("visible");
    expect(places()).toEqual(both("guest -"));
    expect(jar.has("vc_li")).toBe(false);
  });

  it("second_tab", async () => {
    const { page } = await tab();
    jar.set("vc_li", "1");
    routes["GET /api/v1/me"] = () => json(ME);
    render(page);
    await pass(0);

    // Out in the other tab: seen on coming back, without a request.
    await show("hidden");
    jar.delete("vc_li");
    await show("visible");
    expect(places()).toEqual(both("guest -"));
    expect(count("GET /api/v1/me")).toBe(1);

    // In and out again, and this page comes back from the browser's memory ("Back").
    jar.set("vc_li", "1");
    await act(async () => void window.dispatchEvent(new Event("pageshow")));
    await pass(0);
    expect(places()).toEqual(member());
    jar.delete("vc_li");
    await act(async () => void window.dispatchEvent(new Event("pageshow")));
    expect(places(), "no name of the person who left").toEqual(both("guest -"));
    seen = [{ ...seen[0] }];

    // In again over there.
    await show("hidden");
    jar.set("vc_li", "1");
    await show("visible");
    expect(places()).toEqual(member());
    expect(count("GET /api/v1/me")).toBe(2);

    // Another account over there: the hint is the same. Asked at most once a minute.
    routes["GET /api/v1/me"] = () => json({ ...ME, id: STORY_ID, displayName: "An", capabilities: ["user.ban"] });
    await show("hidden");
    await pass(59_999);
    await show("visible");
    expect(count("GET /api/v1/me")).toBe(2);
    await show("hidden");
    await pass(1);
    expect(count("GET /api/v1/me"), "a hidden tab asks nothing").toBe(2);
    await show("visible");
    expect(count("GET /api/v1/me")).toBe(3);
    expect(places()).toEqual(member("An"));
    expect(screen.queryByText("có quyền")).toBeNull();
    expect(screen.queryByText("không có quyền")).not.toBeNull();
  });

  it("late_answer_of_a_finished_session", async () => {
    const { page, refreshMe } = await tab();
    jar.set("vc_li", "1");
    const waiting: ((response: Response) => void)[] = [];
    routes["GET /api/v1/me"] = () => new Promise<Response>((answer) => waiting.push(answer));
    render(page);
    await pass(0);
    jar.delete("vc_li");
    act(() => refreshMe());
    await pass(0);
    expect(places()).toEqual(both("guest -"));
    await act(async () => waiting[0](json(ME)));
    await pass(0);
    expect(places(), "the answer belongs to the session before").toEqual(both("guest -"));

    // The same with two accounts: the older answer comes last.
    jar.set("vc_li", "1");
    act(() => refreshMe());
    await pass(0);
    act(() => refreshMe());
    await pass(0);
    expect(waiting.length).toBe(3);
    await act(async () => waiting[2](json({ ...ME, displayName: "An" })));
    await act(async () => waiting[1](json(ME)));
    await pass(0);
    expect(places()).toEqual(member("An"));
  });

  it("safe_paths", async () => {
    const { loginHref, safePath } = await import("./lib/auth/login-href");
    for (const good of ["/", "/a?b=c", "/truyen/kiem-ton?x=1#binh-luan", "/studio/truyen/moi", "/dang-nhap-khac", "/tim-kiem?q=//evil"]) {
      expect(safePath(good), good).toBe(good);
      expect(loginHref(good), good).toBe(`/dang-nhap?tiep=${encodeURIComponent(good)}`);
    }
    for (const bad of [
      "//evil", "/\\evil", "\\\\evil", "https:evil", "https://evil", "javascript:alert(1)", "evil", "", " /a", "?a", "#a",
      "/\t/evil", "/\n/evil", "\t//evil", "/a/..//evil", "/.//evil", "/a/../\\evil",
      "/dang-nhap", "/dang-nhap?tiep=%2Fa", "/dang-ky", "/quen-mat-khau", "/dat-lai-mat-khau?token=x", "/xac-minh-email",
    ]) {
      expect(safePath(bad), JSON.stringify(bad)).toBe("/");
      expect(loginHref(bad), JSON.stringify(bad)).toBe("/dang-nhap?tiep=%2F");
    }
    expect(safePath(null)).toBe("/");
    expect(safePath(undefined)).toBe("/");

    // Whatever comes out, the browser stays here.
    const part = fc.constantFrom("/", "\\", ":", ".", "..", "@", "\t", "\n", "\r", " ", "evil", "https", "?", "#", "%2F", "%5C", "é");
    fc.assert(
      fc.property(fc.array(part, { maxLength: 9 }), (parts) => {
        const out = safePath(parts.join(""));
        const first = new URL(out, "https://vocuc.test/x/y");
        expect(first.origin).toBe("https://vocuc.test");
        expect(out).toMatch(/^\/(?![/\\])/);
        // Next.js and the browser may use only the path of the parsed address.
        expect(new URL(first.pathname, "https://vocuc.test").origin).toBe("https://vocuc.test");
      }),
      { numRuns: 3_000 },
    );
  });

  it("capabilities_match_the_kernel", async () => {
    const { CAPABILITIES } = await import("./lib/auth/capabilities");
    const rust = fs.readFileSync(path.join(REPO, "backend/crates/kernel/src/capability.rs"), "utf8");
    const kernel = [...rust.matchAll(/Self::\w+ => "([a-z_.]+)"/g)].map((match) => match[1]);
    expect(kernel.length).toBeGreaterThan(20);
    expect([...CAPABILITIES].sort()).toEqual([...new Set(kernel)].sort());
  });
});

describe("wish", () => {
  const busy = { code: "server.busy", message: "Hệ thống đang bận.", status: 503 };

  async function wishes(send: (wish: number) => Promise<number>, first = 0) {
    const { useWish } = await import("./lib/wish/useWish");
    const seenNow: { value: number; wish: (next: number) => void; busy: boolean; error?: { code: string; message: string } } = {
      value: -1,
      wish: () => {},
      busy: false,
    };
    function Stars({ server }: { server: number }) {
      const [value, wish, state] = useWish(server, send);
      useEffect(() => {
        Object.assign(seenNow, { value, wish, busy: state.busy, error: state.error });
      });
      return <p>{value}</p>;
    }
    const view = render(<Stars server={first} />);
    return { seenNow, view, again: (server: number) => view.rerender(<Stars server={server} />) };
  }

  it("random_clicks_converge", async () => {
    const { ApiFailure } = await import("./lib/api/errors");
    const seeds = Array.from({ length: 300 }, (_, i) => i + 1);
    for (const seed of seeds) {
      const rng = random(seed);
      let onTheWay = 0;
      let atOnce = 0;
      let server = 0; // the last answer of the server
      let failed = false;
      const sent: number[] = [];
      const { seenNow, view } = await wishes((wish) => {
        onTheWay += 1;
        atOnce = Math.max(atOnce, onTheWay);
        sent.push(wish);
        const wrong = rng() < 0.3;
        return new Promise((done, fail) => {
          setTimeout(() => {
            onTheWay -= 1;
            failed = wrong;
            if (wrong) return fail(new ApiFailure(busy));
            server = wish === 5 ? 4 : wish; // the server may decide otherwise
            done(server);
          }, Math.floor(rng() * 5_001));
        });
      });
      let last = 0;
      for (let clicks = 1 + Math.floor(rng() * 12); clicks > 0; clicks--) {
        last = 1 + Math.floor(rng() * 5);
        act(() => seenNow.wish(last));
        expect(seenNow.value, `seed ${seed}: a click shows at once`).toBe(last);
        await pass(Math.floor(rng() * 2_000));
      }
      await pass(60_000);
      expect(atOnce, `seed ${seed}: one request at a time`).toBe(1);
      expect(onTheWay, `seed ${seed}`).toBe(0);
      expect(seenNow.busy, `seed ${seed}`).toBe(false);
      expect(seenNow.value, `seed ${seed}: at rest the server is right`).toBe(server);
      expect(sent.at(-1) === last || (!failed && server === last), `seed ${seed}: the last wish was sent`).toBe(true);
      expect(seenNow.error?.code, `seed ${seed}`).toBe(failed ? "server.busy" : undefined);
      view.unmount();
    }
  }, 120_000);

  it("server_value_errors_and_leaving", async () => {
    const waiting: { wish: number; done: (value: number) => void; fail: (reason: unknown) => void }[] = [];
    const { seenNow, view, again } = await wishes(
      (wish) => new Promise((done, fail) => waiting.push({ wish, done, fail })),
      1,
    );
    expect(seenNow).toMatchObject({ value: 1, busy: false });
    again(2);
    expect(seenNow.value, "newer data of the page").toBe(2);

    act(() => seenNow.wish(5));
    expect(seenNow).toMatchObject({ value: 5, busy: true });
    await act(async () => waiting[0].done(4));
    expect(seenNow).toMatchObject({ value: 4, busy: false });
    again(2);
    expect(seenNow.value, "the page was drawn again with its old data").toBe(4);

    // An exception that is no answer of the API still gives a text, never its own.
    act(() => seenNow.wish(3));
    await act(async () => waiting[1].fail(new TypeError("x is not a function")));
    expect(seenNow).toMatchObject({ value: 4, busy: false, error: { code: "internal.error" } });
    expect(seenNow.error?.message).toMatch(/\p{L}/u);
    expect(seenNow.error?.message).not.toContain("not a function");
    act(() => seenNow.wish(1));
    expect(seenNow.error, "a new wish takes the message away").toBeUndefined();

    // An error does not swallow the wish that waits.
    act(() => seenNow.wish(2));
    act(() => seenNow.wish(5));
    expect(waiting.length).toBe(3);
    await act(async () => waiting[2].fail(new Error("lost")));
    expect(waiting.map(({ wish }) => wish)).toEqual([5, 3, 1, 5]);
    expect(seenNow).toMatchObject({ value: 5, busy: true });

    // What is asked for already needs no second request.
    act(() => seenNow.wish(1));
    act(() => seenNow.wish(5));
    await act(async () => waiting[3].done(5));
    expect(waiting.length).toBe(4);
    expect(seenNow).toMatchObject({ value: 5, busy: false });

    // Leaving the page keeps the last wish.
    act(() => seenNow.wish(1));
    act(() => seenNow.wish(2));
    view.unmount();
    await act(async () => waiting[4].done(1));
    expect(waiting.map(({ wish }) => wish)).toEqual([5, 3, 1, 5, 1, 2]);
  });

  async function editor(save: (value: number) => Promise<void>) {
    const { useAutosave } = await import("./lib/wish/useAutosave");
    const now: { type: (value: number) => void; pause: (on: boolean) => void; status: string; error?: { code: string } } = {
      type: () => {},
      pause: () => {},
      status: "",
    };
    function Editor() {
      const [value, type] = useState(0);
      const [paused, pause] = useState(false);
      const { status, error } = useAutosave({ value, save, paused });
      useEffect(() => {
        Object.assign(now, { type, pause, status, error });
      });
      return <p>{value}</p>;
    }
    const view = render(<Editor />);
    return { now, view, type: (value: number) => act(() => now.type(value)) };
  }

  it("autosave_random_rows", async () => {
    const { ApiFailure } = await import("./lib/api/errors");
    for (let seed = 1; seed <= 300; seed++) {
      const rng = random(seed);
      const errors = seed % 2 === 0;
      const typed: number[] = []; // typed[n - 1] = when the value n was typed
      let covered = 0; // the newest value of any request so far
      let onTheWay = 0;
      let stored = 0;
      const { now, view, type } = await editor((value) => {
        expect(onTheWay, `seed ${seed}: one request at a time`).toBe(0);
        if (!errors) expect(Date.now() - typed[covered], `seed ${seed}: unsaved for too long`).toBeLessThanOrEqual(15_000);
        covered = value;
        onTheWay += 1;
        const wrong = errors && rng() < 0.3;
        return new Promise((done, fail) => {
          setTimeout(() => {
            onTheWay -= 1;
            if (wrong) return fail(new ApiFailure(busy));
            stored = value;
            done();
          }, Math.floor(rng() * 5_001));
        });
      });
      for (let n = 1; n <= 30; n++) {
        await type(n);
        typed.push(Date.now());
        await pass(100 + Math.floor(rng() * 2_200));
        if (!errors) {
          const oldest = typed[covered];
          if (oldest !== undefined) expect(Date.now() - oldest, `seed ${seed}: still unsaved`).toBeLessThanOrEqual(15_000);
        }
      }
      await pass(400_000);
      expect(stored, `seed ${seed}: in the end all is saved`).toBe(30);
      expect(now.status, `seed ${seed}`).toBe("saved");
      view.unmount();
    }
  }, 120_000);

  it("autosave_limits", async () => {
    const { ApiFailure } = await import("./lib/api/errors");
    const waiting: { value: number; done: () => void; fail: (reason: unknown) => void }[] = [];
    const values = () => waiting.map(({ value }) => value);
    const { now, view, type } = await editor(
      (value) => new Promise((done, fail) => waiting.push({ value, done, fail })),
    );
    const finish = () => act(async () => waiting[waiting.length - 1].done());
    const fail = (status: number, code: string, retryAfter?: number) =>
      act(async () => waiting[waiting.length - 1].fail(new ApiFailure({ status, code, message: "x", retryAfter })));
    await pass(60_000);
    await show("hidden");
    await show("visible");
    expect(values(), "nothing was typed").toEqual([]);
    expect(now.status).toBe("saved");

    // 2 s after the last change.
    await type(1);
    expect(now.status).toBe("waiting");
    await pass(1_999);
    expect(values()).toEqual([]);
    await pass(1);
    expect(values()).toEqual([1]);
    expect(now.status).toBe("saving");
    await finish();
    expect(now.status).toBe("saved");

    // Somebody who never stops: 15 s after the first change.
    for (let second = 0; second < 15; second++) {
      await type(10 + second);
      await pass(second === 14 ? 999 : 1_000);
    }
    expect(values()).toEqual([1]);
    await pass(1);
    expect(values()).toEqual([1, 24]);

    // Typed while a request is on its way: waits for it.
    await type(30);
    await pass(10_000);
    expect(values()).toEqual([1, 24]);
    await finish();
    await pass(0);
    expect(values()).toEqual([1, 24, 30]);
    await finish();

    // Hiding saves at once, also through `pagehide`, and only once.
    await type(31);
    await show("hidden");
    expect(values().at(-1)).toBe(31);
    act(() => void window.dispatchEvent(new Event("pagehide")));
    expect(values()).toEqual([1, 24, 30, 31]);
    await finish();
    await show("visible");
    await type(32);
    act(() => void window.dispatchEvent(new Event("pagehide")));
    expect(values().at(-1)).toBe(32);

    // A server in trouble: again after 15 s, or later if it says so.
    await fail(503, "server.busy");
    expect(now).toMatchObject({ status: "error", error: { code: "server.busy" } });
    await pass(14_999);
    expect(values().length).toBe(5);
    await pass(1);
    expect(values().slice(5)).toEqual([32]);
    await fail(429, "request.rate_limited", 30);
    await pass(29_999);
    expect(values().length).toBe(6);
    await pass(1);
    expect(values().slice(6)).toEqual([32]);

    // A refusal is not repeated until the text changes.
    await fail(412, "request.version_conflict");
    await pass(120_000);
    expect(values().length).toBe(7);
    expect(now).toMatchObject({ status: "error", error: { code: "request.version_conflict" } });

    // Paused (two versions are on the screen): nothing goes out, whatever happens.
    act(() => now.pause(true));
    await type(40);
    await pass(60_000);
    await show("hidden");
    await show("visible");
    expect(values().length).toBe(7);
    act(() => now.pause(false));
    await pass(2_000);
    expect(values().slice(7)).toEqual([40]);
    await finish();
    expect(now).toMatchObject({ status: "saved", error: undefined });

    // Leaving for another page of the site saves at once.
    await type(41);
    view.unmount();
    expect(values().slice(8)).toEqual([41]);
  });
});
