import { accountApi } from "./account";
import type { components } from "./schema";

/** Community + admin calls (Release 0.9 step 5, issue #367). */
export type Comment = components["schemas"]["CommentDto"];
export type Community = components["schemas"]["CommunityDto"];
export type Ranking = components["schemas"]["RankingDto"];
export type AdminOverview = components["schemas"]["AdminOverviewDto"];

const enc = encodeURIComponent;

export const getComments = (slug: string, chapter?: number) =>
  accountApi<{ items: Comment[] }>(
    "GET",
    `/stories/${enc(slug)}/comments${chapter ? `?chapter=${chapter}` : ""}`,
  );

export const postComment = (
  slug: string,
  body: string,
  chapterNumber?: number,
  parentId?: string,
) =>
  accountApi<Comment>("POST", `/stories/${enc(slug)}/comments`, {
    body,
    chapterNumber: chapterNumber ?? null,
    parentId: parentId ?? null,
  });

export const getCommunity = (slug: string) =>
  accountApi<Community>("GET", `/stories/${enc(slug)}/community`);

export const putRating = (slug: string, score: number) =>
  accountApi<Community>("PUT", `/stories/${enc(slug)}/rating`, { score });

export type StoryNumber = components["schemas"]["StoryNumberDto"];

/** Reads/rating per story slug, the same rows Home and the story page use. */
export const getStoryNumbers = () =>
  accountApi<{ items: StoryNumber[] }>("GET", "/story-numbers");

export const getRankings = (period: "day" | "week" | "all") =>
  accountApi<Ranking>("GET", `/rankings?period=${period}`);

export const getAdminOverview = () =>
  accountApi<AdminOverview>("GET", "/admin/demo/overview");

export const hideStory = (id: string, hidden: boolean) =>
  accountApi<{ hidden: boolean }>("POST", `/admin/demo/stories/${enc(id)}/hide`, { hidden });

export const hideComment = (id: string, hidden: boolean) =>
  accountApi<{ hidden: boolean }>("POST", `/admin/demo/comments/${enc(id)}/hide`, { hidden });
