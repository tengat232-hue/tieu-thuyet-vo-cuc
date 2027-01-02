/**
 * Acceptance tests for UI-04 that need a browser with a clock, touch and secure cookies:
 * the place of the reader, touches, and the chapter fetched in advance.
 * Written by claude-test-author (ADR-048). PROTECTED: a module branch must not change this file.
 */
import { expect, test, type BrowserContext, type Page } from "@playwright/test";
import {
  log, newStory, open, plan, putChapters, readTo, ready, requests, reset, stored, topOf, unplanned, type Story,
} from "./reader";

const START = new Date("2027-01-15T10:00:00Z");
const MINUTE = 60_000;

const progress = (story: Story) => `/api/v1/me/progress/${story.id}`;
const puts = (story: Story) => requests("PUT", progress(story));
const state = (chapterNumber: number | null, paragraphId: string | null) => ({
  shelf: null, favorite: false, following: false, followingAuthor: false, myRating: null, readBitmap: "", chapterNumber, paragraphId,
});
const toast = (page: Page) => page.getByRole("status").filter({ hasText: "Tiếp tục từ chỗ bạn đọc dở" });

/** A member: the hint and the token of the forms, as after a login. */
async function logIn(context: BrowserContext, story: Story, answer = state(null, null)) {
  await context.addCookies([
    { name: "vc_li", value: "1", domain: "127.0.0.1", path: "/" },
    { name: "__Host-vc_csrf", value: "token-1", url: "https://127.0.0.1/", secure: true },
  ]);
  await plan({
    "GET /api/v1/auth/csrf": { status: 204 },
    [`PUT ${progress(story)}`]: { status: 204 },
    [`GET /api/v1/me/story-state/${story.id}`]: { status: 200, json: answer },
  });
}

const now = (page: Page) => page.evaluate(() => Date.now());
/** Leaves the page; the browser sends what is sent on leaving. */
const leave = (page: Page) => page.goto("about:blank");
const time = (entry: { body?: Record<string, unknown> }) => Date.parse(String(entry.body?.at));

test.beforeEach(async ({ page }) => {
  await reset();
  await page.clock.install({ time: START });
});
test.afterEach(async () => {
  expect(await unplanned(), "requests that nobody planned").toEqual([]);
});

