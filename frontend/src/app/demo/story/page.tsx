const chapters = Array.from({ length: 842 }, (_, i) => ({
  n: i + 1,
  title: [
    "Vòng Vô Cực",
    "Phế nhân trở lại",
    "Chín tiếng chuông",
    "Kinh mạch nối lại",
    "Thanh Vân đại hội",
    "Kiếm gãy lên tiếng",
    "Biển mây dưới chân",
    "Ba năm nợ",
  ][i % 8],
  ago: i > 830 ? `${842 - i} giờ trước` : `${Math.ceil((842 - i) / 7)} tuần trước`,
}));

export default function DemoStoryPage() {
  const latest = [...chapters].slice(-5).reverse();
  const firstPage = chapters.slice(0, 50);
  return (
    <main className="story">
      <header className="story-head">
        <div className="cover" aria-hidden="true">
          <svg className="cover-art" viewBox="0 0 100 60" aria-hidden="true"><path d="M50 30 C35 8 8 8 8 30 C8 52 35 52 50 30 C65 8 92 8 92 30 C92 52 65 52 50 30 Z" fill="none" stroke="#d9b45c" strokeWidth="2.5"/><circle cx="50" cy="30" r="4" fill="#d9b45c"/></svg>
          <span className="cover-title">Vô Cực Kiếm Tôn</span>
          <span className="cover-author">Lâm Phong</span>
        </div>
        <div className="story-meta">
          <p className="kicker">Tiên hiệp · Đang ra</p>
          <h1>Vô Cực Kiếm Tôn</h1>
          <ul className="tags"><li>Tiên hiệp</li><li>Trọng sinh</li><li>Đấu trí</li><li>HE</li></ul>
          <p className="byline">
            Tác giả <strong>Lâm Phong</strong>
          </p>
          <ul className="stats">
            <li>
              <strong>842</strong> chương
            </li>
            <li>
              <strong>12,4 tr</strong> lượt đọc
            </li>
            <li>
              <strong>4,8</strong> ★ đánh giá
            </li>
          </ul>
          <div className="actions">
            <a className="btn-primary" href="/demo/chapter">
              Đọc tiếp chương 128
            </a>
            <a className="btn-ghost" href="/demo/chapter">
              Đọc từ đầu
            </a>
            <button className="btn-ghost" type="button">
              + Kệ sách
            </button>
          </div>
          <div className="progress" aria-label="Đã đọc 15%">
            <span style={{ width: "15%" }} />
          </div>
          <p className="progress-label">Bạn đã đọc đến chương 128 / 842</p>
        </div>
      </header>

      <section className="synopsis">
        <h2>Giới thiệu</h2>
        <p>
          Ba năm trước, Lâm Vô Cực là thiên tài của Thanh Vân Tông. Một đêm kinh mạch đứt đoạn, tu
          vi tan biến, hắn bị trục xuất khỏi tông môn. Nhưng chính trong đêm tối nhất, vòng vô cực
          đã thức tỉnh trong huyết mạch — không đầu, không cuối, nuốt trọn cả bầu trời sao. Ba năm
          nợ, hôm nay bắt đầu tính.
        </p>
      </section>

      <section className="toc">
        <h2>Chương mới nhất</h2>
        <ol className="chapter-list">
          {latest.map((c) => (
            <li key={c.n}>
              <a href="/demo/chapter">
                <span className="ch-n">Chương {c.n}</span>
                <span className="ch-title">{c.title}</span>
                <span className="ch-ago">{c.ago}</span>
              </a>
            </li>
          ))}
        </ol>

        <div className="toc-head">
          <h2>Mục lục</h2>
          <span className="toc-count">842 chương · trang 1/17</span>
        </div>
        <ol className="chapter-list">
          {firstPage.map((c) => (
            <li key={c.n} className={c.n <= 128 ? "read" : undefined}>
              <a href="/demo/chapter">
                <span className="ch-n">Chương {c.n}</span>
                <span className="ch-title">{c.title}</span>
                <span className="ch-ago">{c.ago}</span>
              </a>
            </li>
          ))}
        </ol>
        <nav className="pager" aria-label="Trang mục lục">
          <span className="pager-current">1</span>
          <a href="#">2</a>
          <a href="#">3</a>
          <span>…</span>
          <a href="#">17</a>
          <a href="#">Trang sau →</a>
        </nav>
      </section>

      <section className="related">
        <h2>Cùng tác giả Lâm Phong</h2>
        <div className="related-row">
          {["Đế Vương Hồi Sinh", "Kiếm Lai Cửu Thiên", "Chiến Thần Vô Song"].map((t) => (
            <a key={t} className="related-card" href="/demo/story">
              <span className="related-cover">∞</span>
              <span>{t}</span>
              <small>Đang ra · 320 chương</small>
            </a>
          ))}
        </div>
      </section>

      <style>{`
        .story { max-width: 64rem; margin: 0 auto; padding: 2.5rem 1.25rem 5rem; color: #14181b; font-family: "Be Vietnam Pro", system-ui, sans-serif; }
        .story-head { display: flex; gap: 2rem; flex-wrap: wrap; }
        .cover { width: 11rem; aspect-ratio: 2/3; border-radius: .5rem; background: linear-gradient(160deg, #0b2230, #0b5a68 70%, #b98a2e 160%); color: #f3efe6; display: flex; flex-direction: column; align-items: center; justify-content: center; gap: .6rem; padding: 1rem; text-align: center; box-shadow: 0 18px 40px rgba(11,34,48,.35); }
        .cover-art { width: 5.5rem; } .tags { display: flex; gap: .5rem; list-style: none; padding: 0; margin: 0 0 1rem; flex-wrap: wrap; } .tags li { border: 1px solid #c9bfa5; border-radius: 999px; padding: .25rem .8rem; font-size: .82rem; color: #0b5a68; background: #efe8d5; } .related { margin-top: 3rem; } .related h2 { font-family: "Instrument Serif", Georgia, serif; font-weight: 400; font-size: 1.7rem; color: #0b2230; } .related-row { display: flex; gap: 1.2rem; flex-wrap: wrap; } .related-card { display: flex; flex-direction: column; gap: .3rem; color: inherit; text-decoration: none; width: 9rem; } .related-cover { aspect-ratio: 2/3; border-radius: .5rem; background: linear-gradient(160deg,#0b5a68,#0b2230); color: #d9b45c; display: grid; place-items: center; font-size: 2.4rem; } .related-card small { color: #888; }
        .cover-title { font-family: "Instrument Serif", Georgia, serif; font-size: 1.45rem; line-height: 1.25; }
        .cover-author { font-size: .8rem; letter-spacing: .14em; text-transform: uppercase; opacity: .85; }
        .story-meta { flex: 1 1 20rem; }
        .kicker { font-family: ui-monospace, monospace; font-size: .75rem; letter-spacing: .18em; text-transform: uppercase; color: #8a6d1f; margin: 0 0 .5rem; }
        .story-meta h1 { font-family: "Instrument Serif", Georgia, serif; font-weight: 400; font-size: 2.8rem; line-height: 1.1; margin: 0 0 .4rem; color: #0b2230; }
        .byline { margin: 0 0 1rem; color: #444; }
        .stats { display: flex; gap: 1.5rem; list-style: none; padding: 0; margin: 0 0 1.4rem; color: #555; }
        .stats strong { color: #0b5a68; font-size: 1.1rem; }
        .actions { display: flex; gap: .7rem; flex-wrap: wrap; margin-bottom: 1.2rem; }
        .btn-primary { background: #0b5a68; color: #fff; padding: .8rem 1.5rem; border-radius: 999px; text-decoration: none; font-weight: 600; }
        .btn-ghost { background: transparent; color: #0b2230; border: 1px solid #c9bfa5; padding: .8rem 1.3rem; border-radius: 999px; text-decoration: none; font: inherit; cursor: pointer; }
        .progress { height: 6px; background: #e3dcc8; border-radius: 999px; overflow: hidden; max-width: 26rem; }
        .progress span { display: block; height: 100%; background: linear-gradient(90deg, #b98a2e, #d9b45c); border-radius: 999px; }
        .progress-label { font-size: .85rem; color: #666; margin: .45rem 0 0; }
        .synopsis, .toc { margin-top: 3rem; }
        .synopsis h2, .toc h2 { font-family: "Instrument Serif", Georgia, serif; font-weight: 400; font-size: 1.7rem; color: #0b2230; margin: 0 0 .8rem; }
        .synopsis p { line-height: 1.85; max-width: 46rem; }
        .toc-head { display: flex; align-items: baseline; justify-content: space-between; margin-top: 2.4rem; }
        .toc-count { color: #777; font-size: .9rem; }
        .chapter-list { list-style: none; padding: 0; margin: 0; columns: 2; column-gap: 3rem; } .chapter-list li { break-inside: avoid; } @media (max-width: 720px) { .chapter-list { columns: 1; } }
        .chapter-list a { display: flex; gap: .8rem; align-items: baseline; padding: .55rem .4rem; border-bottom: 1px solid #e7e0cb; color: inherit; text-decoration: none; }
        .chapter-list a:hover { background: #efe8d5; }
        .ch-n { font-family: ui-monospace, monospace; font-size: .82rem; color: #8a6d1f; white-space: nowrap; }
        .ch-title { flex: 1; }
        .ch-ago { font-size: .8rem; color: #888; white-space: nowrap; }
        .chapter-list .read a { color: #999; }
        .pager { display: flex; gap: .9rem; align-items: center; margin-top: 1.6rem; }
        .pager a { color: #0b5a68; text-decoration: none; }
        .pager-current { background: #0b5a68; color: #fff; border-radius: 999px; padding: .2rem .7rem; }
        @media (max-width: 640px) { .story-head { flex-direction: column; align-items: center; text-align: center; } .stats, .actions { justify-content: center; } .progress { margin: 0 auto; } }
      `}</style>
    </main>
  );
}
