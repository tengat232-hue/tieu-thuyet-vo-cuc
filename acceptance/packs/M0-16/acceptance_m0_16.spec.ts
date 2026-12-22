/**
 * Acceptance tests for M0-16 (chapter page, on-demand ISR, read beacon) against the
 * production build. Written by the chief engineer (ADR-048). PROTECTED: a module
 * branch must not change it. The harness belongs to the M0-15 pack.
 */
import { randomUUID } from "node:crypto";
import { devices, expect, test } from "@playwright/test";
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
  webLog,
} from "./harness";

const SYLLABLES = ["trời", "đất", "kiếm", "khách", "giang", "hồ", "người", "đi", "qua", "núi", "rừng", "sương"];

function paragraph(seed: number, words: number): string {
  return Array.from({ length: words }, (_, i) => SYLLABLES[(seed * 7 + i * i + i) % SYLLABLES.length]).join(" ");
}

function makeChapter(slug: string, number: number, prev: number | null, next: number | null) {
  const paragraphs = Array.from({ length: 60 }, (_, i) => ({
    id: `p${i + 1}`,
    type: "paragraph",
    text: `Đoạn ${i + 1}: ${paragraph(i + number, 48)}.`,
    marks: i === 0 ? [{ mark: "bold", start: 0, end: 6 }] : [],
  }));
  return {
    id: randomUUID(),
    storyId: randomUUID(),
    storySlug: slug,
    storyTitle: `Truyện ${slug}`,
    number,
    title: `Chương ${number}: <i>Khởi hành</i> ${slug}`,
    publishedAt: "2026-12-20T10:00:00Z",
    wordCount: 3000,
    content: {
      version: 1,
      blocks: [...paragraphs, { id: "s1", type: "scene_break", text: "", marks: [] }],
    },
    prev,
    next,
  };
}

const chapterApi = (slug: string, n: number) => `${storyApi(slug)}/chapters/${n}`;
const chapterPage = (slug: string, n: number | string) => `${storyPage(slug)}/chuong-${n}`;

async function serve(prefix: string, number = 5, prev: number | null = 3, next: number | null = 6) {
  const slug = uniqueSlug(prefix);
  const chapter = makeChapter(slug, number, prev, next);
  const api = chapterApi(slug, number);
  await setMock({ responses: { [api]: chapter } });
  return { slug, chapter, api, path: chapterPage(slug, number) };
}

