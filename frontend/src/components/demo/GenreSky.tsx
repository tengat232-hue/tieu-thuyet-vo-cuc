"use client";

import { useEffect, useMemo, useState } from "react";
import { demoGenres, genreLinks } from "../../demo/data";
import { getCatalog, getGenres, type CatalogStory, type Genre } from "../../lib/api/studio";
import { getStoryNumbers, type StoryNumber } from "../../lib/api/community";
import { RealStoryCard } from "../domain/RealStoryCard";

/** Genre constellation with real genres/counts/lists from the API. */
export function GenreSky({ initial }: { initial?: string }) {
  const [genres, setGenres] = useState<Genre[]>([]);
  const [selected, setSelected] = useState<string | null>(null);
  const [stories, setStories] = useState<CatalogStory[]>([]);
  const [page, setPage] = useState(1);
  const [total, setTotal] = useState(0);
  const [error, setError] = useState<string | null>(null);
  const [numbers, setNumbers] = useState<Map<string, StoryNumber>>(new Map());

  useEffect(() => {
    void getStoryNumbers().then((r) => {
      if (r.ok) setNumbers(new Map(r.data.items.map((n) => [n.slug, n])));
    });
  }, []);

  useEffect(() => {
    void getGenres().then((result) => {
      if (!result.ok) return setError(result.error.message);
      setGenres(result.data.items);
      const found = result.data.items.find((g) => g.slug === initial || g.name === initial);
      if (found) setSelected(found.slug);
    });
  }, [initial]);

  useEffect(() => {
    void getCatalog(selected, page).then((result) => {
      if (!result.ok) return setError(result.error.message);
      setStories(result.data.items);
      setTotal(result.data.total);
    });
  }, [selected, page]);

  const stars = useMemo(
    () => genres.slice(0, demoGenres.length).map((genre, i) => ({ ...genre, ...demoGenres[i], name: genre.name })),
    [genres],
  );
  const twinkles = useMemo(
    () => Array.from({ length: 70 }, (_, i) => ({
      left: (i * 37.7) % 100, top: (i * 53.3) % 100, size: 2 + (i % 3), delay: (i % 10) * 0.3,
    })),
    [],
  );
  const selectedGenre = genres.find((g) => g.slug === selected);
  const pages = Math.max(1, Math.ceil(total / 12));

  return (
    <>
      <div className="sky">
        <svg className="lines" viewBox="0 0 1180 520" preserveAspectRatio="none" aria-hidden="true">
          {genreLinks.filter(([a, b]) => stars[a] && stars[b]).map(([a, b]) => (
            <line key={`${a}-${b}`} x1={stars[a].x * 11.8} y1={stars[a].y * 5.2} x2={stars[b].x * 11.8} y2={stars[b].y * 5.2} />
          ))}
        </svg>
        {twinkles.map((t, i) => (
          <span key={i} className="twinkle" aria-hidden="true"
            style={{ left: `${t.left}%`, top: `${t.top}%`, width: t.size, height: t.size, animationDelay: `${t.delay}s` }} />
        ))}
        {stars.map((g, i) => (
          <button key={g.slug} type="button" className={`star${selected === g.slug ? " on" : ""}`}
            style={{ left: `${g.x}%`, top: `${g.y}%` }} aria-pressed={selected === g.slug}
            onClick={() => { setSelected(selected === g.slug ? null : g.slug); setPage(1); }}>
            <span className="sorb" style={{
              width: g.size, height: g.size,
              background: `radial-gradient(circle at 32% 28%, ${g.color}CC, ${g.color})`,
              animationDelay: `${i * 0.7}s`, fontSize: g.size / 3.4,
            }}>{g.name[0]}</span>
            <span className="nm">{g.name}</span>
            <span className="ct">{g.storyCount.toLocaleString("vi-VN")} TRUYỆN</span>
          </button>
        ))}
      </div>
      <p className="g-note" role="status">
        {error ?? (selectedGenre
          ? `${selectedGenre.storyCount.toLocaleString("vi-VN")} truyện ${selectedGenre.name.toLowerCase()} đang chờ bạn`
          : "Đang hiện tất cả thể loại")}
      </p>
      <div className="wrap">
        <section className="block" aria-labelledby="genre-list">
          <div className="shead">
            <h2 id="genre-list">{selectedGenre ? <>{selectedGenre.name} <em>hay nhất</em></> : <>Tất cả <em>truyện</em></>}</h2>
            <span className="sub">{total} truyện</span>
            {selected && (
              <button type="button" className="chip" onClick={() => { setSelected(null); setPage(1); }}>Bỏ lọc ✕</button>
            )}
          </div>
          <div className="grid">
            {stories.map((story) => <RealStoryCard key={story.id} story={story} numbers={numbers.get(story.slug)} />)}
          </div>
          {stories.length === 0 && !error && <p>Chưa có truyện nào ở thể loại này.</p>}
          <div className="pager">
            <button type="button" className="btn-ghost" disabled={page <= 1} onClick={() => setPage(page - 1)}>← Trước</button>
            <span>Trang {page}/{pages}</span>
            <button type="button" className="btn-ghost" disabled={page >= pages} onClick={() => setPage(page + 1)}>Sau →</button>
          </div>
        </section>
      </div>
    </>
  );
}
