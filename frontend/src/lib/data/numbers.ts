import type { components } from "../api/schema";
import { serverApi } from "../api/server";

export type StoryNumber = components["schemas"]["StoryNumberDto"];

/**
 * Reads/rating for every visible story from `/story-numbers` (stats and
 * community tables, served by the server crate), keyed by slug. Home,
 * story page and related merge these same rows, so a story's numbers are
 * identical on every screen. Empty map when the API does not answer.
 */
export async function getStoryNumbers(): Promise<Map<string, StoryNumber>> {
  try {
    const result = await serverApi.get("/api/v1/story-numbers", {}, { tags: [] });
    if (result.ok) return new Map(result.data.items.map((n) => [n.slug, n]));
  } catch {
    // No API address, as during `next build`.
  }
  return new Map();
}