test.describe("chapter", () => {
  test.afterEach(async () => {
    await setMock({ down: false });
  });

  test("renders_blocks_and_nav", async ({ page }) => {
    const { slug, chapter, path } = await serve("noi-dung");
    expect((await page.goto(path))?.status()).toBe(200);
    await expect(page.locator("html")).toHaveAttribute("lang", "vi");
    await expect(page.locator("h1")).toHaveCount(1);
    await expect(page.locator("h1")).toHaveText(chapter.title);
    await expect(page.locator("h1 i")).toHaveCount(0);
    await expect(page).toHaveTitle(`${chapter.title} — ${chapter.storyTitle}`);
    expect(await page.locator("p[data-pid]").allTextContents()).toEqual(
      chapter.content.blocks.filter((b) => b.type === "paragraph").map((b) => b.text),
    );
    await expect(page.locator("#p-p1 strong")).toHaveText("Đoạn 1");
    await expect(page.locator(`a[href="/truyen/${slug}"]`).first()).toContainText(chapter.storyTitle);
    // The neighbours come from the API: chapter 4 does not exist here.
    await expect(page.locator(`a[href="${chapterPage(slug, 3)}"]`)).not.toHaveCount(0);
    await expect(page.locator(`a[href="${chapterPage(slug, 6)}"]`)).not.toHaveCount(0);
    await expect(page.locator(`a[href="${chapterPage(slug, 4)}"]`)).toHaveCount(0);
  });

  test("first_and_last_have_no_dead_links", async () => {
    const { slug, path } = await serve("mot-chuong", 1, null, null);
    const { status, html } = await get(path);
    expect(status).toBe(200);
    expect(html).toContain(`href="/truyen/${slug}"`);
    expect(html).not.toMatch(/<a [^>]*href="\/truyen\/[^"]*\/chuong-/);
  });

  test("second_request_cached", async () => {
    const { chapter, api, path } = await serve("cache");
    const first = await get(path);
    expect(first.status).toBe(200);
    expect(first.html).toContain(`— ${chapter.storyTitle}</title>`);
    expect(first.cacheControl, "kept until it is revalidated").toMatch(/s-maxage=31536000\b/);
    expect(await calls(api), "metadata and page share one call").toBe(1);
    await setMock({ responses: { [api]: { ...chapter, storyTitle: "Tên khác" } } });
    const cookies = (await mockState()).cookies;
    expect((await get(path, { cookie: "vc_dev=abc" })).html).not.toContain("Tên khác");
    expect(await calls(api)).toBe(1);
    expect((await mockState()).cookies).toBe(cookies);
  });

  test("revalidate_refetches", async () => {
    const { chapter, api, path } = await serve("lam-moi");
    await get(path);
    let expected = 1;
    for (const tag of [`chapter:${chapter.id}`, `story-chapters:${chapter.storyId}`]) {
      const storyTitle = `Tên sau ${tag}`;
      await setMock({ responses: { [api]: { ...chapter, storyTitle } } });
      await revalidate(tag);
      expected += 1;
      expect((await get(path)).html, tag).toContain(storyTitle);
      await get(path);
      expect(await calls(api), tag).toBe(expected);
    }
  });

  test("story_tag_does_not_refetch", async () => {
    const { chapter, api, path } = await serve("giu-nguyen");
    await get(path);
    // What every publish in this story revalidates, minus the new chapter and its neighbours.
    await revalidate(`story:${chapter.storyId}`, "home", "latest", `chapter:${randomUUID()}`);
    expect((await get(path)).status).toBe(200);
    expect(await calls(api), "a publish must not render every chapter again").toBe(1);
  });

  test("early_404_replaced_after_latest", async () => {
    const slug = uniqueSlug("som");
    const path = chapterPage(slug, 2);
    const early = await get(path);
    expect(early.status).toBe(404);
    expect(early.html).toMatch(/không tìm thấy/i);
    expect(early.cacheControl).toMatch(/s-maxage=60\b/);
    expect((await get(path)).status).toBe(404);
    expect(await calls(chapterApi(slug, 2)), "the 404 itself is cached").toBe(1);
    await setMock({ responses: { [chapterApi(slug, 2)]: makeChapter(slug, 2, 1, null) } });
    await revalidate("latest");
    expect((await get(path)).status, "the very next request, not a later one").toBe(200);
  });

  test("api_error_not_stored", async () => {
    const { path } = await serve("loi");
    await setMock({ down: true });
    for (let i = 0; i < 2; i += 1) {
      const failed = await get(path);
      expect(failed.status).toBe(500);
      expect(failed.cacheControl).not.toContain("s-maxage");
    }
    await setMock({ down: false });
    expect((await get(path)).status).toBe(200);
  });

  test("invalid_n_404", async () => {
    const story = makeStory(uniqueSlug("so-sai"), [1]);
    const total = async () => Object.values((await mockState()).calls).reduce((a, b) => a + b, 0);
    const before = await total();
    const bad = ["0", "100001", "01", "1.5", "-1", "+1", "1e3", "abc", "", "1a", "%201", "99999999999999999999"];
    for (const n of bad) expect((await get(chapterPage(story.slug, n))).status, `chuong-${n}`).toBe(404);
    for (const segment of ["5", "chuong5", "xchuong-5", "Chuong-5"]) {
      expect((await get(`${storyPage(story.slug)}/${segment}`)).status, segment).toBe(404);
    }
    expect((await get(chapterPage("Slug_Sai", 1))).status).toBe(404);
    expect(await total(), "an invalid address must not reach the API").toBe(before);
    await get(chapterPage(story.slug, 100000));
    expect(await calls(chapterApi(story.slug, 100000)), "100000 is still valid").toBe(1);
  });

  test("render_logged_once", async () => {
    const { chapter, path } = await serve("nhat-ky");
    for (let i = 0; i < 3; i += 1) await get(path);
    const renders = () =>
      webLog()
        .split("\n")
        .filter((line) => line.startsWith("{"))
        .map((line) => JSON.parse(line) as { msg?: string; chapterId?: string })
        .filter((entry) => entry.msg === "render chapter" && entry.chapterId === chapter.id).length;
    await expect.poll(renders).toBe(1);
    await revalidate(`chapter:${chapter.id}`);
    await get(path);
    await expect.poll(renders).toBe(2);
  });

  test("single_render_under_50_concurrent", async () => {
    const { api, path } = await serve("dong-thoi");
    const all = await Promise.all(Array.from({ length: 50 }, () => get(path)));
    expect(all.map((r) => r.status)).toEqual(Array(50).fill(200));
    expect(await calls(api)).toBe(1);
  });

  test("noindex_on_test", async () => {
    const { path } = await serve("noindex");
    expect((await get(path)).html).toMatch(/<meta name="robots" content="noindex[^"]*"/);
  });

  test("js_budget_5kb", async () => {
    const { path } = await serve("ngan-sach");
    const { files, bytes } = await firstPartyScriptBytes((await get(path)).html);
    expect(bytes, "the read beacon needs a script").toBeGreaterThan(0);
    expect(bytes, files.join("\n")).toBeLessThan(5 * 1024);
  });

  test("beacon_request_sent", async ({ page }) => {
    const { chapter, path } = await serve("doc");
    const sent = async () => (await mockState()).reads.filter((r) => r.chapterId === chapter.id);
    await page.goto(path);
    await page.waitForLoadState("load");
    expect(await sent(), "opening a chapter is not reading it").toEqual([]);
    await expect(async () => {
      await page.evaluate(() => {
        window.scrollTo(0, document.documentElement.scrollHeight);
        window.dispatchEvent(new Event("scroll"));
      });
      expect((await sent()).length).toBe(1);
    }).toPass({ timeout: 10_000 });
    const [read] = await sent();
    expect(read?.scrollPct).toBeGreaterThanOrEqual(80);
    expect(read?.scrollPct).toBeLessThanOrEqual(100);
    expect(Number.isInteger(read?.scrollPct) && Number.isInteger(read?.ms)).toBe(true);
    await page.reload();
    await page.evaluate(() => window.scrollTo(0, document.documentElement.scrollHeight));
    await page.goto("about:blank");
    expect((await sent()).length, "not again on the same day").toBe(1);
  });
});

