import { cache } from "react";
import type { components } from "../api/schema";
import { serverApi } from "../api/server";
import { cachePage } from "../cache-page";
import { tags } from "../cache-tags";

/** The API answers 422 for any other slug (M0-08). */
const SLUG = /^[a-z0-9-]{1,80}$/;

/** Every publish revalidates `latest`, so a page requested too early does not stay 404. */
async function missing(): Promise<null> {
  await cachePage({ tags: [tags.latest], revalidate: 60 });
  return null;
}

/**
 * The story for the page being rendered, or null when there is none. It also sets how long the
 * page is cached. Any other API failure throws, so the page is not stored.
 * `cache()` lets the metadata and the page share one API call.
 */
export const getStory = cache(async (slug: string): Promise<components["schemas"]["StoryDto"] | null> => {
  if (!SLUG.test(slug)) return missing();

  // No `revalidate`: the id is not known yet, and an answer stored without its id tag would
  // survive a revalidation.
  const result = await serverApi.get("/api/v1/stories/{slug}", { slug }, { tags: [] });
  if (result.ok) {
    const { id } = result.data;
    await cachePage({ tags: [tags.story(id), tags.storyChapters(id)], revalidate: 300 });
    return result.data;
  }

  const { status, code, requestId } = result.error;
  if (status === 404) return missing();
  // For the server log only: readers see error.tsx.
  throw new Error(`story ${slug}: the API answered ${status} ${code}, request ${requestId ?? "unknown"}`);
});
