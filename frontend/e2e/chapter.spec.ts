import { expect, test } from "@playwright/test";

// This server has no API address, so every lookup of a chapter fails inside the page.
test("a failed chapter page says so in Vietnamese and shows no internals", async ({ page }) => {
  const response = await page.goto("/truyen/kiem-dao/chuong-1");
  expect(response?.status()).toBe(500);
  expect(response?.headers()["cache-control"]).toContain("no-store");
  await expect(page.locator("html")).toHaveAttribute("lang", "vi");
  await expect(page.locator("h1")).toHaveText("Đã có lỗi xảy ra");
  expect(await response?.text()).not.toContain("VOCUC_INTERNAL_API_URL");
  expect(await page.content()).not.toContain("VOCUC_INTERNAL_API_URL");

  const again = page.waitForResponse((r) => r.url().endsWith("/truyen/kiem-dao/chuong-1"));
  await page.getByRole("button", { name: "Thử lại" }).click();
  expect((await again).status()).toBe(500);
});

test("a malformed chapter number shows the chapter's own 404 page", async ({ page }) => {
  const response = await page.goto("/truyen/kiem-dao/chuong-01");
  expect(response?.status()).toBe(404);
  await expect(page.locator("html")).toHaveAttribute("lang", "vi");
  await expect(page.locator("h1")).toHaveText("Không tìm thấy chương");
  await expect(page).toHaveTitle("Không tìm thấy chương — Tiểu Thuyết Vô Cực");
  await expect(page.getByRole("link", { name: "Về trang chủ" })).toHaveAttribute("href", "/");
});
