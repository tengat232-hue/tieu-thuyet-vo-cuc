import { notFound } from "next/navigation";
import { cache } from "react";
import { serverApi } from "../api/server";
import { cachePage } from "../cache-page";
import { tags } from "../cache-tags";
import { isSlug } from "./story";

const SEGMENT = /^chuong-([1-9]\d{0,5})$/;

export const loadChapter = cache(async (slug: string, segment: string) => {
  const number = Number(SEGMENT.exec(segment)?.[1] ?? 0);
  if (!isSlug(slug) || number < 1 || number > 100_000) notFound();
  const res = await serverApi.get("/api/v1/stories/{slug}/chapters/{number}", { slug, number }, { tags: [] });
  if (res.ok) {
    await cachePage({ tags: [tags.chapter(res.data.id), tags.storyChapters(res.data.storyId)], revalidate: false });
    return res.data;
  }
  if (res.error.status !== 404) throw new Error(`chapter: ${res.error.code}`);
  await cachePage({ tags: [tags.latest], revalidate: 60 });
  return notFound();
});
