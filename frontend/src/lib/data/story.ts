import { notFound } from "next/navigation";
import { cache } from "react";
import { serverApi } from "../api/server";
import { cachePage } from "../cache-page";
import { tags } from "../cache-tags";

const SLUG = /^[a-z0-9-]{1,80}$/;

export const isSlug = (value: string) => SLUG.test(value);

export const loadStory = cache(async (slug: string) => {
  if (!isSlug(slug)) notFound();
  const res = await serverApi.get("/api/v1/stories/{slug}", { slug }, { tags: [] });
  if (res.ok) {
    await cachePage({ tags: [tags.story(res.data.id), tags.storyChapters(res.data.id)], revalidate: 300 });
    return res.data;
  }
  if (res.error.status !== 404) throw new Error(`story: ${res.error.code}`);
  await cachePage({ tags: [tags.latest], revalidate: 60 });
  return notFound();
});
