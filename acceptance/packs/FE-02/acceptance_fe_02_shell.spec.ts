/**
 * Acceptance tests for FE-02: the frame of the public pages on the production build.
 * Written by claude-test-author (ADR-048). PROTECTED: a module branch must not change this file.
 */
import { readFileSync } from "node:fs";
import path from "node:path";
import AxeBuilder from "@axe-core/playwright";
import { expect, test, type Page } from "@playwright/test";
import { calls, get, makeStory, mockState, revalidate, setMock, storyApi, storyPage, uniqueSlug, WEB } from "./harness";

const BANNER = "/api/v1/announcement";
const NAME = `Bình <b>Đọc</b> ${"W".repeat(60)}`;
const me = (displayName: string, capabilities: string[] = []) => ({
  id: "01940000-0000-7000-8000-00000000000b", handle: "binh", displayName, bio: "", capabilities,
  roles: ["reader"], mfaEnabled: false, verified: true,
});
const PHONE = { width: 360, height: 740 };
const LAPTOP = { width: 1440, height: 900 };

/** Next.js cuts its data into pieces as they come; where it cuts says nothing about the page. */
const joined = (html: string) => html.replaceAll(/"\]\)<\/script><script>self\.__next_f\.push\(\[1,"/g, "");

async function newStory(title?: string) {
  const story = makeStory(uniqueSlug("khung"), [1, 2]);
  if (title) story.title = title;
  await setMock({ responses: { [storyApi(story.slug)]: story } });
  return story;
}

/** The API of the browser. A request that nobody planned fails the test. */
async function browserSide(page: Page, answers: Record<string, () => { status: number; json?: unknown } | Promise<{ status: number; json?: unknown }>>) {
  const asked: string[] = [];
  const unplanned: string[] = [];
  await page.route("**/api/v1/**", async (route) => {
    const key = `${route.request().method()} ${new URL(route.request().url()).pathname}`;
    asked.push(key);
    const answer = answers[key];
    if (!answer) {
      unplanned.push(key);
      return route.fulfill({ status: 500, json: {} });
    }
    const { status, json } = await answer();
    return route.fulfill(json === undefined ? { status } : { status, json });
  });
  return { asked, unplanned };
}

/** Opens a page, but its scripts run only after `run()`: so the first picture can be measured. */
async function openBeforeScripts(page: Page, url: string) {
  let run = () => {};
  const gate = new Promise<void>((open) => (run = open));
  await page.route("**/_next/static/**/*.js*", async (route) => {
    await gate;
    await route.continue();
  });
  await page.goto(url, { waitUntil: "commit" });
  await expect(page.getByRole("contentinfo")).toBeAttached();
  await page.evaluate(async () => {
    await Promise.all([...document.querySelectorAll<HTMLLinkElement>('link[rel="stylesheet"]')].map((link) =>
      link.sheet ? null : new Promise((done) => link.addEventListener("load", done, { once: true })),
    ));
    await document.fonts.ready;
    const all = [...document.querySelectorAll<HTMLElement>("header, header a, header form, main, main *, footer, footer a")];
    const place = (el: HTMLElement) => {
      const box = el.getBoundingClientRect();
      return [box.left + scrollX, box.top + scrollY, box.width, box.height].map(Math.round).join(" ");
    };
    const first = new Map(all.filter((el) => el.getBoundingClientRect().height > 0).map((el) => [el, place(el)]));
    Object.assign(window, {
      moved: () =>
        [...first]
          .filter(([el, before]) => el.isConnected && el.getBoundingClientRect().height > 0 && place(el) !== before)
          .map(([el, before]) => `${el.tagName} ${el.textContent?.slice(0, 20)}: ${before} -> ${place(el)}`),
      kept: () => [...first.keys()].filter((el) => el.isConnected).length,
    });
  });
  const moved = () => page.evaluate(() => (window as unknown as { moved(): string[] }).moved());
  const kept = () => page.evaluate(() => (window as unknown as { kept(): number }).kept());
  return { run, moved, kept };
}

