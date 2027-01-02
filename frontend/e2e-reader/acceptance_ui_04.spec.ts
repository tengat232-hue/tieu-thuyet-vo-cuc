/**
 * Acceptance tests for UI-04: the reader on the production build, in three browsers.
 * Written by claude-test-author (ADR-048). PROTECTED: a module branch must not change this file.
 */
import AxeBuilder from "@axe-core/playwright";
import { expect, test, type Page } from "@playwright/test";
import { SETTINGS_SCRIPT, SETTINGS_SCRIPT_HASH } from "../src/features/reader-settings/settings-script";
import { log, newStory, open, plan, policy, readTo, ready, requests, reset, topOf, unplanned } from "./reader";

const top = (page: Page) => page.getByRole("navigation", { name: "Thanh đọc", exact: true });
const bottom = (page: Page) => page.getByRole("navigation", { name: "Chuyển chương", exact: true });
const end = (page: Page) => page.getByRole("navigation", { name: "Cuối chương", exact: true });
const settings = (page: Page) => page.getByRole("dialog", { name: "Cài đặt đọc" });
const list = (page: Page) => page.getByRole("dialog", { name: "Mục lục" });
const openSettings = async (page: Page) => {
  // With the key: WebKit gives no focus to what is clicked, and closing returns the focus.
  await top(page).getByRole("button", { name: "Cài đặt đọc" }).press("Enter");
  await expect(settings(page)).toBeVisible();
};
const store = (page: Page, value: unknown) =>
  page.addInitScript((raw) => localStorage.setItem("vc_reader", raw), JSON.stringify(value));

const look = (page: Page) =>
  page.evaluate(() => {
    const p = getComputedStyle(document.querySelector("p[data-pid]")!);
    return {
      page: getComputedStyle(document.body).backgroundColor,
      text: p.color,
      size: p.fontSize,
      line: p.lineHeight,
      align: p.textAlign,
      font: p.fontFamily,
    };
  });
const NIGHT = { page: "rgb(20, 24, 27)", text: "rgb(214, 211, 204)" };
const SEPIA = { page: "rgb(244, 236, 216)", text: "rgb(59, 47, 32)" };
const PAPER = { page: "rgb(243, 239, 230)", text: "rgb(20, 24, 27)" };

const rows = (slug: string, from: number, to: number, nextCursor: string | null) => ({
  [`GET /api/v1/stories/${slug}/chapters${from === 1 ? "" : `?cursor=from${from}`}`]: {
    status: 200,
    json: {
      items: Array.from({ length: to - from + 1 }, (_, i) => ({
        id: `01940000-0000-7000-8000-${String(from + i).padStart(12, "0")}`,
        number: from + i,
        title: `Tên <i>${from + i}</i>`,
        publishedAt: "2026-12-20T10:00:00Z",
        wordCount: 3000,
      })),
      nextCursor,
    },
  },
});

test.beforeEach(reset);
test.afterEach(async () => {
  expect(await unplanned(), "requests that nobody planned").toEqual([]);
});

