/**
 * Acceptance tests for FE-01: the basic components in a real browser.
 * Written by the chief engineer (ADR-048). PROTECTED: a module branch must not change this file.
 */
import AxeBuilder from "@axe-core/playwright";
import { expect, test, type Page } from "@playwright/test";

/** The three themes of the reader; the first has no `data-theme`. */
const THEMES = ["", "sepia", "night"];

async function gallery(page: Page, theme = "") {
  await page.goto(theme ? `/?theme=${theme}` : "/");
  await expect(page.getByRole("heading", { level: 1 })).toBeVisible();
}

async function axe(page: Page, state: string) {
  const { violations } = await new AxeBuilder({ page }).analyze();
  const found = violations.flatMap((v) => v.nodes.map((n) => `${v.id}: ${n.target.join(" ")} ${n.failureSummary}`));
  expect(found, state).toEqual([]);
}

/** WCAG contrast of two colours as the browser computes them. */
function contrast(a: number[], b: number[]) {
  const light = (rgb: number[]) => {
    const [r, g, bl] = rgb.map((v) => (v / 255 <= 0.04045 ? v / 255 / 12.92 : ((v / 255 + 0.055) / 1.055) ** 2.4));
    return 0.2126 * r + 0.7152 * g + 0.0722 * bl;
  };
  const [hi, lo] = [light(a), light(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
}

test.describe("ui", () => {
  test("axe_all_states", async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    for (const theme of THEMES) {
      const at = (state: string) => `${theme || "paper"}: ${state}`;
      await gallery(page, theme);
      await axe(page, at("all components"));
      await page.getByRole("button", { name: "Mở hộp thoại" }).click();
      await expect(page.getByRole("dialog", { name: "Xóa chương" })).toBeVisible();
      await axe(page, at("dialog"));
      await page.keyboard.press("Escape");
      await page.getByRole("button", { name: "Mở bảng" }).click();
      await expect(page.getByRole("dialog", { name: "Bình luận" })).toBeVisible();
      await axe(page, at("sheet"));
      await page.keyboard.press("Escape");
      await page.getByRole("button", { name: "Báo tin" }).click();
      await expect(page.getByRole("status").filter({ hasText: "Đã lưu" })).toBeVisible();
      await axe(page, at("message"));
      await page.getByRole("button", { name: "Báo lỗi" }).click();
      await expect(page.getByRole("alert").filter({ hasText: "Không lưu được" })).toBeVisible();
      await expect(page.getByText("Đã lưu")).toHaveCount(0);
      await axe(page, at("error message"));

      // axe does not judge the borders of controls, nor pairs that the gallery does not show.
      const colours = await page.evaluate(() => {
        const names = [
          "page", "surface", "subtle", "inverse", "text", "text-2", "link", "accent", "action", "action-strong",
          "on-action", "on-inverse", "line-input", "danger", "success",
        ];
        const probe = document.body.appendChild(document.createElement("i"));
        const canvas = document.createElement("canvas").getContext("2d", { willReadFrequently: true });
        const out: Record<string, number[]> = {};
        for (const name of names) {
          probe.style.color = "";
          probe.style.color = `var(--c-${name}, rgba(0, 0, 0, 0))`;
          if (!canvas) throw new Error("no canvas");
          canvas.clearRect(0, 0, 1, 1);
          canvas.fillStyle = getComputedStyle(probe).color;
          canvas.fillRect(0, 0, 1, 1);
          out[name] = [...canvas.getImageData(0, 0, 1, 1).data];
        }
        probe.remove();
        return out;
      });
      for (const [name, rgba] of Object.entries(colours)) {
        expect(rgba[3], at(`--c-${name} is defined and not transparent`)).toBe(255);
      }
      const atLeast = (fg: string, bg: string, want: number) => {
        const got = contrast(colours[fg].slice(0, 3), colours[bg].slice(0, 3));
        expect(got, at(`--c-${fg} on --c-${bg}`)).toBeGreaterThanOrEqual(want);
      };
      for (const bg of ["page", "surface", "subtle"]) {
        for (const fg of ["text", "text-2", "link", "accent", "danger", "success"]) atLeast(fg, bg, 4.5);
        for (const fg of ["line-input", "action"]) atLeast(fg, bg, 3);
      }
      atLeast("on-action", "action", 4.5);
      atLeast("on-action", "action-strong", 4.5);
      atLeast("on-inverse", "inverse", 4.5);
    }
  });

  test("dialog_focus", async ({ page }) => {
    await gallery(page);
    for (const [opener, name] of [
      ["Mở hộp thoại", "Xóa chương"],
      ["Mở bảng", "Bình luận"],
    ]) {
      const button = page.getByRole("button", { name: opener });
      const dialog = page.getByRole("dialog", { name });
      const focusInside = () => dialog.evaluate((el) => el.contains(document.activeElement));
      await button.focus();
      await page.keyboard.press("Enter");
      await expect(dialog).toBeVisible();
      expect(await focusInside(), `${name}: focus moves in`).toBe(true);
      // Around in both directions. Between two rounds the browser itself may hold the focus
      // (then `body` is the active element), but nothing on the page behind.
      for (const key of ["Tab", "Shift+Tab"]) {
        for (let i = 0; i < 8; i++) {
          await page.keyboard.press(key);
          const outside = await dialog.evaluate(
            (el) => document.activeElement !== document.body && !el.contains(document.activeElement),
          );
          expect(outside, `${name}: ${key} ${i + 1} leaves the window`).toBe(false);
        }
      }
      const scrolled = await page.evaluate(async () => {
        const before = window.scrollY;
        window.scrollBy(0, before > 100 ? -80 : 80);
        await new Promise(requestAnimationFrame);
        const root = getComputedStyle(document.documentElement).overflowY;
        const body = getComputedStyle(document.body).overflowY;
        return { root, body };
      });
      expect([scrolled.root, scrolled.body], `${name}: the page behind does not scroll`).toContain("hidden");
      await page.keyboard.press("Escape");
      await expect(dialog).toBeHidden();
      await expect(button, `${name}: focus returns`).toBeFocused();

      await button.click();
      await dialog.getByRole("button", { name: "Đồng ý" }).click();
      await expect(dialog).toBeHidden();
      await expect(button, `${name}: focus returns after a choice`).toBeFocused();
    }
  });

  test("controls_by_keyboard_and_touch", async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    await gallery(page);

    // Touch: every control is at least 44 px high and wide; nothing is wider than the screen.
    const small = await page.evaluate(() =>
      [...document.querySelectorAll<HTMLElement>("main button, main a, main input, main textarea, main select, [role=tab]")]
        .map((el) => ({ text: el.getAttribute("aria-label") ?? el.textContent ?? el.id, box: el.getBoundingClientRect() }))
        .filter(({ box }) => box.height > 0 && (box.height < 43.5 || box.width < 43.5))
        .map(({ text, box }) => `${text}: ${box.width} x ${box.height}`),
    );
    expect(small).toEqual([]);
    const overflow = await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
    expect(overflow, "nothing is wider than the screen").toBeLessThanOrEqual(0);

    // Tabs: one stop, arrow keys move, Home and End jump.
    const tab = (name: string) => page.getByRole("tab", { name });
    await tab("Hot").focus();
    for (const [key, name] of [["ArrowRight", "Tuần"], ["End", "Tháng"], ["ArrowRight", "Hot"], ["ArrowLeft", "Tháng"], ["Home", "Hot"]]) {
      await page.keyboard.press(key);
      await expect(tab(name), key).toBeFocused();
      await expect(tab(name), key).toHaveAttribute("aria-selected", "true");
    }
    await expect(page.getByRole("tabpanel")).toHaveText("Danh sách hot");
    await page.keyboard.press("Tab");
    await expect(tab("Tuần"), "Tab leaves the list").not.toBeFocused();

    // A filter says whether it is on.
    const chip = page.getByRole("button", { name: "Hoàn thành" });
    await expect(chip).toHaveAttribute("aria-pressed", "false");
    await chip.press("Space");
    await expect(chip).toHaveAttribute("aria-pressed", "true");

    // Fields: label, hint and error belong together; the password can be shown.
    await expect(page.getByLabel("Tên truyện")).toHaveAccessibleDescription("Tối đa 120 ký tự");
    const email = page.getByLabel("Email");
    await expect(email).toHaveAttribute("aria-invalid", "true");
    await expect(email).toHaveAccessibleDescription("Địa chỉ email không hợp lệ.");
    const password = page.getByLabel("Mật khẩu", { exact: true });
    await page.getByRole("button", { name: "Hiện mật khẩu" }).click();
    await expect(password).toHaveAttribute("type", "text");
    await page.getByRole("button", { name: "Ẩn mật khẩu" }).click();
    await expect(password).toHaveAttribute("type", "password");
    await expect(page.getByText("20/20")).toBeVisible();

    // A busy button ignores clicks and says so; a count above 99 is short, its name is not.
    const busy = page.getByRole("button", { name: "Đang lưu primary" });
    await expect(busy).toHaveAttribute("aria-busy", "true");
    await expect(page.getByText("99+")).toBeVisible();
    await expect(page.getByText("120 bình luận mới")).toHaveCount(1);

    // Two quick clicks load one page; at the end the button is gone.
    const more = page.getByRole("button", { name: "Xem thêm" });
    await more.dblclick();
    await expect(page.getByTestId("pages")).toHaveText("Trang 2");
    await expect(more).toBeEnabled();
    await expect(page.getByTestId("pages")).toHaveText("Trang 2");
    await more.click();
    await expect(page.getByTestId("pages")).toHaveText("Trang 3");
    await expect(more).toHaveCount(0);

    // Reduced motion: nothing moves, also not while a window opens.
    await page.getByRole("button", { name: "Mở bảng" }).click();
    const moving = await page.evaluate(
      () => document.getAnimations().filter((a) => a.playState === "running" && Number(a.effect?.getTiming().duration) > 1).length,
    );
    expect(moving).toBe(0);
  });
});
