import Link from "next/link";
import { Orbit } from "../components/demo/Orbit";
import { DemoMark, StoryCard } from "../components/domain/StoryCard";
import { demoBySlug, demoStories, type DemoStory } from "../demo/data";
import { getNewestStories } from "../lib/data/home";

const CHIPS = ["Tất cả", "Tiên hiệp", "Ngôn tình", "Đô thị", "Huyền huyễn", "Kiếm hiệp", "Trọng sinh", "Hệ thống", "Mạt thế"];

/**
 * Home = prototype P "Vòng Vô Cực". Story list comes from the real API
 * (seeded by step 1); cover art/rating/reads are sample data until the API
 * carries them, so the page is marked "Dữ liệu mẫu". Without an API the
 * sample list stands in so the screen can still be shown.
 */
export default async function Home() {
  const apiStories = await getNewestStories();
  const fromApi = (apiStories ?? [])
    .map((s) => {
      const demo = demoBySlug.get(s.slug);
      return demo
        ? { story: { ...demo, title: s.title, author: s.author.penName }, chapters: s.publishedChapterCount }
        : null;
    })
    .filter((x): x is { story: DemoStory; chapters: number } => x !== null);
  const listed = fromApi.length
    ? fromApi
    : demoStories.map((story) => ({ story, chapters: story.chapters }));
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
            <DemoMark />
          </div>
          <h1>
            Truyện hay<span className="it">tuần này.</span>
          </h1>
          <Orbit stories={orbit} />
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
            </div>
            <aside className="rank" aria-label="Bảng xếp hạng tuần">
              <h3>Bảng xếp hạng tuần</h3>
              {listed.slice(0, 5).map(({ story }, i) => (
                <Link key={story.slug} className="rrow" href={`/truyen/${story.slug}`}>
                  <span className="rnum">0{i + 1}</span>
                  <span>
                    <b>{story.title}</b>
                    <span>
                      {story.author} · {story.reads} lượt đọc
                    </span>
                  </span>
                </Link>
              ))}
            </aside>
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
            {listed.map(({ story, chapters }) => (
              <Link key={story.slug} className="urow" href={`/truyen/${story.slug}/chuong-${chapters}`}>
                <b>{story.title}</b>
                <span>
                  <span className="ch">Chương {chapters}</span> · {story.updated}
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