test.describe("chapter", () => {
  test.use({ javaScriptEnabled: false });

  test("no_js_readable", async ({ page }) => {
    const { slug, path } = await serve("khong-js");
    await page.goto(path);
    await expect(page.locator("#p-p1")).toBeVisible();
    await expect(page.locator("p[data-pid]")).toHaveCount(60);
    await page.locator(`a[href="/truyen/${slug}/chuong-6"]`).first().click();
    await expect(page).toHaveURL(new RegExp(`/truyen/${slug}/chuong-6$`));
  });
});

test.describe("chapter", () => {
  const pixel7 = devices["Pixel 7"];
  test.use({
    viewport: pixel7.viewport,
    userAgent: pixel7.userAgent,
    deviceScaleFactor: pixel7.deviceScaleFactor,
    isMobile: pixel7.isMobile,
    hasTouch: pixel7.hasTouch,
  });

  test("fcp_pixel7_under_1500ms", async ({ page, context }) => {
    const { path } = await serve("nhanh");
    await get(path); // rendered once, as after a warm-up
    const cdp = await context.newCDPSession(page);
    await cdp.send("Emulation.setCPUThrottlingRate", { rate: 4 });
    await cdp.send("Network.enable");
    // Fast 3G as in the M0-13 pack: 1.6 Mbps down, 750 Kbps up, 150 ms.
    await cdp.send("Network.emulateNetworkConditions", {
      offline: false,
      downloadThroughput: 180_000,
      uploadThroughput: 84_375,
      latency: 150,
    });
    const samples: number[] = [];
    for (let i = 0; i < 5; i += 1) {
      await cdp.send("Network.clearBrowserCache");
      await page.goto(path);
      await expect(page.locator("#p-p1")).toBeVisible();
      samples.push(
        await page.evaluate(
          () =>
            new Promise<number>((resolve) => {
              new PerformanceObserver((list) => {
                const entry = list.getEntriesByName("first-contentful-paint")[0];
                if (entry) resolve(entry.startTime);
              }).observe({ type: "paint", buffered: true });
            }),
        ),
      );
    }
    samples.sort((a, b) => a - b);
    console.log(`first contentful paint, 5 runs (ms): ${samples.map((ms) => Math.round(ms)).join(", ")}`);
    expect(samples[2], "median of 5 cold-browser runs").toBeLessThan(1500);
  });
});