test.describe("progress", () => {
  test("guest_finds_the_place_again", async ({ page }) => {
    const story = await newStory();
    await open(page, story.page(2));
    await readTo(page, "p30");
    const at = await now(page);
    await leave(page); // no second has passed since the scroll

    await open(page, story.page(2));
    await expect(toast(page)).toBeVisible();
    // The paragraph stands right under the reading line of 56 px.
    expect(Math.abs((await topOf(page, "p30")) - 56)).toBeLessThanOrEqual(2);
    const record = await stored(page, story);
    expect(record).toMatchObject({
      storyId: story.id, slug: story.slug, chapterNumber: 2, paragraphId: "p30", index: 29, saved: false,
    });
    expect(record?.title).toMatch(/^Kiếm <b>Tôn<\/b>/);
    expect(Object.keys(record!).sort()).toEqual(["at", "chapterNumber", "index", "paragraphId", "saved", "slug", "storyId", "title"]);
    expect(Math.abs(Date.parse(String(record?.at)) - at), "the moment of reading").toBeLessThan(2_000);

    await toast(page).getByRole("button", { name: "Về đầu chương" }).click();
    await expect.poll(() => page.evaluate(() => scrollY)).toBe(0);
    await page.clock.runFor(1_100);
    await leave(page);
    await open(page, story.page(2));
    await expect(toast(page), "at the first paragraph there is nothing to continue").toHaveCount(0);

    await readTo(page, "p40");
    await page.clock.runFor(1_100);
    await expect.poll(async () => (await stored(page, story))?.paragraphId).toBe("p40");
    await page.goto(`${story.page(2)}#p-p12`);
    await page.reload();
    await ready(page);
    await expect.poll(async () => Math.abs(await topOf(page, "p12")), "an address with a paragraph goes there").toBeLessThanOrEqual(2);
    await expect(toast(page)).toHaveCount(0);
    await open(page, story.page(3));
    await expect(toast(page), "the place belongs to another chapter").toHaveCount(0);
    expect(await page.evaluate(() => scrollY)).toBe(0);
    expect((await stored(page, story))?.chapterNumber, "a look into a chapter is no reading").toBe(2);
    await page.clock.runFor(10_500);
    expect(await stored(page, story), "after 10 s it is").toMatchObject({ chapterNumber: 3, paragraphId: "p1", index: 0 });
    expect((await log()).filter(({ path }) => path.startsWith("/api/v1/me") || path.includes("csrf"))).toEqual([]);
  });

  test("a_paragraph_that_is_gone", async ({ page }) => {
    const story = await newStory();
    const put = (record: unknown) =>
      page.evaluate(([id, raw]) => localStorage.setItem(`vc_progress:${id}`, raw), [story.id, typeof record === "string" ? record : JSON.stringify(record)]);
    const base = { storyId: story.id, slug: story.slug, title: "x", chapterNumber: 2, at: START.toISOString(), saved: false };
    await page.goto(story.page(1));
    for (const [record, pid] of [
      [{ ...base, paragraphId: "gone1", index: 19 }, "p20"],
      [{ ...base, paragraphId: "gone2", index: 400 }, "p60"],
      [{ ...base, paragraphId: "p25", index: 3 }, "p25"],
    ] as const) {
      await put(record);
      await open(page, story.page(2));
      await expect(toast(page), pid).toBeVisible();
      const inside = async () => {
        const top = await topOf(page, pid);
        return top > -5 && top < page.viewportSize()!.height;
      };
      expect(await inside(), pid).toBe(true);
      if (pid !== "p60") expect(Math.abs((await topOf(page, pid)) - 56), pid).toBeLessThanOrEqual(2);
      await page.goto("about:blank");
      await page.goto(story.page(1));
    }
    const errors: string[] = [];
    page.on("pageerror", (error) => errors.push(String(error)));
    for (const broken of ["{", "null", "[]", "7", { ...base, paragraphId: 5, index: "x", at: "gestern" }, { ...base, paragraphId: '"],*' }]) {
      await put(broken);
      await open(page, story.page(2));
      await expect(toast(page), JSON.stringify(broken)).toHaveCount(0);
      expect(await page.evaluate(() => scrollY)).toBe(0);
    }
    expect(errors).toEqual([]);
  });

  test("local_places_of_200_stories", async ({ page }) => {
    const story = await newStory();
    await page.goto(story.page(1));
    await page.evaluate((start) => {
      localStorage.clear();
      for (let i = 0; i < 200; i += 1) {
        const at = new Date(start - (i + 1) * 60_000).toISOString();
        const record = { storyId: `s${i}`, slug: `s-${i}`, title: "x", chapterNumber: 1, paragraphId: "p1", index: 0, at, saved: false };
        localStorage.setItem(`vc_progress:s${i}`, JSON.stringify(record));
      }
    }, START.getTime());
    await open(page, story.page(2));
    await readTo(page, "p10");
    await page.clock.runFor(1_100);
    await expect.poll(async () => (await stored(page, story))?.paragraphId).toBe("p10");
    const keys = await page.evaluate(() => Object.keys(localStorage).filter((key) => key.startsWith("vc_progress:")));
    expect(keys.length).toBe(200);
    expect(keys, "the oldest one made room").not.toContain("vc_progress:s199");
    expect(keys).toContain("vc_progress:s198");
  });

  test("member_sends_once_a_minute_and_on_leaving", async ({ page, context }) => {
    const story = await newStory();
    await logIn(context, story);
    await open(page, story.page(2));
    await readTo(page, "p10");
    await page.clock.runFor(1_100);
    await expect.poll(async () => (await puts(story)).length, "the first place at once").toBe(1);
    const [first] = await puts(story);
    expect(first.csrf).toBe("token-1");
    expect(Object.keys(first.body!).sort()).toEqual(["at", "chapterNumber", "paragraphId"]);
    expect(first.body).toMatchObject({ chapterNumber: 2, paragraphId: "p10" });
    await expect.poll(async () => (await stored(page, story))?.saved).toBe(true);

    await readTo(page, "p20");
    await page.clock.runFor(20_000);
    await readTo(page, "p30");
    await page.clock.runFor(20_000);
    expect((await puts(story)).length, "less than a minute later").toBe(1);
    await page.clock.runFor(25_000);
    await expect.poll(async () => (await puts(story)).length).toBe(2);
    expect((await puts(story))[1].body, "only the newest place").toMatchObject({ paragraphId: "p30" });
    await expect.poll(async () => (await stored(page, story))?.saved).toBe(true);
    await page.clock.runFor(5 * MINUTE);
    expect((await puts(story)).length, "nobody moved").toBe(2);

    await readTo(page, "p41");
    const at = await now(page);
    await page.clock.runFor(1_100);
    await expect.poll(async () => (await puts(story)).length).toBe(3);
    await readTo(page, "p45");
    await page.clock.fastForward(30_000);
    const left = await now(page);
    await leave(page);
    await expect.poll(async () => (await puts(story)).length, "hidden and pagehide are one leaving").toBe(4);
    const last = (await puts(story))[3];
    expect(last.body).toMatchObject({ chapterNumber: 2, paragraphId: "p45" });
    expect(time(last), "the moment of reading").toBeGreaterThan(at);
    expect(time(last), "not the moment of leaving").toBeLessThan(left - 25_000);
  });

  test("the_same_time_when_it_tries_again", async ({ page, context }) => {
    const story = await newStory();
    await logIn(context, story);
    await plan({ [`PUT ${progress(story)}`]: { status: 503, code: "server.not_ready" } });
    await open(page, story.page(2));
    const before = await now(page);
    await readTo(page, "p10");
    await page.clock.runFor(1_100);
    const after = await now(page);
    await expect.poll(async () => (await puts(story)).length).toBe(1);
    await page.clock.runFor(61_000);
    await expect.poll(async () => (await puts(story)).length, "again after a minute").toBe(2);
    const tries = await puts(story);
    expect(tries[1].body, "the same message").toEqual(tries[0].body);
    expect(time(tries[0])).toBeGreaterThanOrEqual(before);
    expect(time(tries[0])).toBeLessThanOrEqual(after);
    expect((await stored(page, story))?.saved).toBe(false);

    // Offline: the reader goes on, and the line comes back much later.
    await context.setOffline(true);
    await page.clock.runFor(61_000);
    await readTo(page, "p20");
    const read = await now(page);
    await page.clock.runFor(61_000);
    await page.clock.fastForward(10 * MINUTE);
    expect((await puts(story)).length, "nothing arrives").toBe(2);
    await plan({ [`PUT ${progress(story)}`]: { status: 204 } });
    await context.setOffline(false);
    await expect.poll(async () => (await puts(story)).length, "as soon as the line is back").toBe(3);
    const last = (await puts(story))[2];
    expect(last.body).toMatchObject({ paragraphId: "p20" });
    expect(Math.abs(time(last) - read)).toBeLessThan(2_000);
    await expect.poll(async () => (await stored(page, story))?.saved).toBe(true);
    await page.clock.runFor(3 * MINUTE);
    expect((await puts(story)).length, "sent is sent").toBe(3);

    // What can never work is not tried for ever.
    await plan({ [`PUT ${progress(story)}`]: { status: 404, code: "catalog.story_not_found" } });
    await readTo(page, "p30");
    await page.clock.runFor(1_100);
    await expect.poll(async () => (await puts(story)).length).toBe(4);
    await page.clock.runFor(5 * MINUTE);
    expect((await puts(story)).length).toBe(4);
  });

  test("closed_offline_and_opened_again", async ({ page, context }) => {
    const story = await newStory();
    await logIn(context, story, state(2, "p50"));
    await plan({ [`PUT ${progress(story)}`]: { status: 503, code: "server.not_ready" } });
    await open(page, story.page(2));
    await expect.poll(() => topOf(page, "p50"), "the place of the other device").toBeLessThan(60);
    await readTo(page, "p20");
    const read = await now(page);
    await page.clock.runFor(1_100);
    await expect.poll(async () => (await puts(story)).length).toBe(1);
    await leave(page);
    await plan({
      [`PUT ${progress(story)}`]: { status: 204 },
      [`GET /api/v1/me/story-state/${story.id}`]: { status: 200, json: state(2, "p20") },
    });
    await page.clock.fastForward(30 * MINUTE);
    const earlier = (await log()).length;
    await open(page, story.page(2));
    await expect.poll(async () => (await log()).slice(earlier).some(({ path }) => path.includes("story-state"))).toBe(true);
    const later = (await log()).slice(earlier).filter(({ path }) => path.startsWith("/api/v1/me/"));
    expect(later.map(({ method }) => method), "first what the server does not know, then the question").toEqual(["PUT", "GET"]);
    expect(later[0].body).toMatchObject({ chapterNumber: 2, paragraphId: "p20" });
    expect(Math.abs(time(later[0]) - read)).toBeLessThan(2_000);
    expect(Math.abs((await topOf(page, "p20")) - 56)).toBeLessThanOrEqual(2);
  });

  test("another_device_read_on", async ({ page, context }) => {
    const story = await newStory();
    await logIn(context, story, state(2, "p50"));
    await open(page, story.page(2));
    await expect(toast(page)).toBeVisible();
    await expect.poll(async () => Math.abs((await topOf(page, "p50")) - 56)).toBeLessThanOrEqual(2);
    await page.clock.runFor(2 * MINUTE);
    await leave(page);
    expect(await puts(story), "opening and looking is no newer place").toEqual([]);

    // The answer is late, and the reader has begun: nobody takes the page out of their hands.
    await page.goto(story.page(1));
    await page.evaluate(() => localStorage.clear());
    let answer = () => {};
    const gate = new Promise<void>((done) => (answer = done));
    await page.route("**/me/story-state/**", async (route) => {
      await gate;
      await route.continue();
    });
    await open(page, story.page(2));
    await readTo(page, "p5");
    const y = await page.evaluate(() => scrollY);
    const answered = page.waitForResponse("**/me/story-state/**");
    answer();
    await answered;
    await page.clock.runFor(1_100);
    await expect.poll(async () => (await puts(story)).at(-1)?.body?.paragraphId).toBe("p5");
    expect(await page.evaluate(() => scrollY)).toBe(y);
  });

  test("two_tabs", async ({ page, context }) => {
    const story = await newStory();
    await logIn(context, story);
    await open(page, story.page(1));
    await readTo(page, "p10");
    await page.clock.runFor(1_100);
    await expect.poll(async () => (await puts(story)).length).toBe(1);

    const second = await context.newPage();
    await second.clock.install({ time: new Date(START.getTime() + 5 * MINUTE) });
    await open(second, story.page(2));
    await readTo(second, "p20");
    await second.clock.runFor(1_100);
    await expect.poll(async () => (await stored(page, story))?.chapterNumber).toBe(2);
    await expect.poll(async () => (await puts(story)).some(({ body }) => body?.chapterNumber === 2)).toBe(true);

    // A reading that is older than the stored one changes nothing, whoever comes last.
    await readTo(page, "p14");
    await page.clock.runFor(1_100);
    expect(await stored(page, story)).toMatchObject({ chapterNumber: 2, paragraphId: "p20" });

    // The first tab was only forgotten: closing it later is no reading.
    await page.clock.fastForward(20 * MINUTE);
    await page.clock.runFor(2 * MINUTE);
    await leave(page);
    expect(await stored(second, story)).toMatchObject({ chapterNumber: 2, paragraphId: "p20" });
    const all = await puts(story);
    const of = (n: number) => all.filter(({ body }) => body?.chapterNumber === n).map(time);
    expect(Math.max(...of(1)), "each message of the first tab is older").toBeLessThan(Math.min(...of(2)));

    // Reading on in a third tab, later: now this is the newest place, although the chapter is smaller.
    const third = await context.newPage();
    await third.clock.install({ time: new Date(START.getTime() + 60 * MINUTE) });
    await open(third, story.page(1));
    await readTo(third, "p15");
    await third.clock.runFor(1_100);
    await expect.poll(async () => (await stored(second, story))?.chapterNumber).toBe(1);
    await leave(second);
    expect(await stored(third, story)).toMatchObject({ chapterNumber: 1, paragraphId: "p15" });
  });

  test("session_that_has_ended", async ({ page, context }) => {
    const story = await newStory();
    await logIn(context, story);
    await plan({
      [`GET /api/v1/me/story-state/${story.id}`]: { status: 401, code: "auth.required" },
      [`PUT ${progress(story)}`]: { status: 401, code: "auth.required" },
    });
    await open(page, story.page(2));
    await readTo(page, "p10");
    await page.clock.runFor(5 * MINUTE);
    await expect.poll(async () => (await stored(page, story))?.paragraphId, "kept in the browser").toBe("p10");
    await readTo(page, "p20");
    await page.clock.runFor(5 * MINUTE);
    await expect.poll(async () => (await stored(page, story))?.paragraphId).toBe("p20");
    expect((await puts(story)).length, "no more questions as a member").toBeLessThanOrEqual(1);
    expect((await stored(page, story))?.saved).toBe(false);
    await expect(page.getByRole("alert")).toHaveCount(0);
  });

  test("new_text_keeps_the_place", async ({ page }) => {
    const story = await newStory();
    await open(page, story.page(2));
    await readTo(page, "p30");
    await leave(page);
    // Published again: 10 paragraphs more in front, and p30 stays.
    const ids = [...Array.from({ length: 10 }, (_, i) => `n${i}`), ...story.ids];
    const other = { ...story };
    await putChapters(other, 3, ids);
    await page.request.post("http://127.0.0.1:3131/api/revalidate", {
      headers: { authorization: "Bearer pack-secret" },
      data: { tags: [`story-chapters:${story.id}`] },
    });
    await open(page, story.page(2));
    await expect(page.locator("#p-n0")).toBeAttached();
    expect(Math.abs((await topOf(page, "p30")) - 56)).toBeLessThanOrEqual(2);
  });
});