test.describe("settings", () => {
  test("first_frame_has_the_right_theme", async ({ page }) => {
    const story = await newStory();
    await store(page, { theme: "night", size: 24, line: 2, align: "justify", font: "sans" });
    // Every picture from the first paragraph on.
    await page.addInitScript(() => {
      const seen = new Set<string>();
      Object.assign(window, { seen });
      const look = () => {
        const p = document.querySelector("p[data-pid]");
        if (p) seen.add(`${getComputedStyle(document.body).backgroundColor} ${getComputedStyle(p).fontSize}`);
        requestAnimationFrame(look);
      };
      requestAnimationFrame(look);
    });
    await open(page, story.page(2));
    expect(await page.evaluate(() => [...(window as unknown as { seen: Set<string> }).seen])).toEqual([`${NIGHT.page} 24px`]);
    expect(await look(page)).toMatchObject({ ...NIGHT, size: "24px", line: "48px", align: "justify" });
    expect((await look(page)).font).toMatch(/^"?Be Vietnam Pro/);
  });

  test("only_the_hash_of_the_script_is_needed", async ({ page }) => {
    const story = await newStory();
    // No script of the page runs but this one: what is seen now, no later script has repaired.
    await policy(`script-src '${SETTINGS_SCRIPT_HASH}'`);
    await store(page, { theme: "sepia", size: 26 });
    await page.goto(story.page(2));
    expect(await look(page)).toMatchObject({ ...SEPIA, size: "26px" });
    await expect(page.locator("html")).not.toHaveAttribute("data-reader-ready");

    // The same text on every page, and nothing of the person in it.
    for (const n of [1, 2]) {
      const html = await (await page.request.get(story.page(n), { headers: { cookie: "vc_li=1; vc_reader=night" } })).text();
      expect(html.split(`>${SETTINGS_SCRIPT}</script>`).length, `chapter ${n}`).toBe(2);
      expect(html.indexOf(SETTINGS_SCRIPT), "before the text").toBeLessThan(html.indexOf("<p "));
      expect(html).not.toMatch(/data-theme="|--reader-size:/);
    }
  });

  test("system_theme_and_no_storage", async ({ page }) => {
    const story = await newStory();
    const broken: string[] = [];
    page.on("pageerror", (error) => broken.push(String(error)));
    await page.addInitScript(() => {
      for (const name of ["getItem", "setItem", "removeItem", "key"] as const) {
        Object.defineProperty(Storage.prototype, name, {
          value: () => {
            throw new DOMException("denied", "SecurityError");
          },
        });
      }
    });
    await page.emulateMedia({ colorScheme: "dark" });
    await open(page, story.page(2));
    expect(await look(page)).toMatchObject({ ...NIGHT, size: "18px", line: "31.5px" });
    await openSettings(page);
    await settings(page).getByRole("radio", { name: "Sáng" }).check();
    await expect.poll(async () => (await look(page)).page).toBe(PAPER.page);
    await settings(page).getByRole("button", { name: "Tăng cỡ chữ" }).click();
    expect((await look(page)).size).toBe("19px");
    expect(broken).toEqual([]);
  });

  test("every_control_works_and_stays", async ({ page }) => {
    const story = await newStory();
    await page.emulateMedia({ colorScheme: "light", reducedMotion: "reduce" });
    await open(page, story.page(2));
    expect(await look(page)).toMatchObject({ ...PAPER, size: "18px", line: "31.5px" });
    await openSettings(page);
    const choose = (group: string, name: string) =>
      settings(page).getByRole("group", { name: group }).getByRole("radio", { name }).check();
    const size = settings(page).getByRole("slider", { name: "Cỡ chữ" });
    await expect(size).toHaveAttribute("min", "16");
    await expect(size).toHaveAttribute("max", "26");
    await size.focus();
    for (let i = 0; i < 10; i += 1) await page.keyboard.press("ArrowRight");
    await expect(size).toHaveValue("26");
    await expect(settings(page).getByRole("button", { name: "Tăng cỡ chữ" })).toBeDisabled();
    await settings(page).getByRole("button", { name: "Giảm cỡ chữ" }).click();
    await choose("Giãn dòng", "1,5");
    await choose("Phông chữ", "Be Vietnam Pro");
    await choose("Nền", "Giấy cũ");
    await choose("Căn lề", "Đều");
    await settings(page).getByRole("switch", { name: "Chạm cạnh để chuyển chương" }).click();
    await page.evaluate(() => {
      addEventListener("vc:reader-settings", () => {
        document.title = `comments ${document.documentElement.dataset.readerComments}`;
      });
    });
    await settings(page).getByRole("switch", { name: "Hiện bình luận theo đoạn" }).click();
    await expect(page, "the comments of UI-05 hear of it, when the page already says so").toHaveTitle("comments off");
    const want = { ...SEPIA, size: "25px", line: "37.5px", align: "justify" };
    expect(await look(page)).toMatchObject(want);
    await expect(page.locator("html")).toHaveAttribute("data-reader-comments", "off");
    expect(await page.evaluate(() => JSON.parse(localStorage.getItem("vc_reader")!) as unknown)).toEqual({
      size: 25, line: 1.5, width: 680, font: "sans", theme: "sepia", align: "justify", edgeTap: true, comments: false,
    });
    await page.keyboard.press("Escape");
    await expect(settings(page)).toBeHidden();
    await expect(top(page).getByRole("button", { name: "Cài đặt đọc" })).toBeFocused();
    await open(page, story.page(3));
    expect(await look(page), "in the next chapter").toMatchObject(want);
  });

  test("width_on_a_laptop_only", async ({ page }) => {
    const story = await newStory();
    await open(page, story.page(2));
    const width = () => page.locator("#p-p1").evaluate((p) => p.getBoundingClientRect().width);
    const laptop = page.viewportSize()!.width > 1000;
    await openSettings(page);
    const group = settings(page).getByRole("group", { name: "Độ rộng" });
    if (laptop) expect(await width()).toBe(680);
    await expect(group).toBeVisible({ visible: laptop });
    for (const [name, px] of laptop ? ([["Hẹp", 560], ["Rộng", 800], ["Vừa", 680]] as const) : []) {
      await group.getByRole("radio", { name }).check();
      await expect.poll(width, name).toBe(px);
    }
    expect(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth)).toBeLessThanOrEqual(0);
  });

  test("change_keeps_the_place", async ({ page }) => {
    const story = await newStory();
    await open(page, story.page(2));
    await readTo(page, "p30");
    const before = await topOf(page, "p30");
    expect(Math.abs(before - 40)).toBeLessThanOrEqual(1);
    await openSettings(page);
    expect(Math.abs((await topOf(page, "p30")) - before), "opening the settings moves nothing").toBeLessThanOrEqual(1);
    for (const [name, times, size] of [["Tăng cỡ chữ", 8, "26px"], ["Giảm cỡ chữ", 10, "16px"]] as const) {
      const moved = await settings(page)
        .getByRole("button", { name })
        .evaluate(async (button: HTMLButtonElement, n) => {
          const p = document.getElementById("p-p30")!;
          const start = p.getBoundingClientRect().top;
          const painted = () =>
            new Promise<void>((done) =>
              requestAnimationFrame(() => {
                const { port1, port2 } = new MessageChannel();
                port1.onmessage = () => done();
                port2.postMessage(0);
              }),
            );
          let most = 0;
          for (let i = 0; i < n; i += 1) {
            button.click();
            await painted();
            most = Math.max(most, Math.abs(p.getBoundingClientRect().top - start));
          }
          return most;
        }, times);
      expect((await look(page)).size, name).toBe(size);
      expect(moved, `${name}: in every picture on the way`).toBeLessThanOrEqual(1);
    }
    for (const [group, choice] of [["Giãn dòng", "2"], ["Phông chữ", "Be Vietnam Pro"]] as const) {
      await settings(page).getByRole("group", { name: group }).getByRole("radio", { name: choice }).check();
      await expect.poll(async () => Math.abs((await topOf(page, "p30")) - before), group).toBeLessThanOrEqual(1);
    }
    await page.keyboard.press("Escape");
    await expect(settings(page)).toBeHidden();
    const { width, height } = page.viewportSize()!;
    for (const turned of [{ width: height, height: width }, { width, height }]) {
      await page.setViewportSize(turned);
      await expect
        .poll(async () => Math.abs((await topOf(page, "p30")) - before), `turned to ${turned.width} px`)
        .toBeLessThanOrEqual(1);
    }
  });
});

test.describe("page", () => {
  test("nothing_jumps_when_scripts_start", async ({ page }) => {
    const story = await newStory();
    let run = () => {};
    const gate = new Promise<void>((done) => (run = done));
    await page.route("**/_next/static/**/*.js*", async (route) => {
      await gate;
      await route.continue();
    });
    await page.goto(story.page(2), { waitUntil: "commit" });
    await expect(page.locator("#p-p60")).toBeAttached();
    const places = () =>
      page.evaluate(async () => {
        const sheets = [...document.querySelectorAll<HTMLLinkElement>('link[rel="stylesheet"]')];
        await Promise.all(
          sheets.map((link) => link.sheet || new Promise((done) => link.addEventListener("load", done, { once: true }))),
        );
        await document.fonts.ready;
        return [...document.querySelectorAll("h1, p[data-pid]")].map((el) => {
          const { left, top: y, width, height } = el.getBoundingClientRect();
          return [left + scrollX, y + scrollY, width, height].map(Math.round).join(" ");
        });
      });
    const first = await places();
    expect(first.length).toBe(61);
    run();
    await ready(page);
    expect(await places()).toEqual(first);
  });

  test("reads_without_script", async ({ browser, baseURL }, info) => {
    const story = await newStory(3);
    const context = await browser.newContext({ javaScriptEnabled: false, viewport: info.project.use.viewport, baseURL });
    const page = await context.newPage();
    await page.goto(story.page(1));
    await expect(page.locator("#p-p1")).toBeVisible();
    await expect(end(page).getByRole("link", { name: /^Chương trước/ })).toHaveCount(0);
    for (const n of [2, 3]) {
      await end(page).getByRole("link", { name: /^Chương sau/ }).click();
      await expect(page).toHaveURL(story.page(n));
    }
    await expect(page.getByRole("link", { name: /^Chương sau/ }), "the last chapter").toHaveCount(0);
    await expect(end(page)).toContainText("Hết chương mới nhất");
    await end(page).getByRole("link", { name: /^Chương trước/ }).click();
    await expect(page).toHaveURL(story.page(2));
    for (const link of [end(page).getByRole("link", { name: "Mục lục" }), top(page).getByRole("link", { name: "Mục lục" })]) {
      await expect(link, "without script the list is that of the story page").toHaveAttribute("href", `/truyen/${story.slug}`);
    }
    await context.close();
  });

  test("bars_hide_and_come_back", async ({ page }) => {
    const story = await newStory();
    await open(page, story.page(2));
    const story_link = top(page).getByRole("link", { name: /^Kiếm <b>Tôn/ });
    await expect(story_link).toHaveAttribute("href", `/truyen/${story.slug}`);
    await expect(story_link).toBeInViewport();
    const by = (dy: number) =>
      page.evaluate(
        (d) =>
          new Promise<void>((done) => {
            addEventListener("scroll", () => requestAnimationFrame(() => done()), { once: true });
            scrollBy({ top: d, behavior: "instant" });
          }),
        dy,
      );
    await by(400);
    await expect(story_link).not.toBeInViewport();
    await expect(bottom(page).getByRole("link", { name: /^Chương sau/ })).not.toBeInViewport();
    const y = await topOf(page, "p10");
    await by(-60);
    await expect(story_link).toBeInViewport();
    expect(Math.round((await topOf(page, "p10")) - y), "bars lie over the text and never push it").toBe(60);
    await by(200);
    await expect(story_link).not.toBeInViewport();
    await story_link.focus();
    await expect(story_link, "hidden, but there for the keyboard").toBeInViewport();
  });

  test("arrow_keys_turn_the_page_once", async ({ page }) => {
    const story = await newStory(3);
    await open(page, story.page(1));
    const now = () => new URL(page.url()).pathname;
    await page.keyboard.press("ArrowLeft"); // the first chapter has none before it
    await openSettings(page);
    await settings(page).getByRole("slider", { name: "Cỡ chữ" }).press("ArrowRight");
    await settings(page).getByRole("button", { name: "Đóng" }).press("ArrowRight");
    await page.keyboard.press("Escape");
    await expect(settings(page)).toBeHidden();
    expect(now(), "nothing of this turned the page").toBe(story.page(1));
    for (const n of [2, 3]) {
      await page.keyboard.press("ArrowRight");
      await expect(page).toHaveURL(story.page(n));
      await ready(page);
    }
    await page.keyboard.press("ArrowRight"); // the last one
    await page.keyboard.press("ArrowLeft");
    await expect(page).toHaveURL(story.page(2));
    expect((await requests("GET", story.page(4))).length + (await requests("GET", story.page(0))).length).toBe(0);
  });

  test("list_is_loaded_when_opened", async ({ page }) => {
    const story = await newStory(3);
    const route = `GET /api/v1/stories/${story.slug}/chapters`;
    await plan({ [route]: { status: 503, code: "server.not_ready" } });
    await open(page, story.page(2));
    const html = await (await page.request.get(story.page(2))).text();
    const scripts = async () => [...new Set((await log()).map(({ path }) => path).filter((path) => path.endsWith(".js")))];
    await page.waitForLoadState("networkidle");
    const early = await scripts();
    expect(early.length).toBeGreaterThan(0);
    expect(early.filter((path) => !html.includes(path)), "a guest loads no script that the HTML does not name").toEqual([]);
    expect((await requests("GET", route.slice(4))).length).toBe(0);

    const opener = top(page).getByRole("link", { name: "Mục lục" });
    await opener.press("Enter");
    await expect(list(page).getByRole("alert")).toBeVisible();
    expect((await scripts()).length, "the code of the list comes now").toBeGreaterThan(early.length);
    await plan({ ...rows(story.slug, 1, 1000, "from1001"), ...rows(story.slug, 1001, 1500, null) });
    await list(page).getByRole("button", { name: "Thử lại" }).click();
    const current = list(page).getByRole("link", { name: /^Chương 2: Tên <i>2<\/i>/ });
    await expect(current).toHaveAttribute("aria-current", "page");
    await expect(current).toBeInViewport();
    await expect(current).toHaveAttribute("href", story.page(2));
    await expect(list(page).getByRole("link")).toHaveCount(1000);
    await list(page).getByRole("button", { name: "Xem thêm" }).click();
    await expect(list(page).getByRole("link")).toHaveCount(1500);
    await expect(list(page).getByRole("button", { name: "Xem thêm" })).toHaveCount(0);
    expect((await requests("GET", route.slice(4))).map(({ query }) => query)).toEqual([
      { limit: "1000" }, { limit: "1000" }, { limit: "1000", cursor: "from1001" },
    ]);
    await page.keyboard.press("Escape");
    await expect(list(page)).toBeHidden();
    await expect(opener).toBeFocused();
    await opener.click();
    await expect(list(page).getByRole("link").first()).toBeVisible();
    expect((await requests("GET", route.slice(4))).length, "opened again: not asked again").toBe(3);
    const number = list(page).getByRole("spinbutton", { name: "Số chương" });
    for (const wrong of ["", "0", "1.5", "100001"]) {
      await number.fill(wrong);
      await number.press("Enter");
    }
    expect(new URL(page.url()).pathname).toBe(story.page(2));
    await number.fill("3");
    await number.press("Enter");
    await expect(page).toHaveURL(story.page(3));
  });

  test("axe_and_360_px", async ({ page }) => {
    const story = await newStory();
    await plan(rows(story.slug, 1, 50, null));
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto(story.page(2));
    for (const theme of ["light", "sepia", "night"]) {
      await page.evaluate((t) => localStorage.setItem("vc_reader", JSON.stringify({ theme: t, size: 26 })), theme);
      await open(page, story.page(2));
      const check = async (state: string) => {
        const { violations } = await new AxeBuilder({ page }).analyze();
        const found = violations.flatMap((v) => v.nodes.map((n) => `${v.id}: ${n.target.join(" ")} ${n.failureSummary}`));
        expect(found, `${theme}: ${state}`).toEqual([]);
        expect(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth), `${theme}: ${state}`).toBeLessThanOrEqual(0);
        expect(await page.evaluate(() => document.getAnimations().filter((a) => Number(a.effect?.getTiming().duration) > 1).length)).toBe(0);
      };
      await check("page");
      await openSettings(page);
      await check("settings");
      await page.keyboard.press("Escape");
      await top(page).getByRole("link", { name: "Mục lục" }).click();
      await expect(list(page).getByRole("link")).toHaveCount(50);
      await check("list");
      await page.keyboard.press("Escape");
    }
    await expect(page.getByRole("progressbar", { name: "Đã đọc" })).toHaveAttribute("aria-valuenow", /^\d+$/);
    await expect(page.getByRole("main")).toHaveCount(1);
    await expect(page.getByRole("heading", { level: 1 })).toHaveCount(1);
  });
});
