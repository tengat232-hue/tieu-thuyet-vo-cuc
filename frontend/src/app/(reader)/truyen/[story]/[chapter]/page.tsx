import type { Metadata } from "next";
import { ReadBeacon } from "../../../../../components/domain/ReadBeacon";
import { type BlockDocument, ChapterContent } from "../../../../../lib/blocks/render";
import { loadChapter } from "../../../../../lib/data/chapter";

type Props = { params: Promise<{ story: string; chapter: string }> };

export function generateStaticParams() {
  return [];
}

export async function generateMetadata({ params }: Props): Promise<Metadata> {
  const { story, chapter } = await params;
  const c = await loadChapter(story, chapter);
  return {
    title: `${c.title} — ${c.storyTitle}`,
    robots: { index: process.env.VOCUC_PUBLIC_INDEXABLE === "true" },
  };
}

export default async function ChapterPage({ params }: Props) {
  const { story, chapter } = await params;
  const c = await loadChapter(story, chapter);
  console.log(JSON.stringify({ msg: "render chapter", chapterId: c.id }));
  const base = `/truyen/${c.storySlug}`;
  return (
    <main>
      <a href={base}>{c.storyTitle}</a>
      <h1>{c.title}</h1>
      <article>
        <ChapterContent doc={c.content as BlockDocument} />
      </article>
      <nav>
        {c.prev ? <a href={`${base}/chuong-${c.prev}`}>Chương trước</a> : null}
        {c.next ? <a href={`${base}/chuong-${c.next}`}>Chương sau</a> : null}
      </nav>
      <ReadBeacon chapterId={c.id} wordCount={c.wordCount} />
    </main>
  );
}
