/**
 * Unit acceptance tests for M0-16: the read rule, and what the page asks of the cache.
 * Written by the chief engineer (ADR-048). PROTECTED: a module branch must not change it.
 */
import { act, cleanup, render } from "@testing-library/react";
import type { ComponentType } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const cacheCalls = vi.hoisted(() => [] as Array<{ tags: string[]; revalidate: number | false }>);

vi.mock("next/cache", () => ({
  unstable_cache: (
    fn: () => Promise<unknown>,
    _key: string[],
    opts: { tags: string[]; revalidate: number | false },
  ) => {
    cacheCalls.push(opts);
    return fn;
  },
}));

vi.mock("next/navigation", () => ({
  notFound: () => {
    throw new Error("NEXT_NOT_FOUND");
  },
}));

import { limitFor } from "../../scripts/check-budget.mjs";
import ChapterError from "../app/(reader)/truyen/[story]/[chapter]/error";
import ChapterPage, {
  generateMetadata,
  generateStaticParams,
} from "../app/(reader)/truyen/[story]/[chapter]/page";
import { ReadBeacon } from "../components/domain/ReadBeacon";

const CHAPTER_ID = "0190b5a0-0000-7000-8000-00000000000a";
const STORY_ID = "0190b5a0-0000-7000-8000-00000000000b";
const WORDS = 3000; // the time rule: 30 s per 1,000 words = 90 s
const RULE_MS = 90_000;

interface Beacon {
  chapterId: string;
  ms: number;
  scrollPct: number;
}

let sent: Array<{ url: string; body: BodyInit | null | undefined }> = [];
const sendBeacon = vi.fn();
const fetchMock = vi.fn();

function readText(body: BodyInit | null | undefined): Promise<string> {
  if (typeof body === "string") return Promise.resolve(body);
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result));
    reader.onerror = () => reject(new Error("unreadable beacon body"));
    reader.readAsText(body as Blob);
  });
}

async function firstBeacon(): Promise<Beacon> {
  vi.useRealTimers();
  expect(sent.length).toBeGreaterThan(0);
  return JSON.parse(await readText(sent[0]?.body)) as Beacon;
}

/** Bottom of a 1,000 px window at `pct` of a 10,000 px page. */
function placeAt(pct: number): void {
  const top = pct * 100 - 1000;
  Object.defineProperty(window, "innerHeight", { value: 1000, configurable: true });
  for (const name of ["scrollY", "pageYOffset"]) {
    Object.defineProperty(window, name, { value: top, configurable: true });
  }
  for (const [name, value] of [["scrollHeight", 10_000], ["clientHeight", 1000], ["scrollTop", top]] as const) {
    Object.defineProperty(document.documentElement, name, { value, configurable: true });
  }
}

function scrollTo(pct: number): void {
  placeAt(pct);
  act(() => {
    window.dispatchEvent(new Event("scroll"));
  });
}

function setVisible(visible: boolean): void {
  Object.defineProperty(document, "visibilityState", { value: visible ? "visible" : "hidden", configurable: true });
  Object.defineProperty(document, "hidden", { value: !visible, configurable: true });
  act(() => {
    document.dispatchEvent(new Event("visibilitychange"));
  });
}

function pass(ms: number): void {
  act(() => {
    vi.advanceTimersByTime(ms);
  });
}

function leave(): void {
  act(() => {
    window.dispatchEvent(new Event("pagehide"));
  });
}

const open = (words = WORDS) => render(<ReadBeacon chapterId={CHAPTER_ID} wordCount={words} />);