const logIn = (page: Page) => page.context().addCookies([{ name: "vc_li", value: "1", domain: "127.0.0.1", path: "/" }]);

test.describe("shell", () => {
  test.afterAll(async () => {
    await setMock({ remove: [BANNER, "/api/v1/me"], down: false });
    await revalidate("announcement");
  });

  test("same_html_for_members", async () => {
    const story = await newStory();
    // If the server asked who is there, it would get an answer, and the name would be in the page.
    await setMock({ responses: { "/api/v1/me": me("Tên-Riêng-Bình") } });
    const people = ["binh", "an"].map(
      (name) => `__Host-vc_session=bimat7431-${name}; vc_li=1; __Host-vc_csrf=bimat7432-${name}; __Host-vc_dev2=bimat7433-${name}`,
    );
    const visit = async (url: string, cookie?: string) => {
      const res = await fetch(`${WEB}${url}`, { headers: cookie ? { cookie } : {}, redirect: "manual" });
      const html = await res.text();
      expect(res.headers.get("set-cookie"), url).toBeNull();
      expect(res.headers.get("vary") ?? "", url).not.toMatch(/cookie|\*/i);
      expect(html, url).not.toMatch(/Tên-Riêng|bimat743/);
      return { status: res.status, html, cache: res.headers.get("cache-control") };
    };
    const cookiesBefore = (await mockState()).cookies;

    // Every public page there is, also those that later modules add.
    const manifest = JSON.parse(
      readFileSync(path.join(process.cwd(), ".next", "app-path-routes-manifest.json"), "utf8"),
    ) as Record<string, string>;
    const pages = Object.entries(manifest)
      .filter(([entry]) => entry === "/page" || /^\/\((public|reader|auth)\)\/(.*\/)?page$/.test(entry))
      .map(([, route]) => route.replace("[story]", story.slug).replace("[chapter]", "chuong-1").replaceAll(/\[[^\]]+\]/g, "khong-co"));
    expect(pages).toEqual(expect.arrayContaining(["/", storyPage(story.slug)]));
    for (const url of pages) {
      const guest = await visit(url);
      for (const cookie of people) {
        const member = await visit(url, cookie);
        expect(member.status, url).toBe(guest.status);
        if (guest.status < 500) expect(joined(member.html) === joined(guest.html), `${url} is the same for everybody`).toBe(true);
      }
    }

    // Made for a member first: this copy is what all guests get afterwards.
    const url = storyPage(story.slug);
    const before = await visit(url);
    expect(before.status).toBe(200);
    expect(before.html).toContain("</footer>");
    await revalidate(`story:${story.id}`);
    const asked = await calls(storyApi(story.slug));
    const made = await visit(url, people[0]);
    expect(await calls(storyApi(story.slug)), "this visit made the page").toBe(asked + 1);
    expect(joined(made.html) === joined(before.html), "made for a member, equal to the one made for a guest").toBe(true);
    for (const cookie of [undefined, people[1]]) {
      const stored = await visit(url, cookie);
      expect(stored.html === made.html, "from the store, byte for byte").toBe(true);
      expect(stored.cache, "still a page for the shared store").toMatch(/s-maxage=300\b/);
    }
    expect(await calls("/api/v1/me")).toBe(0);
    expect((await mockState()).cookies, "no cookie goes on to the API").toBe(cookiesBefore);
  });

  test("links_work_without_javascript", async ({ browser, baseURL }) => {
    const story = await newStory();
    for (const viewport of [PHONE, LAPTOP]) {
      const context = await browser.newContext({ javaScriptEnabled: false, viewport, baseURL });
      const page = await context.newPage();
      await page.goto(storyPage(story.slug));
      const visible = async (name: string) => {
        const links = page.getByRole("navigation", { name, exact: true }).getByRole("link");
        return links.evaluateAll((all) => all.map((a) => [a.textContent?.trim(), a.getAttribute("href")]));
      };
      if (viewport === LAPTOP) {
        expect(await visible("Chính")).toEqual([["Trang chủ", "/"], ["Thể loại", "/the-loai"], ["Bảng xếp hạng", "/bang-xep-hang/hot"]]);
        await expect(page.getByRole("banner").getByRole("link", { name: "Viết truyện" })).toHaveAttribute("href", "/studio");
        await expect(page.getByRole("navigation", { name: "Thanh dưới" })).toHaveCount(0);
        await page.getByRole("searchbox", { name: "Tìm truyện" }).fill("kiếm & tôn");
        await page.keyboard.press("Enter");
        await page.waitForURL((url) => url.pathname === "/tim-kiem" && url.searchParams.get("q") === "kiếm & tôn");
        await page.goto(storyPage(story.slug));
      } else {
        expect(await visible("Thanh dưới")).toEqual([["Trang chủ", "/"], ["Thể loại", "/the-loai"], ["Tủ sách", "/tu-sach"], ["Tôi", "/tai-khoan"]]);
        await expect(page.getByRole("navigation", { name: "Chính" })).toHaveCount(0);
      }
      const footer = page.getByRole("contentinfo");
      for (const [name, href] of [["Điều khoản", "/dieu-khoan"], ["Quyền riêng tư", "/quyen-rieng-tu"], ["Bản quyền", "/ban-quyen"]]) {
        await expect(footer.getByRole("link", { name })).toHaveAttribute("href", href);
      }
      await expect(page.getByRole("banner").getByRole("link", { name: "Đăng nhập" })).toHaveAttribute("href", "/dang-nhap");
      // The pages before this module count every `li` and every `h1` as their own (M0-15, M0-35).
      await expect(page.locator("header li, footer li, nav li, header h1, footer h1")).toHaveCount(0);
      await expect(page.locator("main")).toHaveCount(1);
      await expect(page.locator("h1")).toHaveCount(1);

      // The first Tab stop jumps over the frame.
      await page.keyboard.press("Tab");
      const skip = page.getByRole("link", { name: "Đến nội dung" });
      await expect(skip).toBeFocused();
      await expect(skip).toBeInViewport();
      const target = await skip.getAttribute("href");
      expect(target).toBe("#noi-dung");
      await expect(page.locator("#noi-dung").locator("h1")).toHaveCount(1);

      const home = page.getByRole("banner").getByRole("link", { name: "Tiểu Thuyết Vô Cực" });
      await home.click();
      await page.waitForURL((url) => url.pathname === "/");
      await context.close();
    }
  });

  test("session_arrives_without_a_jump", async ({ page }) => {
    const errors: string[] = [];
    page.on("pageerror", (error) => errors.push(error.message));
    await page.emulateMedia({ reducedMotion: "reduce" });
    // `__Host-` cookies need https; the page sees this one as if it had been set.
    await page.addInitScript(() => {
      const real = Object.getOwnPropertyDescriptor(Document.prototype, "cookie");
      Object.defineProperty(Document.prototype, "cookie", {
        configurable: true,
        get() {
          return [real?.get?.call(this), "__Host-vc_csrf=token-1"].filter(Boolean).join("; ");
        },
        set(line: string) {
          real?.set?.call(this, line);
        },
      });
    });
    const story = await newStory();
    const url = storyPage(story.slug);
    let answerMe = () => {};
    let held: Promise<void> = Promise.resolve();
    let logout = 503;
    const tokens: (string | undefined)[] = [];
    const { asked, unplanned } = await browserSide(page, {
      "GET /api/v1/me": async () => {
        await held;
        return { status: 200, json: me(NAME, ["story.create", "moderation.queue.view"]) };
      },
      "GET /api/v1/me/notifications/unread-count": () => ({ status: 200, json: { count: 120 } }),
      "GET /api/v1/auth/csrf": () => ({ status: 204 }),
      "POST /api/v1/auth/logout": () =>
        logout === 204 ? { status: 204 } : { status: 503, json: { error: { code: "server.busy", message: "x", requestId: "r" } } },
    });
    page.on("request", (request) => {
      if (request.url().endsWith("/auth/logout")) tokens.push(request.headers()["x-csrf-token"]);
    });
    const header = page.getByRole("banner");

    for (const viewport of [PHONE, LAPTOP]) {
      await page.setViewportSize(viewport);

      // A guest: nothing is asked, nothing moves, no script is loaded that the page does not name.
      await page.context().clearCookies();
      asked.length = 0;
      const html = (await get(url)).html;
      const scripts: string[] = [];
      const note = (request: { url(): string }) => {
        const { pathname } = new URL(request.url());
        if (pathname.endsWith(".js")) scripts.push(pathname);
      };
      page.on("request", note);
      const guest = await openBeforeScripts(page, url);
      guest.run();
      await expect(header.getByRole("link", { name: "Đăng nhập" })).toHaveAttribute("href", `/dang-nhap?tiep=${encodeURIComponent(url)}`);
      await page.waitForLoadState("networkidle");
      expect(await guest.moved()).toEqual([]);
      expect(asked, "a guest asks for nothing personal").toEqual([]);
      expect(scripts.filter((file) => !html.includes(file) && !html.includes(decodeURIComponent(file))), "scripts only for members").toEqual([]);
      page.off("request", note);
      await page.unroute("**/_next/static/**/*.js*");

      // A member, with a slow answer.
      await logIn(page);
      held = new Promise((open) => (answerMe = open));
      const member = await openBeforeScripts(page, url);
      const total = await member.kept();
      member.run();
      await expect.poll(() => asked).toContain("GET /api/v1/me");
      await expect(header.getByRole("link", { name: "Đăng nhập" }), "a member is never asked to log in").toHaveCount(0);
      expect(await member.moved()).toEqual([]);
      answerMe();
      const button = header.getByRole("button", { name: `Tài khoản: ${NAME}`, exact: true });
      await expect(button).toBeVisible();
      await expect(header.getByRole("link", { name: /Thông báo.*120 thông báo mới/ })).toHaveAttribute("href", "/thong-bao");
      expect(await member.moved(), "nothing moves when the session arrives").toEqual([]);
      expect(await member.kept(), "the page was not drawn anew").toBeGreaterThanOrEqual(total - 3);
      expect(asked.filter((key) => key === "GET /api/v1/me").length).toBe(1);
      await page.unroute("**/_next/static/**/*.js*");

      // The menu with the keyboard.
      await expect(button).toHaveAttribute("aria-expanded", "false");
      await button.focus();
      await page.keyboard.press("Enter");
      await expect(button).toHaveAttribute("aria-expanded", "true");
      const menu = page.getByRole("navigation", { name: "Tài khoản", exact: true });
      const links = await menu.getByRole("link").evaluateAll((all) => all.map((a) => [a.textContent?.trim(), a.getAttribute("href")]));
      expect(links, "only what this person may open").toEqual([
        ["Tủ sách", "/tu-sach"], ["Thông báo", "/thong-bao"], ["Tài khoản", "/tai-khoan"], ["Studio", "/studio"], ["Kiểm duyệt", "/kiem-duyet"],
      ]);
      const { violations } = await new AxeBuilder({ page }).include("header").analyze();
      expect(violations.filter((v) => v.impact === "serious" || v.impact === "critical").map((v) => v.id)).toEqual([]);
      const wide = await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
      expect(wide, "a long name does not widen the page").toBeLessThanOrEqual(0);
      await page.keyboard.press("Tab");
      await expect(menu.getByRole("link").first()).toBeFocused();
      await page.keyboard.press("Escape");
      await expect(menu).toHaveCount(0);
      await expect(button).toBeFocused();
      await button.click();
      await page.getByRole("heading", { level: 1 }).click();
      await expect(menu, "a click elsewhere closes it").toHaveCount(0);

      // Logging out that fails changes nothing; then it works, and nothing of the person is left.
      const local = () => page.evaluate(() => Object.keys(localStorage).filter((key) => /^vc_progress|^khac$/.test(key)).sort());
      await page.evaluate(() => {
        for (const key of ["vc_progress:1", "vc_progress:2", "vc_progress:3", "vc_progress_khac", "khac"]) localStorage.setItem(key, "x");
      });
      logout = 503;
      await button.click();
      await menu.getByRole("button", { name: "Đăng xuất" }).click();
      await expect(page.getByRole("alert").filter({ hasText: /\p{L}/u })).toBeVisible();
      await expect(button).toBeVisible();
      expect((await local()).length, "a logout that failed changes nothing").toBe(5);
      logout = 204;
      if ((await menu.count()) === 0) await button.click();
      await menu.getByRole("button", { name: "Đăng xuất" }).click();
      await page.waitForURL((at) => at.pathname === "/");
      expect((await page.context().cookies()).some((cookie) => cookie.name === "vc_li")).toBe(false);
      await expect(page.locator("body")).not.toContainText("Bình");
      expect(await local(), "the next person does not get these places").toEqual(["khac", "vc_progress_khac"]);
    }
    expect(tokens).toEqual(Array(4).fill("token-1"));
    expect(unplanned).toEqual([]);
    expect(errors).toEqual([]);
  });

  test("banner_for_everybody", async ({ page }) => {
    const { asked } = await browserSide(page, {});
    const story = await newStory();
    const url = storyPage(story.slug);
    const publish = async (banner: { text: string; link?: string | null; endsAt?: string } | null) => {
      if (banner) await setMock({ responses: { [BANNER]: { endsAt: "2099-01-01T00:00:00Z", link: null, ...banner } } });
      else await setMock({ remove: [BANNER] });
      await revalidate("announcement");
    };
    const banner = page.getByRole("region", { name: "Thông báo chung" });

    // No banner, or an API that does not know: the page is as good and as long-lived as before.
    await publish(null);
    const without = await get(url);
    expect(without.status).toBe(200);
    expect(without.cacheControl).toMatch(/s-maxage=300\b/);
    expect(without.html).not.toContain("Thông báo chung");

    const text = `<img src=x onerror="window.hacked=1"> Bảo trì ${uniqueSlug("luc")}`;
    await publish({ text, link: "/dieu-khoan" });
    const withBanner = await get(url);
    expect(withBanner.html, "in the HTML, for people without scripts").toContain("Thông báo chung");
    expect(withBanner.cacheControl, "the banner does not shorten the life of the page").toMatch(/s-maxage=300\b/);
    await page.goto(url);
    await expect(banner).toContainText(text);
    await expect(banner.getByRole("link")).toHaveAttribute("href", "/dieu-khoan");
    await expect(banner.locator("img")).toHaveCount(0);
    expect(await page.evaluate(() => "hacked" in window)).toBe(false);

    // Closed once: closed on every page and the next day, and the page does not jump for that.
    await banner.getByRole("button", { name: "Đóng thông báo" }).click();
    await expect(banner).toBeHidden();
    const again = await openBeforeScripts(page, url);
    again.run();
    await page.waitForLoadState("networkidle");
    await expect(banner).toBeHidden();
    expect(await again.moved()).toEqual([]);
    await page.unroute("**/_next/static/**/*.js*");

    // Another banner is another matter.
    await publish({ text: `${text} (mới)` });
    await page.goto(url);
    await expect(banner).toContainText("(mới)");
    await expect(banner.getByRole("link")).toHaveCount(0);

    // Only our own paths and https are links.
    for (const [link, good] of [["javascript:alert(1)", false], ["//evil.test/x", false], ["http://evil.test", false], ["https://example.com/a", true]] as const) {
      await publish({ text: `Xem thêm ${uniqueSlug("x")}`, link });
      await page.goto(url);
      await expect(banner).toBeVisible();
      await expect(banner.getByRole("link"), link).toHaveCount(good ? 1 : 0);
    }

    // A stored page may outlive its banner: the browser does not show what is over.
    await publish({ text: `Đã xong ${uniqueSlug("x")}`, endsAt: "2026-01-01T00:00:00Z" });
    await page.goto(url);
    await page.waitForLoadState("networkidle");
    await expect(banner).toBeHidden();
    expect(asked).toEqual([]);
  });
});
