/**
 * Acceptance tests for FE-02: cards, table and the protected frame in real browsers.
 * Written by claude-test-author (ADR-048). PROTECTED: a module branch must not change this file.
 */
import AxeBuilder from "@axe-core/playwright";
import { expect, test, type Page } from "@playwright/test";

const PNG = Buffer.from(
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==",
  "base64",
);

/** What every page test also asserts (docs/release-1/tests/5-pages.md). */
async function pageIsSound(page: Page, state: string) {
  const { violations } = await new AxeBuilder({ page }).analyze();
  const serious = violations.filter((v) => v.impact === "serious" || v.impact === "critical");
  expect(serious.flatMap((v) => v.nodes.map((n) => `${v.id}: ${n.target.join(" ")}`)), state).toEqual([]);
  const wide = await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
  expect(wide, `${state}: no sideways scrolling`).toBeLessThanOrEqual(0);
  const moving = await page.evaluate(
    () => document.getAnimations().filter((a) => a.playState === "running" && Number(a.effect?.getTiming().duration) > 1).length,
  );
  expect(moving, `${state}: nothing moves with reduced motion`).toBe(0);
}

function watchErrors(page: Page): string[] {
  const errors: string[] = [];
  page.on("pageerror", (error) => errors.push(error.message));
  page.on("console", (message) => {
    // A picture or answer that fails on purpose is logged by the browser itself.
    if (message.type() === "error" && !/Failed to load resource/.test(message.text())) errors.push(message.text());
  });
  return errors;
}

test.beforeEach(async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
});

test.describe("cover", () => {
  test("reserves_space", async ({ page, viewport }) => {
    const phone = viewport?.width === 360;
    const errors = watchErrors(page);
    const asked: string[] = [];
    let release = () => {};
    const gate = new Promise<void>((open) => (release = open));
    await page.route("**/media/v/**", async (route) => {
      const { pathname } = new URL(route.request().url());
      asked.push(pathname);
      await gate;
      if (pathname.includes("/missing/")) return route.fulfill({ status: 404 });
      const body = pathname.includes("/broken/") ? Buffer.from("no picture") : PNG;
      return route.fulfill({ status: 200, contentType: "image/png", body });
    });
    // The `load` event waits for pictures, and these wait for us.
    await page.goto("/?part=cards", { waitUntil: "commit" });
    const grid = page.getByRole("list", { name: "Lưới", exact: true });
    await expect(grid.getByRole("listitem")).toHaveCount(24);
    await page.evaluate(() => document.fonts.ready);
    const places = () =>
      page.evaluate(() =>
        [...document.querySelectorAll("main li, [data-testid=after]")].map((el) => {
          const box = el.getBoundingClientRect();
          return [box.left + scrollX, box.top + scrollY, box.width, box.height].map(Math.round).join(" ");
        }),
      );
    await expect.poll(() => asked.length).toBeGreaterThan(0);
    const before = await places();
    const image = grid.locator("img").first();
    const box = await image.boundingBox();
    expect(box && box.height / box.width, "2:3 before the picture is there").toBeCloseTo(1.5, 1);
    const colour = await image.evaluate((el) => {
      for (let at: Element | null = el; at && at.tagName !== "LI"; at = at.parentElement) {
        const { backgroundColor } = getComputedStyle(at);
        if (backgroundColor !== "rgba(0, 0, 0, 0)") return backgroundColor;
      }
      return "none";
    });
    expect(colour, "the main colour of the picture").toBe("rgb(51, 102, 153)");

    release();
    // Pictures far down load when they come near.
    for (const item of await grid.getByRole("listitem").all()) await item.scrollIntoViewIfNeeded();
    // 24 cards: 4 without a picture, 4 missing, 4 broken.
    await expect(grid.locator("[data-pattern]")).toHaveCount(12);
    await expect(grid.locator("img")).toHaveCount(12);
    await expect
      .poll(() => grid.locator("img").evaluateAll((all) => all.every((img) => (img as HTMLImageElement).naturalWidth > 0)))
      .toBe(true);
    expect(await places(), "nothing has moved").toEqual(before);
    const ok = grid.locator("img").first();
    const after = await ok.boundingBox();
    expect(after && after.height / after.width, "a square file does not change the shape").toBeCloseTo(1.5, 1);

    const sizes = new Set(asked.map((url) => url.split("/").at(-1)));
    if (phone) expect([...sizes], "a phone never loads 640 px").not.toContain("l.webp");

    const patterns = () => grid.locator("[data-pattern]").evaluateAll((all) => all.map((el) => el.getAttribute("data-pattern")));
    const first = await patterns();
    await page.reload();
    await expect(grid.getByRole("listitem")).toHaveCount(24);
    for (const item of await grid.getByRole("listitem").all()) await item.scrollIntoViewIfNeeded();
    await expect(grid.locator("[data-pattern]")).toHaveCount(12);
    expect(await patterns(), "the same paper every time").toEqual(first);

    const inFirstRow = await grid
      .getByRole("listitem")
      .evaluateAll((all) => all.filter((el) => el.getBoundingClientRect().top === all[0].getBoundingClientRect().top).length);
    expect(inFirstRow).toBe(phone ? 3 : 6);
    expect(errors).toEqual([]);
  });
});

