import Link from "next/link";
import { Orbit } from "../components/demo/Orbit";
import { Rankings } from "../components/demo/Rankings";
import type { StoryView } from "../components/domain/CoverArt";
import { StoryCard } from "../components/domain/StoryCard";
import { getNewestStories } from "../lib/data/home";
import { getStoryNumbers } from "../lib/data/numbers";
import { relativeTime } from "../lib/format";

const CHIPS = ["Tất cả", "Tiên hiệp", "Ngôn tình", "Đô thị", "Huyền huyễn", "Kiếm hiệp", "Trọng sinh", "Hệ thống", "Mạt thế"];

/**
 * Home = prototype P "Vòng Vô Cực". Everything shown — title, author,
 * genre, rating, reads, cover — comes from the real API, the same fields
 * the story page and cards use. No API, no invented numbers: an empty
 * state instead of sample data.
 */
export default async function Home() {
  const [apiStories, numbers] = await Promise.all([
    getNewestStories().then((s) => s ?? []),
    getStoryNumbers(),
  ]);
  const listed = apiStories.map((s) => ({
    story: {
      slug: s.slug,
      title: s.title,
      author: s.author.penName,
      genre: s.genre,
      coverUrl: s.coverUrl,
      ratingAverage: numbers.get(s.slug)?.ratingAverage,
      reads: numbers.get(s.slug)?.reads ?? 0,
    } satisfies StoryView,
    chapters: s.publishedChapterCount,
    updated: relativeTime(s.lastChapterAt),
  }));
  const orbit = listed.slice(0, 8).map((x) => x.story);
  const trending = listed.slice(0, 8);

  return (
    <main>
      <div className="hero">
        <div className="wrap">
          <div className="meta-line">
            <span className="dot" />
            <span>BẢNG XẾP HẠNG · TUẦN NÀY</span>
            <span className="rule" />
          </div>
          <h1>
            Truyện hay<span className="it">tuần này.</span>
          </h1>
          {orbit.length > 0 ? (
            <Orbit stories={orbit} />
          ) : (
            <p role="status">Chưa tải được danh sách truyện. Thử lại sau ít phút.</p>
          )}
        </div>
      </div>
      <div className="wrap">
        <div className="chips" aria-label="Lọc theo thể loại">
          {CHIPS.map((g, i) => (
            <Link key={g} className={`chip${i === 0 ? " on" : ""}`} href={i === 0 ? "/" : `/the-loai?the-loai=${encodeURIComponent(g)}`}>
              {g}
            </Link>
          ))}
        </div>

        <section className="block reveal" aria-labelledby="trending">
          <div className="shead">
            <h2 id="trending">
              Đang <em>thịnh hành</em>
            </h2>
            <span className="sub">Được đọc nhiều nhất 24 giờ qua</span>
            <Link className="more" href="/the-loai">
              Xem tất cả
            </Link>
          </div>
          <div className="cols">
            <div className="grid">
              {trending.map(({ story, chapters }) => (
                <StoryCard key={story.slug} story={story} chapters={chapters} />
              ))}
              {trending.length === 0 && <p>Chưa có truyện nào.</p>}
            </div>
            <Rankings />
          </div>
        </section>

        <section className="block reveal" aria-labelledby="newest">
          <div className="shead">
            <h2 id="newest">
              Mới <em>cập nhật</em>
            </h2>
            <span className="sub">Chương mới nhất từ các tác giả</span>
            <Link className="more" href="/the-loai">
              Xem tất cả
            </Link>
          </div>
          <div className="upd">
            {listed.map(({ story, chapters, updated }) => (
              <Link key={story.slug} className="urow" href={`/truyen/${story.slug}/chuong-${chapters}`}>
                <b>{story.title}</b>
                <span>
                  <span className="ch">Chương {chapters}</span> · {updated}
                </span>
              </Link>
            ))}
          </div>
        </section>

        <div className="banner reveal">
          <h2>
            Câu chuyện của bạn xứng đáng <em>được đọc</em>
          </h2>
          <p>Đăng truyện miễn phí, tiếp cận hàng nghìn độc giả, thống kê theo thời gian thực.</p>
          <Link className="btn" href="/studio">
            Bắt đầu viết ngay
          </Link>
        </div>
      </div>
    </main>
  );
}
