"use client";

import { useMemo, useState } from "react";
import { demoGenres, demoStories, genreLinks } from "../../demo/data";
import { StoryCard } from "../domain/StoryCard";

/** Genre constellation of prototypes/genre.html: tap a star to filter. */
export function GenreSky({ initial }: { initial?: string }) {
  const [selected, setSelected] = useState<string | null>(
    demoGenres.some((g) => g.name === initial) ? (initial ?? null) : null,
  );
  const twinkles = useMemo(
    () =>
      Array.from({ length: 70 }, (_, i) => ({
        left: (i * 37.7) % 100,
        top: (i * 53.3) % 100,
        size: 2 + (i % 3),
        delay: (i % 10) * 0.3,
      })),
    [],
  );
  const filtered = selected ? demoStories.filter((s) => s.genre === selected) : demoStories;
  const shown = filtered.length ? filtered : demoStories;
  const genre = demoGenres.find((g) => g.name === selected);

  return (
    <>
      <div className="sky">
        <svg className="lines" viewBox="0 0 1180 520" preserveAspectRatio="none" aria-hidden="true">
          {genreLinks.map(([a, b]) => (
            <line
              key={`${a}-${b}`}
              x1={demoGenres[a].x * 11.8}
              y1={demoGenres[a].y * 5.2}
              x2={demoGenres[b].x * 11.8}
              y2={demoGenres[b].y * 5.2}
            />
          ))}
        </svg>
        {twinkles.map((t, i) => (
          <span
            key={i}
            className="twinkle"
            aria-hidden="true"
            style={{ left: `${t.left}%`, top: `${t.top}%`, width: t.size, height: t.size, animationDelay: `${t.delay}s` }}
          />
        ))}
        {demoGenres.map((g, i) => (
          <button
            key={g.name}
            type="button"
            className={`star${selected === g.name ? " on" : ""}`}
            style={{ left: `${g.x}%`, top: `${g.y}%` }}
            aria-pressed={selected === g.name}
            onClick={() => setSelected(selected === g.name ? null : g.name)}
          >
            <span
              className="sorb"
              style={{
                width: g.size,
                height: g.size,
                background: `radial-gradient(circle at 32% 28%, ${g.color}CC, ${g.color})`,
                animationDelay: `${i * 0.7}s`,
                fontSize: g.size / 3.4,
              }}
            >
              {g.name[0]}
            </span>
            <span className="nm">{g.name}</span>
            <span className="ct">{g.count.toLocaleString("vi-VN")} TRUYỆN</span>
          </button>
        ))}
      </div>
      <p className="g-note" role="status">
        {genre
          ? `${genre.count.toLocaleString("vi-VN")} truyện ${genre.name.toLowerCase()} đang chờ bạn`
          : "Đang hiện tất cả thể loại"}
      </p>
      <div className="wrap">
        <section className="block" aria-labelledby="genre-list">
          <div className="shead">
            <h2 id="genre-list">
              {selected ? (
                <>
                  {selected} <em>hay nhất</em>
                </>
              ) : (
                <>
                  Tất cả <em>truyện</em>
                </>
              )}
            </h2>
            <span className="sub">{shown.length} truyện mẫu đang hiện</span>
            {selected && (
              <button type="button" className="chip" onClick={() => setSelected(null)}>
                Bỏ lọc ✕
              </button>
            )}
          </div>
          <div className="grid">
            {shown.map((s) => (
              <StoryCard key={s.slug} story={s} chapters={s.chapters} />
            ))}
          </div>
          <div style={{ height: 80 }} />
        </section>
      </div>
    </>
  );
}
