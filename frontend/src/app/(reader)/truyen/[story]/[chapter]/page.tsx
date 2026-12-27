import type { Metadata } from "next";
import Image from "next/image";
import Link from "next/link";
import { notFound } from "next/navigation";
import { Comments } from "../../../../../components/demo/Community";
import { ReaderTools } from "../../../../../components/demo/ReaderTools";
import { ReadBeacon } from "../../../../../components/domain/ReadBeacon";
import { DemoMark } from "../../../../../components/domain/StoryCard";
import { demoBySlug, demoChapterText, demoChapters } from "../../../../../demo/data";
import { ChapterContent } from "../../../../../lib/blocks/render";
import { getChapter } from "../../../../../lib/data/chapter";

type Props = { params: Promise<{ story: string; chapter: string }> };

/** Nothing is built in advance; each page is stored on its first visit. */
export function generateStaticParams() {
  return [];
}

/**
 * Reader = prototype reader.html. Chapter text from the real API when it
 * answers (escaped block rendering, never raw HTML); demo stories fall back
 * to the written-out sample chapters, marked "Dữ liệu mẫu".
 */
async function load(params: Props["params"]) {
  const { story: slug, chapter: segment } = await params;
  const number = Number(/^chuong-(\d+)$/.exec(segment)?.[1]);
  const demo = demoBySlug.get(slug);
  let api = null;
  try {
    api = await getChapter(slug, segment);
  } catch (error) {
    if (!demo) throw error;
    api = null;
  }
  if (!api && (!demo || !number || number > demo.chapters)) notFound();
  const written = demo ? demoChapters[slug]?.[number - 1] : undefined;
  return {
    slug,
    number: api?.number ?? number,
    storyTitle: api?.storyTitle ?? demo!.title,
    author: demo?.author,
    title: api?.title ?? written?.title ?? `Chương ${number}: Khởi đầu mới`,
    paragraphs: written?.paragraphs ?? demoChapterText,
    api,
    fromApi: Boolean(api),
    prev: api ? api.prev : number > 1 ? number - 1 : null,
    next: api ? api.next : demo && number < demo.chapters ? number + 1 : null,
  };
}

export async function generateMetadata({ params }: Props): Promise<Metadata> {
  const { title, storyTitle } = await load(params);
  return {
    title: `${title} — ${storyTitle}`,
    robots: { index: process.env.VOCUC_PUBLIC_INDEXABLE === "true" },
  };
}

// No loading.tsx or <Suspense> above this: once streaming starts, a missing chapter answers 200.
export default async function ChapterPage({ params }: Props) {
  const { slug, number, storyTitle, author, title, paragraphs, api, fromApi, prev, next } =
    await load(params);
  if (api) console.log(JSON.stringify({ msg: "render chapter", chapterId: api.id })); // IC-3 counts these lines
  const cleanTitle = title.replace(/^Chương \d+:\s*/, "");

  return (
    <main>
      <div className="reader-wrap">
        <div className="r-crumb">
          <Link href={`/truyen/${slug}`}>{storyTitle}</Link> / <b>Chương {number}</b>
        </div>
        <h1 className="r-title">{cleanTitle}</h1>
        <div className="r-sub">
          {author ? `${author} · ` : ""}
          {api ? `${api.wordCount.toLocaleString("vi-VN")} chữ` : "Truyện mẫu"}{" "}
          {!fromApi && <DemoMark />}
        </div>
        <ReaderTools storyId={api?.storyId} chapterId={api?.id} chapterNumber={number} slug={slug}>
          {api ? (
            <ChapterContent doc={api.content} />
          ) : (
            paragraphs.map((p, i) => <p key={i}>{p}</p>)
          )}
        </ReaderTools>
        <div className="endmark">
          <Image src="/logo.png" alt="" width={64} height={64} />
          <div>
            Hết chương {number} · {storyTitle}
          </div>
        </div>
        <nav className="ch-nav" aria-label="Chuyển chương">
          {prev ? (
            <Link className="btn-ghost" href={`/truyen/${slug}/chuong-${prev}`} rel="prev">
              ← Chương {prev}
            </Link>
          ) : (
            <button type="button" className="btn-ghost" disabled>
              ← Chương trước
            </button>
          )}
          <Link className="btn-ghost" href={`/truyen/${slug}`}>
            Mục lục
          </Link>
          {next ? (
            <Link className="btn-main" href={`/truyen/${slug}/chuong-${next}`} rel="next">
              Chương {next} ↗
            </Link>
          ) : (
            <button type="button" className="btn-main" disabled>
              Hết truyện mẫu
            </button>
          )}
        </nav>
        {api && <Comments slug={slug} chapter={number} />}
        {api && <ReadBeacon chapterId={api.id} wordCount={api.wordCount} />}
      </div>
    </main>
  );
}
