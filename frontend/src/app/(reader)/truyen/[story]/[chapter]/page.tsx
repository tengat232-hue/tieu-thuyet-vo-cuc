import type { Metadata } from "next";
import { notFound } from "next/navigation";
import { ReadBeacon } from "../../../../../components/domain/ReadBeacon";
import { ChapterContent } from "../../../../../lib/blocks/render";
import { getChapter } from "../../../../../lib/data/chapter";

type Props = { params: Promise<{ story: string; chapter: string }> };

/** Nothing is built in advance; each page is stored on its first visit. Without this the route renders on every request. */
export function generateStaticParams() {
  return [];
}

async function load(params: Props["params"]) {
  const { story: slug, chapter: segment } = await params;
  const chapter = await getChapter(slug, segment);
  if (!chapter) notFound();
  return { storyPath: `/truyen/${slug}`, chapter };
}

export async function generateMetadata({ params }: Props): Promise<Metadata> {
  const { chapter } = await load(params);
  return {
    title: `${chapter.title} — ${chapter.storyTitle}`,
    robots: { index: process.env.VOCUC_PUBLIC_INDEXABLE === "true" },
  };
}

// No loading.tsx or <Suspense> above this: once streaming starts, a missing chapter answers 200.
export default async function ChapterPage({ params }: Props) {
  const { storyPath, chapter } = await load(params);
  const { id, title, storyTitle, wordCount, content, prev, next } = chapter;
  console.log(JSON.stringify({ msg: "render chapter", chapterId: id })); // IC-3 counts these lines
  return (
    <main>
      <p>
        <a href={storyPath}>{storyTitle}</a>
      </p>
      <article>
        <h1>{title}</h1>
        <ChapterContent doc={content} />
      </article>
      {(prev || next) && (
        <nav aria-label="Chuyển chương">
          {prev && (
            <a href={`${storyPath}/chuong-${prev}`} rel="prev">
              Chương trước
            </a>
          )}{" "}
          {next && (
            <a href={`${storyPath}/chuong-${next}`} rel="next">
              Chương sau
            </a>
          )}
        </nav>
      )}
      <ReadBeacon chapterId={id} wordCount={wordCount} />
    </main>
  );
}
