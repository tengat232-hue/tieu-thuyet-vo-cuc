import { accountApi, accountUpload } from "./account";

export type Genre = { slug: string; name: string; storyCount: number };
export type CatalogStory = {
  id: string;
  slug: string;
  title: string;
  synopsis: string;
  author: string;
  genre: string | null;
  genreSlug: string | null;
  coverUrl: string | null;
  progress: string;
  publishedChapterCount: number;
  lastChapterAt: string | null;
  reads: number;
  ratingAverage: number | null;
  ratingCount: number;
};
export type CatalogPage = {
  items: CatalogStory[];
  page: number;
  pageSize: number;
  total: number;
};
export type StudioStory = {
  id: string;
  slug: string;
  title: string;
  synopsis: string;
  genreSlug: string | null;
  genre: string | null;
  coverUrl: string | null;
  reviewState: string;
  progress: string;
  publishedChapterCount: number;
};
export type StudioChapter = {
  id: string;
  storyId: string;
  number: number | null;
  title: string;
  state: string;
  body: string;
  wordCount: number;
};

export const getGenres = () => accountApi<{ items: Genre[] }>("GET", "/genres");
export const getCatalog = (genre: string | null, page: number) =>
  accountApi<CatalogPage>(
    "GET",
    `/catalog/stories?page=${page}&pageSize=12${genre ? `&genre=${encodeURIComponent(genre)}` : ""}`,
  );
export const searchStories = (q: string, page: number) =>
  accountApi<CatalogPage>(
    "GET",
    `/search?q=${encodeURIComponent(q)}&page=${page}&pageSize=12`,
  );
export const getMyStories = () =>
  accountApi<{ items: StudioStory[] }>("GET", "/studio/stories");
export const createStory = (body: { title: string; synopsis: string; genreSlug: string | null }) =>
  accountApi<StudioStory>("POST", "/studio/stories", body);
export const updateStory = (
  id: string,
  body: { title: string; synopsis: string; genreSlug: string | null },
) => accountApi<StudioStory>("PATCH", `/studio/stories/${id}`, body);
export const uploadCover = (id: string, file: File) =>
  accountUpload<{ coverUrl: string }>(`/studio/stories/${id}/cover`, file);
export const getChapters = (storyId: string) =>
  accountApi<{ items: StudioChapter[] }>("GET", `/studio/stories/${storyId}/chapters`);
export const createChapter = (storyId: string, body: { title: string; body: string }) =>
  accountApi<StudioChapter>("POST", `/studio/stories/${storyId}/chapters`, body);
export const updateChapter = (id: string, body: { title: string; body: string }) =>
  accountApi<StudioChapter>("PATCH", `/studio/chapters/${id}`, body);
export const publishChapter = (id: string) =>
  accountApi<StudioChapter>("POST", `/studio/chapters/${id}/publish`, {});