test.describe("cards", () => {
  test("hostile_texts_and_states", async ({ page }) => {
    const errors = watchErrors(page);
    await page.route("**/media/v/**", (route) => route.fulfill({ status: 200, contentType: "image/png", body: PNG }));
    await page.goto("/?part=cards");
    const grid = page.getByRole("list", { name: "Lưới", exact: true });
    const rows = page.getByRole("region", { name: "Hàng" });
    for (const area of [grid, rows]) {
      // A card is one link, and its name is the title alone, as text.
      const script = area.getByRole("link", { name: "<script>window.hacked = true</script>", exact: true });
      await expect(script).toHaveCount(1);
      await expect(script).toHaveAttribute("href", "/truyen/truyen-3");
      await expect(area.getByRole("link", { name: "W".repeat(120), exact: true })).toHaveCount(1);
    }
    await expect(grid.getByRole("link")).toHaveCount(24);
    await expect(grid.locator("a a, a button, button")).toHaveCount(0);
    expect(await page.evaluate(() => "hacked" in window)).toBe(false);

    // A click anywhere on the card opens it.
    const card = grid.getByRole("listitem").nth(7);
    const hit = await card.evaluate((li) => {
      li.scrollIntoView({ block: "center" });
      const { left, right, top, bottom } = li.getBoundingClientRect();
      return [[left + 12, top + 12], [(left + right) / 2, (top + bottom) / 2]].map(
        ([x, y]) => document.elementFromPoint(x, y)?.closest("a")?.getAttribute("href") ?? null,
      );
    });
    expect(hit).toEqual(["/truyen/truyen-7", "/truyen/truyen-7"]);

    // Names and titles decide their own direction and disturb nothing beside them.
    for (const text of ["قصة السيف العظيم", "كاتب", "Kiếm\u202eTôn Vô Cực"]) {
      const alone = await page
        .getByText(text, { exact: true })
        .evaluateAll((all) => all.filter((el) => !el.closest("svg")).map((el) => el.closest("bdi, [dir=auto]") !== null));
      expect(alone.length, text).toBeGreaterThan(0);
      expect(alone, text).not.toContain(false);
    }

    // What a card tells: chapters, state, rating.
    const first = grid.getByRole("listitem").nth(4);
    await expect(first).toContainText("12.400 chương");
    await expect(first).toContainText("4,6");
    await expect(first).toContainText("Đang ra");
    await expect(grid.getByRole("listitem").nth(5)).toContainText("Hoàn thành");
    await expect(grid.getByRole("listitem").nth(6)).toContainText("Tạm ngưng");
    await expect(grid.getByRole("listitem").nth(7)).not.toContainText("khac");
    await expect(grid.getByRole("listitem").nth(3), "no rating yet").not.toContainText(/★|null|NaN|0,0/);
    await expect(rows.locator("time").first()).toHaveAttribute("datetime", "2020-01-15T10:00:00Z");
    await expect(rows.locator("time").first()).toHaveText("15/01/2020");

    await expect(page.getByRole("region", { name: "Lưới trống" })).toContainText("Tủ sách trống.");
    await expect(page.getByRole("region", { name: "Lưới đang tải" }).locator('[aria-busy="true"]')).toHaveCount(1);
    await expect(page.getByRole("region", { name: "Lưới lỗi" }).getByRole("alert")).toContainText("Không tải được danh sách.");
    // No link of a list is loaded before somebody wants it.
    await expect(page.locator('a[data-prefetch]:not([data-prefetch="false"])')).toHaveCount(0);

    // The hidden table of the chart is there for screen readers and takes no place.
    const table = page.getByRole("table", { name: "Lượt đọc 24 giờ" });
    await expect(table.getByRole("row")).toHaveCount(25);
    const seen = await table.evaluate((el) => {
      for (let at: Element | null = el; at; at = at.parentElement) {
        const box = at.getBoundingClientRect();
        if (box.width <= 1 && box.height <= 1) return false;
        if (at.tagName === "SECTION") return true;
      }
      return true;
    });
    expect(seen, "the eye sees the chart only").toBe(false);
    await pageIsSound(page, "cards");
    expect(errors).toEqual([]);
  });
});

