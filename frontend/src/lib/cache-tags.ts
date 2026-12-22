export const TAG_PATTERNS = [
  "story:{uuid}",
  "chapter:{uuid}",
  "story-chapters:{uuid}",
  "genre:{id}",
  "tag:{uuid}",
  "home",
  "rankings:{kind}",
  "latest",
  "announcement",
] as const;

export const tags = {
  story: (id: string) => `story:${id}`,
  chapter: (id: string) => `chapter:${id}`,
  storyChapters: (id: string) => `story-chapters:${id}`,
  genre: (id: number) => `genre:${id}`,
  tag: (id: string) => `tag:${id}`,
  home: "home",
  rankings: (kind: string) => `rankings:${kind}`,
  latest: "latest",
  announcement: "announcement",
} as const;