describe("beacon", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date("2026-12-22T03:00:00Z"));
    sent = [];
    sendBeacon.mockReset().mockImplementation((url: string, body: BodyInit) => {
      sent.push({ url, body });
      return true;
    });
    fetchMock.mockReset().mockImplementation(async (url: string, init?: RequestInit) => {
      sent.push({ url, body: init?.body });
      return new Response(null, { status: 204 });
    });
    Object.defineProperty(navigator, "sendBeacon", { value: sendBeacon, configurable: true });
    vi.stubGlobal("fetch", fetchMock);
    localStorage.clear();
    setVisible(true);
    placeAt(10);
  });

  afterEach(() => {
    cleanup();
    vi.useRealTimers();
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
  });

  it("fires_at_80pct", async () => {
    open();
    pass(5_000);
    scrollTo(79.9);
    pass(1_000);
    expect(sent.length, "79.9% is not 80%").toBe(0);
    scrollTo(80);
    pass(1_000);
    expect(sendBeacon).toHaveBeenCalledTimes(1);
    expect(sent[0]?.url).toBe("/api/v1/reads");
    scrollTo(100);
    pass(10 * RULE_MS);
    leave();
    expect(sent.length, "one read per page view").toBe(1);
    const read = await firstBeacon();
    expect(Object.keys(read).sort()).toEqual(["chapterId", "ms", "scrollPct"]);
    expect(read.chapterId).toBe(CHAPTER_ID);
    expect(read.scrollPct).toBe(80);
    expect(read.ms).toBeGreaterThanOrEqual(6_000);
    expect(read.ms).toBeLessThanOrEqual(7_000);
  });

  it("fires_on_time_rule", async () => {
    open();
    pass(RULE_MS - 1);
    expect(sent.length, "one millisecond early").toBe(0);
    pass(1_001);
    expect(sent.length, "at most one second late").toBe(1);
    const read = await firstBeacon();
    expect(read.ms).toBeGreaterThanOrEqual(RULE_MS);
    expect(read.scrollPct).toBe(10);
  });

  it("time_rule_scales_with_words", () => {
    open(500);
    pass(14_999);
    expect(sent.length).toBe(0);
    pass(1_001);
    expect(sent.length).toBe(1);
  });

  it("highest_scroll_counts", async () => {
    open();
    scrollTo(60);
    pass(100);
    scrollTo(20);
    pass(RULE_MS + 1_000);
    expect((await firstBeacon()).scrollPct, "scrolling back up does not undo progress").toBe(60);
  });

  it("once_per_day", () => {
    vi.setSystemTime(new Date("2026-12-22T16:58:00Z")); // 23:58 in Vietnam
    open();
    scrollTo(90);
    pass(1_000);
    expect(sent.length).toBe(1);
    expect(localStorage.getItem(`vc_read:${CHAPTER_ID}:2026-12-22`)).not.toBeNull();
    cleanup();
    open();
    scrollTo(95);
    pass(1_000);
    leave();
    expect(sent.length, "a reload on the same Vietnam day").toBe(1);
    cleanup();
    vi.setSystemTime(new Date("2026-12-22T17:00:00Z")); // 00:00 on the 23rd in Vietnam
    open();
    scrollTo(90);
    pass(1_000);
    expect(sent.length, "the next Vietnam day counts again").toBe(2);
    expect(localStorage.getItem(`vc_read:${CHAPTER_ID}:2026-12-23`)).not.toBeNull();
  });

  it("other_chapter_counts", () => {
    open();
    scrollTo(90);
    pass(1_000);
    cleanup();
    render(<ReadBeacon chapterId={STORY_ID} wordCount={WORDS} />);
    scrollTo(90);
    pass(1_000);
    expect(sent.length).toBe(2);
  });

  it("pagehide_when_met", () => {
    open();
    scrollTo(85);
    leave(); // no timer has run since the scroll
    expect(sent.length).toBe(1);
    pass(5_000);
    leave();
    expect(sent.length).toBe(1);
  });

  it("no_send_when_not_met", () => {
    open();
    scrollTo(50);
    pass(30_000);
    leave();
    setVisible(false);
    cleanup();
    expect(sent.length).toBe(0);
  });

  it("hidden_tab_paused", async () => {
    open();
    pass(40_000);
    setVisible(false);
    pass(3_600_000);
    expect(sent.length, "an hour in the background is not reading").toBe(0);
    setVisible(true);
    pass(49_000);
    expect(sent.length, "40 s + 49 s is under 90 s").toBe(0);
    pass(2_001);
    expect(sent.length).toBe(1);
    expect((await firstBeacon()).ms).toBeLessThanOrEqual(92_001);
  });

  it("opened_in_background_waits", () => {
    setVisible(false);
    open();
    pass(10 * RULE_MS);
    leave();
    setVisible(false); // some browsers repeat the event
    expect(sent.length).toBe(0);
    setVisible(true);
    pass(1_001);
    expect(sent.length, "background time never counts").toBe(0);
  });

  it("one_beacon_per_page_view", () => {
    open();
    scrollTo(90);
    pass(1_000);
    pass(25 * 3_600_000); // the page stays open past midnight in Vietnam
    scrollTo(95);
    leave();
    expect(sent.length).toBe(1);
  });

  it("page_without_layout_is_not_read", () => {
    Object.defineProperty(document.documentElement, "scrollHeight", { value: 0, configurable: true });
    open();
    pass(1_001);
    act(() => {
      window.dispatchEvent(new Event("scroll"));
    });
    leave();
    expect(sent.length).toBe(0);
  });

  it("next_chapter_in_the_same_component", async () => {
    const view = open();
    pass(80_000);
    view.rerender(<ReadBeacon chapterId={STORY_ID} wordCount={WORDS} />);
    pass(80_000);
    expect(sent.length, "the time of the first chapter does not carry over").toBe(0);
    pass(11_000);
    expect(sent.length).toBe(1);
    expect((await firstBeacon()).chapterId).toBe(STORY_ID);
  });

  it("falls_back_to_keepalive_fetch", () => {
    sendBeacon.mockReset().mockReturnValue(false);
    open();
    scrollTo(90);
    pass(1_000);
    expect(fetchMock).toHaveBeenCalledTimes(1);
    const [url, init] = fetchMock.mock.calls[0] as [string, RequestInit];
    expect(url).toBe("/api/v1/reads");
    expect(init).toMatchObject({ method: "POST", keepalive: true });
    expect(new Headers(init.headers).get("content-type")).toBe("application/json");
  });

  it("network_failure_is_silent", async () => {
    sendBeacon.mockReset().mockImplementation(() => {
      throw new Error("blocked");
    });
    fetchMock.mockReset().mockRejectedValue(new TypeError("offline"));
    const unhandled = vi.fn();
    process.on("unhandledRejection", unhandled);
    open();
    expect(() => {
      scrollTo(90);
      pass(1_000);
      leave();
    }).not.toThrow();
    vi.useRealTimers();
    await new Promise((resolve) => setTimeout(resolve, 20));
    process.off("unhandledRejection", unhandled);
    expect(unhandled).not.toHaveBeenCalled();
  });

  it("storage_unavailable_safe", () => {
    const blocked = () => {
      throw new DOMException("denied", "SecurityError");
    };
    vi.spyOn(Storage.prototype, "getItem").mockImplementation(blocked);
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(blocked);
    expect(() => {
      open();
      scrollTo(90);
      pass(RULE_MS * 2);
      leave();
    }).not.toThrow();
    expect(sent.length, "without storage every reload would count again").toBe(0);
  });

  it("renders_nothing_and_cleans_up", () => {
    const { container } = open();
    expect(container.innerHTML).toBe("");
    cleanup();
    scrollTo(100);
    pass(RULE_MS * 2);
    leave();
    expect(sent.length, "no listener or timer survives the page").toBe(0);
  });
});

