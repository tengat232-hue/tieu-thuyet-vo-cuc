import type { components } from "../api/schema";
import { serverApi } from "../api/server";
import { cachePage } from "../cache-page";
import { tags } from "../cache-tags";

type ListedStory = components["schemas"]["ListedStoryDto"];

/** The list, or the reason why there is none. */
async function load(): Promise<ListedStory[] | string> {
  try {
    const result = await serverApi.get("/api/v1/stories", {}, { tags: [] });
    if (result.ok) return Array.isArray(result.data?.items) ? result.data.items : "the API sent no list";
    const { status, code, requestId } = result.error;
    return `the API answered ${status} ${code}, request ${requestId ?? "unknown"}`;
  } catch (error) {
    // No API address, as during `next build`.
    return String(error);
  }
}

/**
 * The stories updated last, or null when the API failed: `/` is also the container's health
 * check, so it must not fail with the API. It also sets how long the page is cached; a page
 * without the list is replaced soon.
 */
export async function getNewestStories(): Promise<ListedStory[] | null> {
  const stories = await load();
  const failed = typeof stories === "string";
  await cachePage({ tags: [tags.home, tags.latest], revalidate: failed ? 10 : 60 });
  if (!failed) return stories;
  console.error(`home: ${stories}`); // readers see a notice instead
  return null;
}
