// TEMPORARY: takes screenshots of the home page for review. Reverted before the PR is ready.
import { execSync, spawn, type ChildProcess } from "node:child_process";
import { expect, test } from "@playwright/test";
import { makeStory, revalidate, setMock } from "../e2e-packs/harness";

const LIST = "/api/v1/stories";
const TITLES = [
  "Kiếm Đạo Độc Tôn", "Truyện Kiều", "Đêm Trắng Ở Phố Cổ Hội An", "Vạn Cổ Thần Đế: Hành Trình Trở Về Từ Cõi Vĩnh Hằng Của Kẻ Bị Lãng Quên",
  "Mưa Đỏ", "Tửu Quán Cuối Trời", "Người Giữ Đèn Biển", "Số Đỏ", "Lửa Trong Tuyết", "Chuyện Tình Mùa Nước Nổi",
  "Thiên Hạ Đệ Nhất Đầu Bếp", "Nhật Ký Của Một Con Mèo", "Trường Sinh Lộ", "Ngõ Nhỏ Không Tên", "Hồng Hoang Ký", "Dưới Bóng Hoàng Lan",
  "Sương Mù Trên Đỉnh Ngọc Linh", "Tàn Ngày Để Lại", "Kẻ Đánh Cắp Giấc Mơ", "Phong Vân Lục",
];
const PENS = ["Mộng Sinh", "Nguyễn Du", "Lam Khê", "Cửu Thiên Lão Nhân", "Hạ Vy"];
const stories = TITLES.map((title, i) => ({
  ...makeStory(`truyen-${i}`, [1]), title,
  author: { userId: "0190b5a0-0000-7000-8000-000000000001", penName: PENS[i % PENS.length] },
  publishedChapterCount: [1, 254, 12, 1890, 37][i % 5],
}));
let children: ChildProcess[] = [];

test.beforeAll(async () => {
  test.setTimeout(180_000);
  execSync("sudo apt-get install -y -q fonts-noto-core", { stdio: "ignore" });
  children = [
    spawn("node", ["e2e-packs/mock-api.mjs"], { env: { ...process.env, MOCK_API_PORT: "8115" } }),
    spawn("node", [".next/standalone/server.js"], {
      env: { ...process.env, PORT: "3115", HOSTNAME: "127.0.0.1", VOCUC_INTERNAL_API_URL: "http://127.0.0.1:8115/api/v1", REVALIDATE_SECRET: "pack-secret" },
    }),
  ];
  for (const url of ["http://127.0.0.1:8115/_mock/state", "http://127.0.0.1:3115/"]) {
    await expect.poll(() => fetch(url).then((r) => r.status, () => 0), { timeout: 60_000 }).toBe(200);
  }
});
test.afterAll(() => children.forEach((c) => c.kill()));

test("shots", async ({ page }, info) => {
  test.skip(info.project.name !== "laptop-1440");
  test.setTimeout(180_000);
  const long = { ...stories[0], title: "W".repeat(120), author: { ...stories[0].author, penName: "M".repeat(80) } };
  const states: Array<[string, unknown[] | null]> = [["0", []], ["1", stories.slice(0, 1)], ["20", stories], ["broken", null], ["long-title", [long, ...stories.slice(1, 4)]]];
  for (const [name, items] of states) {
    await setMock(items ? { responses: { [LIST]: { items } }, down: false } : { down: true });
    await revalidate("home");
    for (const [width, height] of [[390, 844], [1440, 900]]) {
      await page.setViewportSize({ width, height });
      await page.goto("http://127.0.0.1:3115/");
      await page.mouse.move(0, 0);
      await page.screenshot({ path: `test-results/shots/${name}-${width}.png`, fullPage: true });
      const size = await page.evaluate(() => ({
        scroll: document.documentElement.scrollWidth, client: document.documentElement.clientWidth,
        rows: [...document.querySelectorAll("li")].map((li) => Math.round(li.getBoundingClientRect().height)),
        font: document.fonts.check('16px "Noto Serif"'),
      }));
      console.log(name, width, JSON.stringify(size));
      if (name === "20") {
        await page.locator("li").nth(2).hover();
        await page.screenshot({ path: `test-results/shots/hover-${width}.png` });
        await page.mouse.move(0, 0);
        await page.locator("li a").nth(1).focus();
        await page.keyboard.press("Tab");
        await page.screenshot({ path: `test-results/shots/focus-${width}.png` });
      }
    }
  }
});
