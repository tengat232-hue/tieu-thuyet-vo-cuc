import type { Metadata } from "next";
import { notFound } from "next/navigation";
import { getStory } from "../../../../lib/data/story";

type Props = { params: Promise<{ story: string }> };

/** Nothing is built in advance; each page is stored on its first visit. Without this the route renders on every request. */
export function generateStaticParams() {
  return [];
}

async function load(params: Props["params"]) {
  const { story: slug } = await params;
  const story = await getStory(slug);
  if (!story) notFound();
  return { slug, story };
}

export async function generateMetadata({ params }: Props): Promise<Metadata> {
  const { story } = await load(params);
  return {
    title: `${story.title} — Tiểu Thuyết Vô Cực`,
    robots: { index: process.env.VOCUC_PUBLIC_INDEXABLE === "true" },
  };
}

// No loading.tsx or <Suspense> above this: once streaming starts, a missing story answers 200.
export default async function StoryPage({ params }: Props) {
  const { slug, story } = await load(params);
  return (
    <main>
      <h1>{story.title}</h1>
      <p>{`Tác giả: ${story.author.penName}`}</p>
      <p>{story.synopsis}</p>
      <h2>Danh sách chương</h2>
      <p>{`${story.publishedChapterCount} chương`}</p>
      <ul>
        {story.chapters.map(({ number, title }) => (
          <li key={number}>
            <a href={`/truyen/${slug}/chuong-${number}`}>{`Chương ${number}: ${title}`}</a>
          </li>
        ))}
      </ul>
    </main>
  );
}
