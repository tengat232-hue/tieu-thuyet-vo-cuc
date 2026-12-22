/**
 * Checkpoint IC-2: real pages, rendered from the real API, served again from the page cache.
 * Written by the chief engineer (ADR-048). PROTECTED: a module branch must not change it.
 */
import { expect, test } from "@playwright/test";
import { apiRequests, sql } from "./stack";

const API = "http://127.0.0.1:8121";

interface Story {
  slug: string;
  title: string;
  synopsis: string;
  author: { penName: string };
  chapters: Array<{ number: number; title: string }>;
}

interface Chapter {
  title: string;
  content: { blocks: Array<{ text: string }> };
  prev: number | null;
  next: number | null;
}

async function fromApi<T>(path: string): Promise<T> {
  const res = await fetch(`${API}/api/v1${path}`);
  expect(res.status, path).toBe(200);
  return (await res.json()) as T;
}

/** Spaces are not significant in HTML. */
const words = (text: string | null) => (text ?? "").replace(/\s+/g, " ").trim();

test.describe("ic2", () => {
  let slugs: string[] = [];

  test.beforeAll(() => {
    slugs = sql("select slug from catalog.stories order by slug").split("\n");
    expect(slugs).toHaveLength(8);
  });

  test("story_matches_api", async ({ page }) => {
    for (const slug of slugs.slice(0, 5)) {
      const story = await fromApi<Story>(`/stories/${slug}`);
      expect((await page.goto(`/truyen/${slug}`))?.status()).toBe(200);
      await expect(page.locator("h1")).toHaveText(story.title);
      const text = words(await page.locator("body").textContent());
      expect(text).toContain(words(story.synopsis));
      expect(text).toContain(story.author.penName);
      expect(story.chapters.length).toBe(3);
      for (const chapter of story.chapters) {
        expect(text).toContain(words(chapter.title));
        await expect(page.locator(`a[href="/truyen/${slug}/chuong-${chapter.number}"]`).first()).toBeVisible();
      }
    }
  });

  test("chapter_matches_api", async ({ page }) => {
    for (const slug of slugs.slice(0, 5)) {
      for (const number of [1, 2, 3]) {
        const chapter = await fromApi<Chapter>(`/stories/${slug}/chapters/${number}`);
        expect((await page.goto(`/truyen/${slug}/chuong-${number}`))?.status()).toBe(200);
        await expect(page.locator("h1")).toContainText(chapter.title);
        const text = words(await page.locator("body").textContent());
        const blocks = chapter.content.blocks.map((b) => words(b.text)).filter(Boolean);
        expect(blocks.length).toBeGreaterThan(0);
        for (const block of blocks) expect(text).toContain(block);
        for (const other of [chapter.prev, chapter.next]) {
          if (other === null) continue;
          await expect(page.locator(`a[href="/truyen/${slug}/chuong-${other}"]`).first()).toBeAttached();
        }
      }
    }
  });

  test("second_request_isr", async ({ browser }) => {
    const paths = slugs.slice(0, 5).flatMap((s) => [`/truyen/${s}`, `/truyen/${s}/chuong-1`, `/truyen/${s}/chuong-3`]);
    const visitAll = async () => {
      const context = await browser.newContext(); // another reader, with an empty browser cache
      const page = await context.newPage();
      for (const path of paths) expect((await page.goto(path))?.status()).toBe(200);
      await context.close();
    };
    await visitAll();
    const before = (await apiRequests()).filter((r) => r.method === "GET").length;
    await visitAll();
    await fromApi(`/stories/${slugs[0]}`); // shows that the log is being read
    const after = (await apiRequests()).filter((r) => r.method === "GET").length;
    expect(after - before, "only the request of this test").toBe(1);
  });

  test("no_cookie_forwarded", async ({ context, page }, info) => {
    // A story no other test opens, so its pages are rendered now.
    const slug = slugs[info.project.name === "laptop-1440" ? 6 : 7];
    const url = "http://127.0.0.1:3122";
    await context.addCookies([
      { name: "vc_dev", value: "device", url },
      { name: "session", value: "secret", url },
    ]);
    const before = (await apiRequests()).length;
    await page.goto(`/truyen/${slug}`);
    await page.goto(`/truyen/${slug}/chuong-1`);
    const seen = (await apiRequests()).slice(before).filter((r) => r.method === "GET");
    expect(seen.length, "both pages were rendered from the API").toBeGreaterThanOrEqual(2);
    expect(seen.filter((r) => r.has_cookie)).toEqual([]);
    await fetch(`${API}/api/v1/stories/${slug}`, { headers: { cookie: "session=secret" } });
    expect((await apiRequests()).at(-1)?.has_cookie, "the log does show cookies").toBe(true);
  });

  test("beacon_204", async ({ page }) => {
    const reads = async () => (await apiRequests()).filter((r) => r.method === "POST" && r.route === "/api/v1/reads");
    const before = (await reads()).length;
    await page.goto(`/truyen/${slugs[0]}/chuong-2`);
    await page.evaluate(() => window.scrollTo(0, document.documentElement.scrollHeight * 0.9));
    await expect.poll(async () => (await reads()).length, { timeout: 20_000 }).toBe(before + 1);
    expect((await reads()).at(-1)?.status).toBe(204);
  });
});
