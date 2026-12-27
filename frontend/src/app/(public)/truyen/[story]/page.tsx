import type { Metadata } from "next";
import Link from "next/link";
import { notFound } from "next/navigation";
import { Comments, RatingPanel } from "../../../../components/demo/Community";
import { FollowButton } from "../../../../components/demo/FollowButton";
import { StoryThread } from "../../../../components/demo/StoryThread";
import { CoverArt } from "../../../../components/domain/CoverArt";
import { DemoMark, StoryCard } from "../../../../components/domain/StoryCard";
import { demoBySlug, demoChapters, demoStories } from "../../../../demo/data";
import { getStory } from "../../../../lib/data/story";

type Props = { params: Promise<{ story: string }> };

/** Nothing is built in advance; each page is stored on its first visit. */
export function generateStaticParams() {
  return [];
}

/**
 * Story page = prototype story-detail.html. Title/author/synopsis/chapters
 * come from the real API when it answers; rating/reads/followers are sample
 * data (marked). A demo slug still renders from sample data when the API is
 * not seeded yet, so the screen can be shown; unknown slugs 404.
 */
async function load(params: Props["params"]) {
  const { story: slug } = await params;
  const demo = demoBySlug.get(slug);
  let api = null;
  try {
    api = await getStory(slug);
  } catch (error) {
    if (!demo) throw error; // real failures still surface for non-demo stories
    api = null; // API down: sample data below for demo stories
  }
  if (!api && !demo) notFound();
  const chapters = api
    ? api.chapters.map((c) => ({ number: c.number, title: c.title }))
    : Array.from({ length: demo!.chapters }, (_, i) => ({
        number: i + 1,
        title: i === 0 ? "Khởi đầu" : `Vòng xoay thứ ${i + 1}`,
      }));
  return {
    slug,
    demo,
    title: api?.title ?? demo!.title,
    author: api?.author.penName ?? demo!.author,
    synopsis: (api?.synopsis ?? demo!.synopsis).replace(/^\[[^\]]+\]\s*/, ""),
    chapterCount: api?.publishedChapterCount ?? demo!.chapters,
    storyId: api?.id,
    chapters,
    fromApi: Boolean(api),
  };
}

export async function generateMetadata({ params }: Props): Promise<Metadata> {
  const { title } = await load(params);
  return {
    title: `${title} — Tiểu Thuyết Vô Cực`,
    robots: { index: process.env.VOCUC_PUBLIC_INDEXABLE === "true" },
  };
}

// No loading.tsx or <Suspense> above this: once streaming starts, a missing story answers 200.
export default async function StoryPage({ params }: Props) {
  const { slug, demo, title, author, synopsis, chapterCount, chapters, storyId } =
    await load(params);
  const coverStory = demo ?? demoStories[0];
  const related = demoStories.filter((s) => s.slug !== slug && s.genre === demo?.genre);
  const shownRelated = (related.length ? related : demoStories.filter((s) => s.slug !== slug)).slice(0, 4);
  const last = chapters[chapters.length - 1];

  return (
    <main>
      <div className="wrap">
        <div className="crumb">
          <Link href="/">Trang chủ</Link> /{" "}
          <Link href={`/the-loai?the-loai=${encodeURIComponent(demo?.genre ?? "")}`}>{demo?.genre ?? "Thể loại"}</Link>{" "}
          / <b>{title}</b>
        </div>
        <div className="dhero">
          <div className="dcover">
            <CoverArt story={coverStory} />
            <div className="ct">
              <small>{demo?.genre}</small>
              <h3>{title}</h3>
              <span>{author}</span>
            </div>
          </div>
          <div className="dinfo">
            <div className="genre">
              {demo?.genre} · Đang ra · {chapterCount} chương
            </div>
            <h1>{title}</h1>
            <div className="author">
              Tác giả <b>{author}</b> · Cập nhật {demo?.updated ?? "gần đây"} <DemoMark />
            </div>
            <div className="stats">
              <div>
                <b>{demo?.reads ?? "—"}</b>
                <span>LƯỢT ĐỌC</span>
              </div>
              <div>
                <b>★ {demo?.rating ?? "—"}</b>
                <span>ĐÁNH GIÁ</span>
              </div>
              <div>
                <b>{chapterCount}</b>
                <span>CHƯƠNG</span>
              </div>
            </div>
            <p className="synopsis">{synopsis}</p>
            {storyId && <RatingPanel slug={slug} />}
            <div className="tags">
              {(demo?.tags ?? []).map((t) => (
                <Link key={t} className="tag" href={`/the-loai?the-loai=${encodeURIComponent(demo?.genre ?? "")}`}>
                  {t}
                </Link>
              ))}
            </div>
            <div className="actions">
              <Link className="btn-main" href={`/truyen/${slug}/chuong-1`}>
                Đọc từ chương 1 ↗
              </Link>
              {last && last.number > 1 && (
                <Link className="btn-ghost" href={`/truyen/${slug}/chuong-${last.number}`}>
                  Đọc chương mới nhất ({last.number})
                </Link>
              )}
              <FollowButton storyId={storyId} slug={slug} />
            </div>
          </div>
        </div>

        <section className="thread-sec reveal" aria-labelledby="thread-h">
          <div className="shead">
            <h2 id="thread-h">
              Mạch <em>truyện</em>
            </h2>
            <span className="sub">{chapterCount} chương chảy trên một vòng vô cực — rê vào từng mốc</span>
          </div>
          <StoryThread chapters={chapterCount} slug={slug} />
        </section>

        <section className="block reveal" aria-labelledby="chapters-h">
          <div className="shead">
            <h2 id="chapters-h">
              Danh sách <em>chương</em>
            </h2>
            <span className="sub">Mới nhất trước</span>
          </div>
          <div className="chgrid">
            {[...chapters].reverse().map((c) => (
              <Link key={c.number} className="chrow" href={`/truyen/${slug}/chuong-${c.number}`}>
                <b>
                  Chương {c.number}: {c.title}
                </b>
                <span className={c.number === last?.number ? "new" : undefined}>
                  {c.number === last?.number ? "Mới" : ""}
                </span>
              </Link>
            ))}
          </div>
        </section>

        {storyId && <Comments slug={slug} />}

        <section className="block reveal" aria-labelledby="related-h">
          <div className="shead">
            <h2 id="related-h">
              Đọc tiếp <em>cùng thể loại</em>
            </h2>
            <Link className="more" href="/the-loai">
              Xem tất cả
            </Link>
          </div>
          <div className="grid">
            {shownRelated.map((s) => (
              <StoryCard key={s.slug} story={s} chapters={s.chapters} />
            ))}
          </div>
          <div style={{ height: 60 }} />
        </section>
      </div>
    </main>
  );
}
