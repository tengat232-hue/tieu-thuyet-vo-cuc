/**
 * Cache tags shared with the backend (INTEGRATION §8.3). They use ids, never slugs.
 * `pnpm check:contracts` compares TAG_PATTERNS with `kernel::CacheTag::all_patterns()`.
 */
export const TAG_PATTERNS: readonly string[] = [
  "story:{uuid}",
  "chapter:{uuid}",
  "story-chapters:{uuid}",
  "genre:{id}",
  "tag:{uuid}",
  "home",
  "rankings:{kind}",
  "latest",
  "announcement",
];

export const tags = {
  story: (id: string) => `story:${id}`,
  chapter: (id: string) => `chapter:${id}`,
  /** Every chapter page of a story. Only for a change that shows on all of them. */
  storyChapters: (id: string) => `story-chapters:${id}`,
  genre: (id: number) => `genre:${id}`,
  tag: (id: string) => `tag:${id}`,
  home: "home",
  rankings: (kind: string) => `rankings:${kind}`,
  latest: "latest",
  announcement: "announcement",
};
