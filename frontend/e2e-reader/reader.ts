/** Shared helpers of the reader tests (UI-04). Protected (ADR-048): do not edit. */
import { randomBytes, randomUUID } from "node:crypto";
import { expect, type Page } from "@playwright/test";

const API = "http://127.0.0.1:8131";

export type Logged = {
  method: string;
  path: string;
  query: Record<string, string>;
  body?: Record<string, unknown>;
  csrf: string | null;
};
export type Answer = { status: number; json?: unknown; code?: string };

const post = async (path: string, body: unknown) => {
  const res = await fetch(`${API}${path}`, { method: "POST", body: JSON.stringify(body) });
  expect(res.status, path).toBe(200);
};

export const reset = () => post("/_t/reset", {});
export const plan = (answers: Record<string, Answer>) => post("/_t/set", { answers });
export const policy = (csp: string) => post("/_t/set", { csp });

export async function requests(method: string, path: string): Promise<Logged[]> {
  const { log } = (await (await fetch(`${API}/_t/log`)).json()) as { log: Logged[] };
  return log.filter((entry) => entry.method === method && entry.path === path);
}

export async function log(): Promise<Logged[]> {
  return ((await (await fetch(`${API}/_t/log`)).json()) as { log: Logged[] }).log;
}

export async function unplanned(): Promise<string[]> {
  return ((await (await fetch(`${API}/_t/log`)).json()) as { unplanned: string[] }).unplanned;
}

const WORDS = ["trời", "đất", "kiếm", "khách", "giang", "hồ", "người", "đi", "qua", "núi", "rừng", "sương"];

export type Story = { slug: string; id: string; page: (n: number) => string; ids: string[] };

/** Chapters 1 to `last` of a new story, 60 paragraphs each: p1 to p60. */
export async function newStory(last = 3, ids = Array.from({ length: 60 }, (_, i) => `p${i + 1}`)): Promise<Story> {
  const story: Story = {
    slug: `doc-${randomBytes(5).toString("hex")}`,
    id: randomUUID(),
    page: (n) => `/truyen/${story.slug}/chuong-${n}`,
    ids,
  };
  await putChapters(story, last, ids);
  return story;
}

export async function putChapters(story: Story, last: number, ids: string[]): Promise<void> {
  const chapters: Record<string, unknown> = {};
  for (let number = 1; number <= last; number += 1) {
    chapters[`/api/v1/stories/${story.slug}/chapters/${number}`] = {
      id: randomUUID(),
      storyId: story.id,
      storySlug: story.slug,
      storyTitle: `Kiếm <b>Tôn</b> ${"W".repeat(60)}`,
      number,
      title: `Chương ${number}: <i>Khởi hành</i> ${"M".repeat(60)}`,
      publishedAt: "2026-12-20T10:00:00Z",
      wordCount: 3000,
      content: {
        version: 1,
        blocks: ids.map((id, i) => ({
          id,
          type: "paragraph",
          text: `Đoạn ${i + 1}: ${Array.from({ length: 30 + ((i * 7) % 23) }, (_, k) => WORDS[(i * 5 + k * k) % WORDS.length]).join(" ")}.`,
          marks: [],
        })),
      },
      prev: number > 1 ? number - 1 : null,
      next: number < last ? number + 1 : null,
    };
  }
  await post("/_t/set", { chapters });
}

/** Opens a chapter and waits until its scripts run: then the button opens the settings. */
export async function open(page: Page, url: string): Promise<void> {
  expect((await page.goto(url))?.status()).toBe(200);
  await ready(page);
}

export async function ready(page: Page): Promise<void> {
  await expect(page.locator("html")).toHaveAttribute("data-reader-ready", "");
}

/** Distance of a paragraph from the top of the window. */
export const topOf = (page: Page, pid: string) =>
  page.evaluate((id) => document.getElementById(`p-${id}`)!.getBoundingClientRect().top, pid);

/** Puts a paragraph 40 px under the top of the window, so that it is the place; waits for the scroll event. */
export async function readTo(page: Page, pid: string): Promise<void> {
  await page.evaluate(
    (id) =>
      new Promise<void>((done) => {
        addEventListener("scroll", () => done(), { once: true });
        const top = document.getElementById(`p-${id}`)!.getBoundingClientRect().top + scrollY - 40;
        scrollTo({ top, behavior: "instant" });
      }),
    pid,
  );
}

export const stored = (page: Page, story: Story) =>
  page.evaluate((id) => JSON.parse(localStorage.getItem(`vc_progress:${id}`) ?? "null") as Record<string, unknown> | null, story.id);