test.describe("next", () => {
  /** Lower edge of the window at `part` of the article. */
  const readPart = (page: Page, part: number) =>
    page.evaluate(
      (p) =>
        new Promise<void>((done) => {
          addEventListener("scroll", () => requestAnimationFrame(() => done()), { once: true });
          const box = document.querySelector("article")!.getBoundingClientRect();
          scrollTo({ top: box.top + scrollY + box.height * p - innerHeight, behavior: "instant" });
        }),
      part,
    );

  test("fetched_once_at_70_percent", async ({ page }) => {
    const story = await newStory(3);
    await open(page, story.page(2));
    await readPart(page, 0.69);
    await page.clock.runFor(2_000);
    expect((await requests("GET", story.page(3))).length, "69%").toBe(0);
    await readPart(page, 0.71);
    await expect.poll(async () => (await requests("GET", story.page(3))).length, "71%").toBe(1);
    for (const part of [0.2, 0.9, 0.3, 1]) await readPart(page, part);
    await page.clock.runFor(MINUTE);
    expect((await requests("GET", story.page(3))).length, "one request, not two").toBe(1);
    expect((await requests("GET", story.page(1))).length, "only the next one").toBe(0);
    await open(page, story.page(3));
    await readPart(page, 1);
    await page.clock.runFor(2_000);
    expect((await requests("GET", story.page(4))).length, "the last chapter").toBe(0);
  });

  test("not_on_a_dear_line", async ({ page }) => {
    const silent: string[] = [];
    for (const [line, want] of [
      [{ saveData: true, effectiveType: "4g" }, 0],
      [{ saveData: false, effectiveType: "2g" }, 0],
      [{ saveData: false, effectiveType: "slow-2g" }, 0],
      [{ saveData: false, effectiveType: "3g" }, 1],
    ] as const) {
      const story = await newStory(3);
      await page.addInitScript((connection) => {
        Object.defineProperty(navigator, "connection", { value: connection, configurable: true });
      }, line);
      await open(page, story.page(2));
      await readPart(page, 0.95);
      await page.clock.runFor(5_000);
      await expect.poll(async () => (await requests("GET", story.page(3))).length, JSON.stringify(line)).toBe(want);
      if (want === 0) silent.push(story.page(3));
    }
    // The last round had its request: one that came late in the others would be here by now.
    for (const url of silent) expect((await requests("GET", url)).length, url).toBe(0);
  });
});