describe("chapter-page", () => {
  const CHAPTER = {
    id: CHAPTER_ID,
    storyId: STORY_ID,
    storySlug: "kiem-dao",
    storyTitle: "Kiếm Đạo",
    number: 5,
    title: "Gặp gỡ",
    publishedAt: "2026-12-20T10:00:00Z",
    wordCount: 3,
    content: { version: 1, blocks: [{ id: "p1", type: "paragraph", text: "Xin chào bạn.", marks: [] }] },
    prev: 3 as number | null,
    next: 6 as number | null,
  };
  const props = (chapter: string, story = "kiem-dao") => ({ params: Promise.resolve({ story, chapter }) });
  const answer = (status: number, body: unknown) =>
    fetchMock.mockReset().mockImplementation(async () => new Response(JSON.stringify(body), { status }));

  beforeEach(() => {
    cacheCalls.length = 0;
    vi.stubGlobal("fetch", fetchMock);
    vi.stubEnv("VOCUC_INTERNAL_API_URL", "http://api.test/api/v1");
    vi.spyOn(console, "log").mockImplementation(() => {});
  });

  afterEach(() => {
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
    vi.unstubAllEnvs();
  });

  it("found_uses_chapter_tags_forever", async () => {
    answer(200, CHAPTER);
    const html = renderToStaticMarkup(await ChapterPage(props("chuong-5")));
    const logged = vi.mocked(console.log).mock.calls.map(([line]) => JSON.parse(String(line)) as unknown);
    expect(logged).toEqual([expect.objectContaining({ msg: "render chapter", chapterId: CHAPTER_ID })]);
    expect(html).toContain("Gặp gỡ");
    expect(html).toContain('<p id="p-p1" data-pid="p1">Xin chào bạn.</p>');
    for (const href of ["/truyen/kiem-dao", "/truyen/kiem-dao/chuong-3", "/truyen/kiem-dao/chuong-6"]) {
      expect(html).toContain(`href="${href}"`);
    }
    expect(String(fetchMock.mock.calls[0]?.[0])).toBe("http://api.test/api/v1/stories/kiem-dao/chapters/5");
    expect(cacheCalls.length).toBeGreaterThan(0);
    for (const opts of cacheCalls) {
      expect([...opts.tags].sort()).toEqual([`chapter:${CHAPTER_ID}`, `story-chapters:${STORY_ID}`]);
      expect(opts.revalidate).toBe(false);
    }
  });

  it("neighbour_links_follow_the_api", async () => {
    for (const [prev, next] of [[null, 6], [3, null], [null, null], [1, 100000]] as const) {
      answer(200, { ...CHAPTER, prev, next });
      const html = renderToStaticMarkup(await ChapterPage(props("chuong-5")));
      const links = new Set([...html.matchAll(/chuong-(\d+)"/g)].map((m) => Number(m[1])));
      expect([...links].sort((a, b) => a - b), `${prev}/${next}`).toEqual([prev, next].filter((n) => n !== null));
    }
  });

  it("missing_uses_latest_60s", async () => {
    answer(404, { error: { code: "catalog.chapter_not_found", message: "x", requestId: "r" } });
    await expect(ChapterPage(props("chuong-9"))).rejects.toThrow("NEXT_NOT_FOUND");
    expect(cacheCalls.length).toBeGreaterThan(0);
    for (const opts of cacheCalls) expect(opts).toEqual({ tags: ["latest"], revalidate: 60 });
  });

  it("other_errors_throw", async () => {
    for (const status of [429, 500, 503]) {
      answer(status, { error: { code: "internal.error", message: "x", requestId: "r" } });
      const failure = await ChapterPage(props("chuong-5")).then(
        () => "rendered",
        (e: Error) => e.message,
      );
      expect(["rendered", "NEXT_NOT_FOUND"], `status ${status}`).not.toContain(failure);
    }
    expect(cacheCalls).toEqual([]);
  });

  it("invalid_address_not_found_without_api", async () => {
    answer(200, CHAPTER);
    const bad = ["chuong-0", "chuong-100001", "chuong-01", "chuong-", "chuong-1a", "5", "xchuong-5", "chuong-5\n"];
    for (const chapter of bad) {
      await expect(ChapterPage(props(chapter)), JSON.stringify(chapter)).rejects.toThrow("NEXT_NOT_FOUND");
    }
    await expect(ChapterPage(props("chuong-5", "Kiem_Dao"))).rejects.toThrow("NEXT_NOT_FOUND");
    expect(fetchMock).not.toHaveBeenCalled();
    for (const good of ["chuong-1", "chuong-10", "chuong-100000"]) await ChapterPage(props(good));
    expect(fetchMock).toHaveBeenCalledTimes(3);
  });

  it("metadata_title_and_indexable_flag", async () => {
    answer(200, CHAPTER);
    for (const [flag, indexable] of [[undefined, false], ["false", false], ["true", true]] as const) {
      vi.stubEnv("VOCUC_PUBLIC_INDEXABLE", flag);
      const meta = await generateMetadata(props("chuong-5"));
      expect(meta.title).toBe("Gặp gỡ — Kiếm Đạo");
      expect(/noindex|"index":false/.test(JSON.stringify(meta.robots ?? "")), `flag ${flag}`).toBe(!indexable);
    }
  });

  it("nothing_prebuilt", async () => {
    expect(await generateStaticParams()).toEqual([]);
  });

  it("budget_script_knows_the_route", () => {
    for (const route of ["/truyen/[story]/[chapter]", "/(reader)/truyen/[story]/[chapter]/page", "/truyen/a/chuong-1"]) {
      expect(limitFor(route), route).toBe(50 * 1024);
    }
    for (const route of ["/truyen/[story]", "/the-loai/[genre]", "/truyen/[story]/[chapter]/binh-luan"]) {
      expect(limitFor(route), route).toBe(80 * 1024);
    }
  });

  it("error_page_speaks_vietnamese", () => {
    const ErrorPage = ChapterError as ComponentType<{ error: Error; reset: () => void }>;
    const html = renderToStaticMarkup(<ErrorPage error={new Error("bí mật nội bộ")} reset={() => {}} />);
    expect(html).toMatch(/lỗi/i);
    expect(html, "never shows the internal message").not.toContain("bí mật");
  });
});
