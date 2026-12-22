import type { Metadata } from "next";
import { loadStory } from "../../../../lib/data/story";

type Props = { params: Promise<{ story: string }> };

export function generateStaticParams() {
  return [];
}

export async function generateMetadata({ params }: Props): Promise<Metadata> {
  const story = await loadStory((await params).story);
  return {
    title: `${story.title} — Tiểu Thuyết Vô Cực`,
    robots: { index: process.env.VOCUC_PUBLIC_INDEXABLE === "true" },
  };
}

export default async function StoryPage({ params }: Props) {
  const story = await loadStory((await params).story);
  return (
    <main>
      <h1>{story.title}</h1>
      <p>{story.author.penName}</p>
      <p>{story.synopsis}</p>
      <p>{`${story.publishedChapterCount} chương`}</p>
      <ol>
        {story.chapters.map((c) => (
          <li key={c.number}>
            <a href={`/truyen/${story.slug}/chuong-${c.number}`}>{c.title}</a>
          </li>
        ))}
      </ol>
    </main>
  );
}
