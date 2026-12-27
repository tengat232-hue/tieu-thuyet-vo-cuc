import type { Metadata } from "next";
import Link from "next/link";
import { notFound } from "next/navigation";
import { Comments, RatingPanel } from "../../../../components/demo/Community";
import { FollowButton } from "../../../../components/demo/FollowButton";
import { StoryThread } from "../../../../components/demo/StoryThread";
import { CoverArt, type StoryView } from "../../../../components/domain/CoverArt";
import { StoryCard } from "../../../../components/domain/StoryCard";
import { getNewestStories } from "../../../../lib/data/home";
import { getStoryNumbers } from "../../../../lib/data/numbers";
import { getStory } from "../../../../lib/data/story";
import { formatRating, formatReads, relativeTime } from "../../../../lib/format";

type Props = { params: Promise<{ story: string }> };

/** Nothing is built in advance; each page is stored on its first visit. */
export function generateStaticParams() {
  return [];
}

/**
 * Story page = prototype story-detail.html. Everything — genre, rating,
 * reads, cover, chapters — comes from the real API, the same fields Home
 * and the cards show; unknown slugs 404. Related stories are the API list
 * filtered to this story's own genre, hidden when there are none.
 */
async function load(params: Props["params"]) {
  const { story: slug } = await params;
  const [api, numbers] = await Promise.all([getStory(slug), getStoryNumbers()]);
  if (!api) notFound();
  const related: { story: StoryView; chapters: number }[] = api.genreSlug
    ? ((await getNewestStories()) ?? [])
        .filter((s) => s.slug !== slug && s.genreSlug === api.genreSlug)
        .slice(0, 4)
        .map((s) => ({
          story: {
            slug: s.slug,
            title: s.title,
            author: s.author.penName,
            genre: s.genre,
            coverUrl: s.coverUrl,
            ratingAverage: numbers.get(s.slug)?.ratingAverage,
            reads: numbers.get(s.slug)?.reads ?? 0,
          },
          chapters: s.publishedChapterCount,
        }))
    : [];
  return {
    slug,
    title: api.title,
    author: api.author.penName,
    synopsis: api.synopsis.replace(/^\[[^\]]+\]\s*/, ""),
    chapterCount: api.publishedChapterCount,
    storyId: api.id,
    chapters: api.chapters.map((c) => ({ number: c.number, title: c.title })),
    genre: api.genre,
    genreSlug: api.genreSlug,
    coverUrl: api.coverUrl,
    reads: numbers.get(slug)?.reads ?? 0,
    ratingAverage: numbers.get(slug)?.ratingAverage ?? null,
    updated: relativeTime(api.lastChapterAt),
    related,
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
  const {
    slug, title, author, synopsis, chapterCount, chapters, storyId,
    genre, genreSlug, coverUrl, reads, ratingAverage, updated, related,
  } = await load(params);
  const last = chapters[chapters.length - 1];
  const first = chapters[0];

  return (
    <main>
      <div className="wrap">
        <div className="crumb">
          <Link href="/">Trang chủ</Link> /{" "}
          {genre && genreSlug ? (
            <Link href={`/the-loai?the-loai=${encodeURIComponent(genreSlug)}`}>{genre}</Link>
          ) : (
            "Thể loại"
          )}{" "}
          / <b>{title}</b>
        </div>
        <div className="dhero">
          <div className="dcover">
            {coverUrl ? (
              // eslint-disable-next-line @next/next/no-img-element
              <img className="cover-img dcover-img" src={coverUrl} alt={`Bìa ${title}`} />
            ) : (
              <>
                <CoverArt story={{ slug }} />
                <div className="ct">
                  <small>{genre ?? "Truyện"}</small>
                  <h3>{title}</h3>
                  <span>{author}</span>
                </div>
              </>
            )}
          </div>
          <div className="dinfo">
            <div className="genre">
              {[genre, "Đang ra", `${chapterCount} chương`].filter(Boolean).join(" · ")}
            </div>
            <h1>{title}</h1>
            <div className="author">
              Tác giả <b>{author}</b> · Cập nhật {updated}
            </div>
            <div className="stats">
              <div>
                <b>{formatReads(reads)}</b>
                <span>LƯỢT ĐỌC</span>
              </div>
              <div>
                <b>
                  <span className="stat-star" aria-hidden="true">★</span>
                  {formatRating(ratingAverage)}
                </b>
                <span>ĐÁNH GIÁ</span>
              </div>
              <div>
                <b>{chapterCount}</b>
                <span>CHƯƠNG</span>
              </div>
            </div>
            <p className="synopsis">{synopsis}</p>
            {storyId && <RatingPanel slug={slug} />}
            {genre && genreSlug && (
              <div className="tags">
                <Link className="tag" href={`/the-loai?the-loai=${encodeURIComponent(genreSlug)}`}>
                  {genre}
                </Link>
              </div>
            )}
            <div className="actions">
              {first && (
                <Link className="btn-main" href={`/truyen/${slug}/chuong-${first.number}`}>
                  Đọc từ chương {first.number} ↗
                </Link>
              )}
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
          <StoryThread chapters={chapters} slug={slug} />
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

        {related.length > 0 && (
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
              {related.map(({ story, chapters: count }) => (
                <StoryCard key={story.slug} story={story} chapters={count} />
              ))}
            </div>
            <div style={{ height: 60 }} />
          </section>
        )}
      </div>
    </main>
  );
}
