import { unstable_cache } from "next/cache";

/** Attaches tags and a maximum age to the page being rendered. Call it after the fetch. */
export async function cachePage(opts: { tags: string[]; revalidate: number | false }): Promise<void> {
  await unstable_cache(async () => 1, ["cache-page", String(opts.revalidate), ...opts.tags], opts)();
}
