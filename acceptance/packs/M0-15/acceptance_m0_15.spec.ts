/**
 * Acceptance tests for M0-15 (story page, ISR) against the production build.
 * Written by the chief engineer (ADR-048). PROTECTED: a module branch must not change it.
 */
import { expect, test } from "@playwright/test";
import {
  calls,
  firstPartyScriptBytes,
  get,
  makeStory,
  mockState,
  revalidate,
  setMock,
  storyApi,
  storyPage,
  uniqueSlug,
} from "./harness";

test.describe("story", () => {
  test.afterEach(async () => {
    await setMock({ down: false });
  });

  test("renders_title_and_chapters", async ({ page }) => {
    const story = makeStory(uniqueSlug("hien-thi"), [1, 2, 5]);
    await setMock({ responses: { [storyApi(story.slug)]: story } });
    const res = await page.goto(storyPage(story.slug));
    expect(res?.status()).toBe(200);
    await expect(page.locator("html")).toHaveAttribute("lang", "vi");
    await expect(page.locator("h1")).toHaveCount(1);
    await expect(page.locator("h1")).toHaveText(story.title);
    await expect(page.locator("h1 b")).toHaveCount(0);
    await expect(page).toHaveTitle(`${story.title} — Tiểu Thuyết Vô Cực`);
    const body = page.locator("body");
    await expect(body).toContainText(story.author.penName);
    await expect(body).toContainText(story.synopsis);
    await expect(body).toContainText(/3\s+chương/i);
    const links = page.locator(`a[href^="/truyen/${story.slug}/chuong-"]`);
    expect(await links.evaluateAll((all) => all.map((a) => a.getAttribute("href")))).toEqual(
      [1, 2, 5].map((n) => `/truyen/${story.slug}/chuong-${n}`),
    );
    for (const [i, chapter] of story.chapters.entries()) {
      await expect(links.nth(i)).toContainText(chapter.title);
    }
  });

  test("second_request_cached", async () => {
    const story = makeStory(uniqueSlug("cache"), [1]);
    await setMock({ responses: { [storyApi(story.slug)]: story } });
    const first = await get(storyPage(story.slug));
    expect(first.status).toBe(200);
    // The API now answers differently; a cached page must not notice, with or without cookies.
    await setMock({ responses: { [storyApi(story.slug)]: { ...story, synopsis: "bản mới" } } });
    const cookiesBefore = (await mockState()).cookies;
    const visitors: Array<Record<string, string>> = [{}, { cookie: "vc_dev=abc; theme=dark" }];
    for (const headers of visitors) {
      const again = await get(storyPage(story.slug), headers);
      expect(again.status).toBe(200);
      expect(again.html).toContain(story.synopsis);
    }
    expect(await calls(storyApi(story.slug))).toBe(1);
    expect((await mockState()).cookies, "no cookie may reach the API").toBe(cookiesBefore);
  });

  test("cookie_never_forwarded", async () => {
    const story = makeStory(uniqueSlug("cookie"), [1]);
    await setMock({ responses: { [storyApi(story.slug)]: story } });
    const before = (await mockState()).cookies;
    expect((await get(storyPage(story.slug), { cookie: "vc_dev=abc" })).status).toBe(200);
    expect(await calls(storyApi(story.slug))).toBe(1);
    expect((await mockState()).cookies).toBe(before);
  });

  test("revalidate_tag_refetches", async () => {
    const story = makeStory(uniqueSlug("lam-moi"), [1]);
    const other = makeStory(uniqueSlug("khac"), [1]);
    const api = storyApi(story.slug);
    await setMock({ responses: { [api]: story } });
    await get(storyPage(story.slug));
    expect(await calls(api)).toBe(1);

    await revalidate(`story:${other.id}`, "home", "latest", `chapter:${other.id}`);
    await get(storyPage(story.slug));
    expect(await calls(api), "unrelated tags must not render the page again").toBe(1);

    let expected = 1;
    for (const tag of [`story:${story.id}`, `story-chapters:${story.id}`]) {
      const synopsis = `sau khi làm mới ${tag}`;
      await setMock({ responses: { [api]: { ...story, synopsis } } });
      await revalidate(tag);
      expected += 1;
      expect((await get(storyPage(story.slug))).html, tag).toContain(synopsis);
      await get(storyPage(story.slug));
      expect(await calls(api), tag).toBe(expected);
    }
  });

  test("unknown_404_vi", async ({ page }) => {
    const slug = uniqueSlug("khong-co");
    const res = await page.goto(storyPage(slug));
    expect(res?.status()).toBe(404);
    await expect(page.locator("html")).toHaveAttribute("lang", "vi");
    await expect(page.locator("body")).toContainText(/không tìm thấy/i);
    expect((await get(storyPage(slug))).status).toBe(404);
    expect(await calls(storyApi(slug)), "the 404 page itself is cached").toBe(1);
  });

  test("malformed_slug_404", async () => {
    const total = async () => Object.values((await mockState()).calls).reduce((a, b) => a + b, 0);
    const before = await total();
    for (const bad of ["Kiem-Dao", "ki%E1%BA%BFm-%C4%91%E1%BA%A1o", "a_b", "a.b", "a".repeat(81)]) {
      expect((await get(storyPage(bad))).status, bad).toBe(404);
    }
    expect(await total(), "a malformed slug must not reach the API").toBe(before);
    const longest = uniqueSlug("a").padEnd(80, "a");
    expect((await get(storyPage(longest))).status).toBe(404);
    expect(await calls(storyApi(longest)), "80 characters is still a valid slug, so it is looked up").toBe(1);
  });

  test("early_404_replaced_after_latest", async () => {
    const story = makeStory(uniqueSlug("som"), [1]);
    expect((await get(storyPage(story.slug))).status).toBe(404);
    await setMock({ responses: { [storyApi(story.slug)]: story } });
    await revalidate("latest");
    const after = await get(storyPage(story.slug));
    expect(after.status, "the very next request, not a later one").toBe(200);
    expect(after.html).toContain(story.synopsis);
  });

  test("api_error_not_stored", async () => {
    const story = makeStory(uniqueSlug("loi"), [1]);
    await setMock({ responses: { [storyApi(story.slug)]: story }, down: true });
    for (let i = 0; i < 2; i += 1) {
      const failed = await get(storyPage(story.slug));
      expect(failed.status, "an API failure is an error, not a missing story").toBe(500);
      expect(failed.cacheControl).not.toContain("s-maxage");
    }
    await setMock({ down: false });
    const ok = await get(storyPage(story.slug));
    expect(ok.status).toBe(200);
    expect(ok.html).toContain(story.synopsis);
  });

  test("one_api_call_per_render", async () => {
    const story = makeStory(uniqueSlug("mot-lan"), [1]);
    await setMock({ responses: { [storyApi(story.slug)]: story } });
    const res = await get(storyPage(story.slug));
    expect(res.html).toContain("— Tiểu Thuyết Vô Cực</title>");
    expect(await calls(storyApi(story.slug)), "metadata and page share one call").toBe(1);
  });

  test("cache_lifetimes", async () => {
    const story = makeStory(uniqueSlug("thoi-han"), [1]);
    await setMock({ responses: { [storyApi(story.slug)]: story } });
    expect((await get(storyPage(story.slug))).cacheControl).toMatch(/s-maxage=300\b/);
    expect((await get(storyPage(uniqueSlug("vang")))).cacheControl).toMatch(/s-maxage=60\b/);
  });

  test("noindex_on_test", async () => {
    const story = makeStory(uniqueSlug("noindex"), [1]);
    await setMock({ responses: { [storyApi(story.slug)]: story } });
    expect((await get(storyPage(story.slug))).html).toMatch(/<meta name="robots" content="noindex[^"]*"/);
  });

  test("almost_no_first_party_js", async () => {
    const story = makeStory(uniqueSlug("nhe"), [1, 2]);
    await setMock({ responses: { [storyApi(story.slug)]: story } });
    const { html } = await get(storyPage(story.slug));
    expect(html, "the page loads its framework scripts from /_next/").toContain("/_next/static/chunks/");
    const route = await firstPartyScriptBytes(html, "/truyen/");
    console.log("story route scripts:", route.bytes, "bytes gzip,", route.files.join(" "));
    expect(route.bytes, route.files.join("\n")).toBeLessThan(2048);
    const all = await firstPartyScriptBytes(html);
    expect(all.bytes, `with the site-wide files: ${all.files.join("\n")}`).toBeLessThan(5120);
  });
});
