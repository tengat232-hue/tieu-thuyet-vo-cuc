/**
 * Acceptance tests for M0-35 (home page) against the production build and a mock API.
 * Written by the chief engineer (ADR-048). PROTECTED: a module branch must not change it.
 */
import { expect, test } from "@playwright/test";
import { calls, firstPartyScriptBytes, get, makeStory, mockState, revalidate, setMock, storyApi, uniqueSlug } from "./harness";

const LIST = "/api/v1/stories";
const NOTICE = "Danh sách truyện tạm thời chưa tải được. Vui lòng thử lại sau ít phút.";

/** Puts these stories on the list and makes the next request for the home page render it. */
async function publish(stories: ReturnType<typeof makeStory>[], tag = "home"): Promise<void> {
  const items = stories.map(({ id, slug, title, author, progress, publishedChapterCount, lastChapterAt }) => ({
    id, slug, title, author, progress, publishedChapterCount, lastChapterAt,
  }));
  await setMock({ responses: { [LIST]: { items } }, down: false });
  await revalidate(tag);
}

test.describe("home", () => {
  test.afterAll(async () => {
    await setMock({ remove: [LIST], down: false });
    await revalidate("home");
  });

  test("lists_stories_and_links_work", async ({ page }) => {
    const stories = [makeStory(uniqueSlug("moi"), [1, 2, 3]), makeStory(uniqueSlug("cu"), [1])];
    await setMock({ responses: { [storyApi(stories[0].slug)]: stories[0] } });
    await publish(stories);
    expect((await page.goto("/"))?.status()).toBe(200);
    await expect(page.locator("h1")).toHaveCount(1);
    await expect(page.getByRole("heading", { level: 2, name: "Truyện mới cập nhật" })).toBeVisible();
    const links = page.locator('a[href^="/truyen/"]');
    expect(await links.evaluateAll((all) => all.map((a) => a.getAttribute("href")))).toEqual(stories.map((s) => `/truyen/${s.slug}`));
    await expect(page.locator("li").first()).toContainText(stories[0].title);
    await expect(page.locator("li").first()).toContainText(stories[0].author.penName);
    await expect(page.locator("li").first()).toContainText("3 chương");
    await links.first().click();
    await expect(page.locator("h1")).toHaveText(stories[0].title);
  });

  test("second_request_cached", async () => {
    await publish([makeStory(uniqueSlug("cache"), [1])]);
    const before = await calls(LIST);
    const first = await get("/");
    expect(first.status).toBe(200);
    expect(first.cacheControl).toMatch(/s-maxage=60\b/);
    expect((await get("/", { cookie: "theme=dark" })).status).toBe(200);
    expect(await calls(LIST)).toBe(before + 1);
  });

  test("both_tags_refetch", async () => {
    for (const tag of ["home", "latest"]) {
      const story = makeStory(uniqueSlug(tag), [1]);
      await publish([story], tag);
      expect((await get("/")).html, tag).toContain(`href="/truyen/${story.slug}"`);
    }
  });

  test("survives_a_broken_api", async () => {
    const story = makeStory(uniqueSlug("tro-lai"), [1]);
    await publish([story]);
    await setMock({ down: true });
    await revalidate("home");
    const broken = await get("/");
    expect(broken.status, "the health check of the container asks for this page").toBe(200);
    expect(broken.html).toContain(NOTICE);
    expect(broken.html).not.toContain(story.slug);
    expect(broken.cacheControl).toMatch(/s-maxage=10\b/);
    // The list comes back by itself, without a publish.
    await setMock({ down: false });
    await expect.poll(async () => (await get("/")).html, { timeout: 30_000, intervals: [1_000] }).toContain(`href="/truyen/${story.slug}"`);
  });

  test("cookie_never_forwarded", async () => {
    const before = (await mockState()).cookies;
    await publish([makeStory(uniqueSlug("cookie"), [1])]);
    expect((await get("/", { cookie: "vc_dev=abc" })).status).toBe(200);
    expect((await mockState()).cookies).toBe(before);
  });

  test("almost_no_first_party_js", async () => {
    await publish([makeStory(uniqueSlug("nhe"), [1])]);
    const { html } = await get("/");
    const all = await firstPartyScriptBytes(html);
    console.log("home scripts:", all.bytes, "bytes gzip,", all.files.join(" "));
    // The site-wide files (layout, not-found) are included, as in M0-15.
    expect(all.bytes, all.files.join("\n")).toBeLessThan(5120);
    const own = await firstPartyScriptBytes(html, "/app/page-");
    expect(own.bytes, own.files.join("\n")).toBeLessThan(2048);
  });

  test("fits_a_phone", async ({ page }) => {
    const long = { ...makeStory(uniqueSlug("dai"), [1]), title: "W".repeat(120) };
    long.author.penName = "M".repeat(80);
    await publish([long, ...Array.from({ length: 19 }, () => makeStory(uniqueSlug("t"), [1]))]);
    await page.setViewportSize({ width: 390, height: 844 });
    await page.goto("/");
    await expect(page.locator("li")).toHaveCount(20);
    const { content, screen } = await page.evaluate(() => ({
      content: document.documentElement.scrollWidth,
      screen: document.documentElement.clientWidth,
    }));
    expect(content, "no sideways scrolling").toBeLessThanOrEqual(screen);
  });
});
