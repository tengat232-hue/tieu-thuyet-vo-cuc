import { cache } from "react";
import type { components } from "../api/schema";
import { serverApi } from "../api/server";
import { cachePage } from "../cache-page";
import { tags } from "../cache-tags";

/** The API answers 422 for any other slug (M0-08). */
const SLUG = /^[a-z0-9-]{1,80}$/;

/** `chuong-1` to `chuong-100000`: one address for each chapter. */
const SEGMENT = /^chuong-([1-9]\d{0,4}|100000)$/;

/** Every publish revalidates `latest`, so a page requested too early does not stay 404. */
async function missing(): Promise<null> {
  await cachePage({ tags: [tags.latest], revalidate: 60 });
  return null;
}

/**
 * The chapter for the page being rendered, or null when there is none. `segment` is the last part
 * of the address, such as `chuong-5`. It also sets how long the page is cached. Any other API
 * failure throws, so the page is not stored.
 * `cache()` lets the metadata and the page share one API call.
 */
export const getChapter = cache(
  async (slug: string, segment: string): Promise<components["schemas"]["ChapterDto"] | null> => {
    const number = Number(SEGMENT.exec(segment)?.[1]);
    if (!SLUG.test(slug) || !number) return missing();

    // No `revalidate`: the ids are not known yet, and an answer stored without its id tags would
    // survive a revalidation.
    const result = await serverApi.get(
      "/api/v1/stories/{slug}/chapters/{number}",
      { slug, number },
      { tags: [] },
    );
    if (result.ok) {
      const { id, storyId } = result.data;
      // Never `story:{storyId}`: every publish revalidates it (INTEGRATION §8.3).
      await cachePage({ tags: [tags.chapter(id), tags.storyChapters(storyId)], revalidate: false });
      return result.data;
    }

    const { status, code, requestId } = result.error;
    if (status === 404) return missing();
    // For the server log only: readers see error.tsx.
    throw new Error(
      `chapter ${slug}/${number}: the API answered ${status} ${code}, request ${requestId ?? "unknown"}`,
    );
  },
);