test.describe("table", () => {
  test("keyboard_and_address", async ({ page }) => {
    const errors = watchErrors(page);
    await page.goto("/?part=table&dong=it&x=1");
    const table = page.getByRole("table", { name: "Người dùng" });
    const names = () => table.locator("tbody tr td:first-child, tbody tr th").allTextContents();
    const showsNames = (want: string[], why?: string) => expect.poll(names, why).toEqual(want);
    const head = (name: string) => table.getByRole("columnheader", { name });
    const query = () => new URL(page.url()).searchParams;
    const given = ["Đức", "An", "<b>Ánh</b>", "Dũng", "Bình"];
    await showsNames(given);

    // Up, down, as it came. What is missing stands last both times; equal values keep their order.
    const sort = head("Lượt đọc").getByRole("button");
    await expect(head("Lượt đọc")).toHaveAttribute("aria-sort", "none");
    await sort.click();
    await expect(head("Lượt đọc")).toHaveAttribute("aria-sort", "ascending");
    expect(query().get("sap")).toBe("luot");
    await showsNames(["<b>Ánh</b>", "Đức", "Dũng", "Bình", "An"]);
    await sort.press("Enter");
    await expect(head("Lượt đọc")).toHaveAttribute("aria-sort", "descending");
    expect(query().get("sap")).toBe("-luot");
    await showsNames(["Bình", "Đức", "Dũng", "<b>Ánh</b>", "An"]);
    await sort.click();
    await expect(head("Lượt đọc")).toHaveAttribute("aria-sort", "none");
    expect(query().has("sap")).toBe(false);
    await showsNames(given);
    expect([query().get("part"), query().get("x")], "the rest of the address stays").toEqual(["table", "1"]);
    await expect(head("Ghi chú").getByRole("button")).toHaveCount(0);

    // Vietnamese order, from the address alone.
    await page.goto("/?part=table&dong=it&sap=ten");
    await showsNames(["<b>Ánh</b>", "An", "Bình", "Dũng", "Đức"]);
    await expect(head("Tên")).toHaveAttribute("aria-sort", "ascending");
    for (const wrong of ["constructor", "ghi-chu", "-", "--ten"]) {
      await page.goto(`/?part=table&dong=it&sap=${wrong}`);
      await showsNames(given, wrong);
    }

    // Filters are in the address; the page reads them there.
    await page.getByLabel("Trạng thái").selectOption({ label: "Bị khóa" });
    await expect(page.getByTestId("filter")).toHaveText("khoa");
    expect(query().get("trang-thai")).toBe("khoa");
    await page.reload();
    await expect(page.getByLabel("Trạng thái")).toHaveValue("khoa");
    await page.getByLabel("Trạng thái").selectOption({ label: "Tất cả" });
    await expect(page.getByTestId("filter")).toHaveText("không");
    expect(query().has("trang-thai")).toBe(false);

    // One Tab stop for all rows; arrows, Home and End move; Enter opens.
    await page.goto("/?part=table&dong=it");
    const row = (i: number) => table.locator("tbody tr").nth(i);
    await expect(table.locator('tbody tr[tabindex="0"]')).toHaveCount(1);
    await expect(table.locator('tbody tr[tabindex="-1"]')).toHaveCount(4);
    await row(0).focus();
    for (const [key, at] of [["ArrowDown", 1], ["ArrowDown", 2], ["ArrowUp", 1], ["End", 4], ["ArrowDown", 4], ["Home", 0], ["ArrowUp", 0], ["ArrowDown", 1]] as const) {
      await page.keyboard.press(key);
      await expect(row(at), key).toBeFocused();
    }
    await expect(row(1)).toHaveAttribute("tabindex", "0");
    await expect(table.locator('tbody tr[tabindex="0"]')).toHaveCount(1);
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("opened")).toHaveText("p2");
    // Keys inside a field of a row belong to the field.
    const field = row(3).getByLabel("Ghi chú");
    await field.focus();
    for (const key of ["Home", "ArrowDown", "ArrowUp", "End", "Enter"]) await page.keyboard.press(key);
    await expect(field).toBeFocused();
    await expect(page.getByTestId("opened")).toHaveText("p2");
    await row(4).getByText("Bình").click();
    await expect(page.getByTestId("opened")).toHaveText("p5");

    await expect(page.getByText("Không có ai.")).toBeVisible();
    await expect(page.getByRole("region", { name: "Đang tải" }).locator('[aria-busy="true"]')).toHaveCount(1);
    await expect(page.getByRole("region", { name: "Lỗi" }).getByRole("alert")).toContainText("Không tải được bảng.");

    // A long table scrolls in its own frame, and its head stays.
    await page.goto("/?part=table");
    const frame = page.getByRole("region", { name: "Người dùng" });
    const top = async () => Math.round((await head("Tên").boundingBox())?.y ?? -1);
    const before = await top();
    await frame.evaluate((el) => {
      const box = [el, ...el.querySelectorAll("*")].find((at) => at.scrollHeight > at.clientHeight + 50 && /auto|scroll/.test(getComputedStyle(at).overflowY));
      if (!box) throw new Error("the table does not scroll in its own frame");
      box.scrollTop = 300;
    });
    await expect(row(0)).not.toBeInViewport();
    expect(Math.abs((await top()) - before), "the head stays").toBeLessThanOrEqual(1);
    await pageIsSound(page, "table");
    expect(errors).toEqual([]);
  });
});

