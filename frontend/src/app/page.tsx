import { getNewestStories } from "../lib/data/home";

/** Until UI-01 (Release 1) brings the real home page: the brand and the newest stories. */
export default async function Home() {
  const stories = await getNewestStories();
  return (
    <main className="mx-auto max-w-3xl px-6 pt-16 pb-24 sm:pt-24">
      <header className="flex flex-col items-center text-center">
        <p className="font-mono text-xs tracking-[0.35em] text-sea uppercase">
          Thư viện truyện Việt
        </p>
        <h1 className="font-display mt-6 text-6xl leading-none text-navy sm:text-7xl">
          Tiểu Thuyết <em className="text-gold-deep italic">Vô Cực</em>
        </h1>
        <div className="mt-8 flex items-center gap-3" aria-hidden>
          <span className="h-px w-16 bg-gold" />
          <span className="text-gold">∞</span>
          <span className="h-px w-16 bg-gold" />
        </div>
        <p className="mt-8 max-w-md text-base leading-relaxed text-ink/70">
          Đọc và đăng truyện tiếng Việt, miễn phí.
        </p>
      </header>

      <section className="mt-16 sm:mt-20" aria-labelledby="newest">
        <h2 id="newest" className="font-display text-3xl text-navy">
          Truyện mới cập nhật
        </h2>
        {stories?.length ? (
          <ul className="mt-5 divide-y divide-navy/15 border-y border-navy/15">
            {stories.map(({ id, slug, title, author, publishedChapterCount }) => (
              // The link covers its whole row, but its name is only the title.
              <li
                key={id}
                className="group relative flex flex-col gap-1 py-4 hover:bg-navy/5 sm:flex-row sm:items-baseline sm:justify-between sm:gap-8 sm:px-3"
              >
                <div className="min-w-0">
                  <a
                    href={`/truyen/${slug}`}
                    className="font-display text-2xl leading-snug wrap-anywhere text-navy decoration-gold decoration-1 underline-offset-4 outline-none group-hover:text-sea group-hover:underline after:absolute after:inset-0 focus-visible:after:outline-2 focus-visible:after:outline-sea"
                  >
                    {title}
                  </a>
                  <p className="mt-1 text-sm wrap-anywhere text-ink/70">{author.penName}</p>
                </div>
                <p className="shrink-0 text-sm text-sea tabular-nums">{`${publishedChapterCount} chương`}</p>
              </li>
            ))}
          </ul>
        ) : (
          <p className="mt-5 border-y border-navy/15 py-10 text-center leading-relaxed text-ink/70">
            {stories
              ? "Chưa có truyện nào."
              : "Danh sách truyện tạm thời chưa tải được. Vui lòng thử lại sau ít phút."}
          </p>
        )}
      </section>
    </main>
  );
}
