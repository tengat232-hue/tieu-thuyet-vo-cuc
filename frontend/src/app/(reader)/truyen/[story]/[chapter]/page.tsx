import type { Metadata } from "next";
import { notFound } from "next/navigation";
import { ReadBeacon } from "../../../../../components/domain/ReadBeacon";
import { ReaderComments } from "../../../../../features/reader-comments/ReaderComments";
import { ReaderBars } from "../../../../../features/reader-nav/ReaderBars";
import { Presence } from "../../../../../features/reader-progress/Presence";
import { ReadingProgress } from "../../../../../features/reader-progress/ReadingProgress";
import { TrustedRead } from "../../../../../features/reader-progress/TrustedRead";
import { SettingsButton } from "../../../../../features/reader-settings/SettingsButton";
import { ChapterContent } from "../../../../../lib/blocks/render";
import { getChapter } from "../../../../../lib/data/chapter";
import { Ready } from "../../../Ready";

type Props = { params: Promise<{ story: string; chapter: string }> };

/** Nothing is built in advance; each page is stored on its first visit. Without this the route renders on every request. */
export function generateStaticParams() {
  return [];
}

async function load(params: Props["params"]) {
  const { story: slug, chapter: segment } = await params;
  const chapter = await getChapter(slug, segment);
  if (!chapter) notFound();
  return { slug, storyPath: `/truyen/${slug}`, chapter };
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
  const { slug, storyPath, chapter } = await load(params);
  const { id, number, storyId, title, storyTitle, wordCount, content, prev, next } = chapter;
  console.log(JSON.stringify({ msg: "render chapter", chapterId: id })); // IC-3 counts these lines
  return (
    <main className="reader">
      <ReaderBars
        storyPath={storyPath}
        storyTitle={storyTitle}
        number={number}
        prev={prev}
        next={next}
        settings={<SettingsButton />}
      />
      <article>
        <h1>{title}</h1>
        <ChapterContent doc={content} />
      </article>
      <nav aria-label="Cuối chương" className="reader-end">
        {prev && (
          <a href={`${storyPath}/chuong-${prev}`} rel="prev" className="ui-btn ui-btn-secondary">
            Chương trước
          </a>
        )}
        <a href={storyPath}>Mục lục</a>
        {next ? (
          <a href={`${storyPath}/chuong-${next}`} rel="next" className="ui-btn ui-btn-primary">
            Chương sau
          </a>
        ) : (
          <span>Hết chương mới nhất</span>
        )}
      </nav>
      <ReadBeacon chapterId={id} wordCount={wordCount} />
      <TrustedRead chapterId={id} wordCount={wordCount} />
      <Presence />
      <ReadingProgress storyId={storyId} slug={slug} title={storyTitle} chapterNumber={number} />
      <Ready />
      <ReaderComments storyId={storyId} slug={slug} chapterId={id} chapterNumber={number} />
    </main>
  );
}