test.describe("frame", () => {
  const ME = {
    id: "01940000-0000-7000-8000-00000000000a", handle: "ha", displayName: "Hà", bio: "",
    capabilities: ["moderation.queue.view", "user.view"], roles: ["staff"], mfaEnabled: true, verified: true,
  };

  /** The API as the browser sees it. What nobody planned fails the test. */
  async function api(page: Page, answers: Record<string, () => { status: number; json?: unknown }>) {
    const asked: string[] = [];
    await page.route("**/api/v1/**", (route) => {
      const key = `${route.request().method()} ${new URL(route.request().url()).pathname}`;
      asked.push(key);
      const answer = answers[key]?.();
      if (!answer) return route.fulfill({ status: 500, json: {} });
      return route.fulfill(answer.json === undefined ? { status: answer.status } : answer);
    });
    const unplanned = () => asked.filter((key) => !(key in answers));
    return { asked, unplanned };
  }
  const refuse = (status: number, code: string) => ({ status, json: { error: { code, message: code, requestId: "r" } } });
  const loggedIn = (page: Page) => page.context().addCookies([{ name: "vc_li", value: "1", domain: "127.0.0.1", path: "/" }]);

  test("protected_pages", async ({ page, viewport }) => {
    const phone = viewport?.width === 360;
    const errors = watchErrors(page);
    let me: () => { status: number; json?: unknown } = () => ({ status: 200, json: ME });
    const { asked, unplanned } = await api(page, {
      "GET /api/v1/me": () => me(),
      "GET /api/v1/me/notifications/unread-count": () => ({ status: 200, json: { count: 0 } }),
      "GET /api/v1/me/library": () => refuse(401, "auth.required"),
    });

    // A guest is sent to the login page and comes back to the same place. Nothing is asked.
    await page.goto("/khu-vuc/truyen?x=1");
    await expect(page.getByRole("heading", { name: "Trang đăng nhập" })).toBeVisible();
    expect(new URL(page.url()).searchParams.get("tiep")).toBe("/khu-vuc/truyen?x=1");
    // One page of the area is open to guests (the shelf of UI-06), and only that one.
    await page.goto("/khu-vuc/mo");
    await expect(page.getByRole("heading", { level: 1, name: "Bên trong" })).toBeVisible();
    await page.goto("/khu-vuc/mo/khac");
    await expect(page.getByRole("heading", { name: "Trang đăng nhập" })).toBeVisible();
    expect(asked).toEqual([]);

    // Without the capability: said, and nothing inside is started.
    await loggedIn(page);
    me = () => ({ status: 200, json: { ...ME, capabilities: ["user.view"] } });
    await page.goto("/khu-vuc");
    await expect(page.getByText("Bạn không có quyền xem trang này.")).toBeVisible();
    await expect(page.getByText("Bên trong")).toHaveCount(0);

    me = () => ({ status: 200, json: ME });
    await page.goto("/khu-vuc/truyen");
    await expect(page.getByRole("heading", { level: 1, name: "Bên trong" })).toBeVisible();
    await expect(page.locator("main")).toHaveCount(1);
    const menu = page.getByRole("dialog", { name: "Khu vực thử" });
    if (phone) {
      const open = page.getByRole("button", { name: "Mở menu" });
      await open.focus();
      await page.keyboard.press("Enter");
      await expect(menu).toBeVisible();
      await pageIsSound(page, "menu of the area");
    }
    const nav = (phone ? menu : page).getByRole("navigation", { name: "Khu vực thử" });
    expect(await nav.getByRole("link").allTextContents(), "only what this person may open").toEqual(["Tổng quan", "Truyện", "Người dùng"]);
    await expect(nav.getByRole("link", { name: "Truyện" })).toHaveAttribute("aria-current", "page");
    await expect(nav.locator("[aria-current]")).toHaveCount(1);
    if (phone) {
      await page.keyboard.press("Escape");
      await expect(page.getByRole("button", { name: "Mở menu" })).toBeFocused();
    }
    await pageIsSound(page, "area");

    // The session ends while somebody writes: the text stays, and a window says what to do.
    await page.getByLabel("Bản nháp").fill("chưa lưu");
    await page.getByRole("button", { name: "Hỏi máy chủ" }).click();
    const ended = page.getByRole("dialog", { name: "Phiên đăng nhập đã hết" });
    await expect(ended).toBeVisible();
    await expect(ended.getByRole("link", { name: "Đăng nhập lại" })).toHaveAttribute("href", "/dang-nhap?tiep=%2Fkhu-vuc%2Ftruyen");
    await expect(page.getByLabel("Bản nháp")).toHaveValue("chưa lưu");
    expect(new URL(page.url()).pathname).toBe("/khu-vuc/truyen");
    await pageIsSound(page, "session over");

    // The same person logs in again in another tab: the window goes, the text is still there.
    const look = () =>
      page.evaluate(() => {
        for (const state of ["hidden", "visible"]) {
          Object.defineProperty(document, "visibilityState", { configurable: true, get: () => state });
          Object.defineProperty(document, "hidden", { configurable: true, get: () => state === "hidden" });
          document.dispatchEvent(new Event("visibilitychange"));
        }
      });
    await loggedIn(page);
    await look();
    await expect(ended).toBeHidden();
    await expect(page.getByLabel("Bản nháp")).toHaveValue("chưa lưu");

    // Somebody else logs in there: this tab must not go on with the screen of the first person.
    await page.getByRole("button", { name: "Hỏi máy chủ" }).click();
    await expect(ended).toBeVisible();
    me = () => ({ status: 200, json: { ...ME, id: "01940000-0000-7000-8000-00000000000c", displayName: "Khoa" } });
    await loggedIn(page);
    await look();
    await expect(ended).toBeHidden();
    await expect(page.getByLabel("Bản nháp")).toHaveValue("");
    expect(unplanned()).toEqual([]);
    expect(errors).toEqual([]);
  });
});
