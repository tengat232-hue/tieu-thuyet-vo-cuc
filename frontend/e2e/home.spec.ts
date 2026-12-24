import { expect, test } from "@playwright/test";

// The build and this server have no API address, so the list cannot be loaded.
test("the home page without an API answers 200 with a notice and shows no internals", async ({ page }) => {
  const response = await page.goto("/");
  expect(response?.status()).toBe(200);
  await expect(page.getByRole("heading", { level: 2 })).toHaveText("Truyện mới cập nhật");
  await expect(page.getByText("Danh sách truyện tạm thời chưa tải được. Vui lòng thử lại sau ít phút.")).toBeVisible();
  expect(await page.content()).not.toContain("VOCUC_INTERNAL_API_URL");
});
