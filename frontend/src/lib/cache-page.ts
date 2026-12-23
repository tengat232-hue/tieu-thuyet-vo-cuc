import { unstable_cache } from "next/cache";

/**
 * Attaches tags and a maximum age to the page being rendered. Call it after the fetch.
 * Next.js gives the tags and the shortest age of everything a page reads from its cache to the
 * page itself, so the value is of no interest (FRONTEND-ARCHITECTURE §2.1).
 */
export async function cachePage(opts: { tags: string[]; revalidate: number | false }): Promise<void> {
  await unstable_cache(async () => 1, ["cache-page", String(opts.revalidate), ...opts.tags], opts)();
}