test.describe("touch", () => {
  type Stroke = { from: [number, number]; to: [number, number]; ms: number; fingers?: number };
  const stroke = (page: Page, { from, to, ms, fingers = 1 }: Stroke) =>
    page.evaluate(
      ({ from, to, ms, fingers }) => {
        const target = document.elementFromPoint(...from) ?? document.body;
        const send = (type: string, [clientX, clientY]: [number, number], time: number, held: boolean) => {
          const all = Array.from({ length: fingers }, (_, identifier) => new Touch({ identifier, target, clientX: clientX + identifier * 30, clientY }));
          const event = new TouchEvent(type, {
            bubbles: true, cancelable: true, touches: held ? all : [], targetTouches: held ? all : [], changedTouches: all,
          });
          Object.defineProperty(event, "timeStamp", { value: 1_000 + time });
          target.dispatchEvent(event);
        };
        send("touchstart", from, 0, true);
        send("touchmove", to, ms / 2, true);
        send("touchend", to, ms, false);
      },
      { from, to, ms, fingers },
    );
  const now = (page: Page) => new URL(page.url()).pathname;

  test("swipe_turns_the_page_once", async ({ page }) => {
    const story = await newStory(3);
    await open(page, story.page(2));
    await readTo(page, "p10");
    const left: Stroke = { from: [250, 400], to: [150, 410], ms: 200 };
    for (const [name, no] of [
      ["too short", { ...left, to: [171, 400] }],
      ["too slow", { ...left, ms: 601 }],
      ["too steep", { ...left, to: [150, 450] }],
      ["from the edge", { ...left, from: [345, 400] }],
      ["two fingers", { ...left, fingers: 2 }],
    ] as [string, Stroke][]) {
      await stroke(page, no);
      expect(now(page), name).toBe(story.page(2));
    }
    await page.evaluate(() => getSelection()!.selectAllChildren(document.getElementById("p-p10")!));
    await stroke(page, left);
    await page.evaluate(() => getSelection()!.removeAllRanges());
    expect((await requests("GET", story.page(3))).length, "none of these").toBe(0);

    await stroke(page, left);
    await expect(page).toHaveURL(story.page(3));
    expect((await requests("GET", story.page(3))).length, "once").toBe(1);
    await ready(page);
    await stroke(page, left); // the last chapter
    await stroke(page, { from: [150, 400], to: [250, 400], ms: 200 });
    await expect(page).toHaveURL(story.page(2));
    expect((await requests("GET", story.page(4))).length).toBe(0);
  });

  test("taps_show_the_bars_and_turn_only_if_wanted", async ({ page }) => {
    const story = await newStory(3);
    await open(page, story.page(2));
    await readTo(page, "p10");
    const link = page.getByRole("navigation", { name: "Thanh đọc", exact: true }).getByRole("link", { name: /^Kiếm/ });
    await expect(link).not.toBeInViewport();
    await page.touchscreen.tap(180, 400);
    await expect(link).toBeInViewport();
    await page.touchscreen.tap(180, 400);
    await expect(link).not.toBeInViewport();
    await page.touchscreen.tap(350, 400);
    await page.touchscreen.tap(10, 400);
    await expect(link, "the sides do nothing").not.toBeInViewport();
    expect(now(page)).toBe(story.page(2));
    await page.evaluate(() => localStorage.setItem("vc_reader", JSON.stringify({ edgeTap: true })));
    await open(page, story.page(2));
    await page.touchscreen.tap(350, 400);
    await expect(page).toHaveURL(story.page(3));
    await ready(page);
    await page.touchscreen.tap(10, 400);
    await expect(page).toHaveURL(story.page(2));
  });
});
