"use client";

import Link from "next/link";
import { useMemo, useState } from "react";
import { demoBySlug, demoShelf } from "../../demo/data";
import { Cover } from "../domain/CoverArt";
import { StoryCard } from "../domain/StoryCard";

type Sort = "recent" | "progress" | "title";
const SORTS: { value: Sort; label: string }[] = [
  { value: "recent", label: "Đọc gần đây" },
  { value: "progress", label: "Sắp đọc xong" },
  { value: "title", label: "Tên A–Z" },
];

/** Bookshelf of prototypes/bookshelf.html, trimmed to the owner's rule:
 * only the 5 most recently read. Sample data until the account API lands. */
export function Bookshelf() {
  const [query, setQuery] = useState("");
  const [sort, setSort] = useState<Sort>("recent");

  const items = useMemo(() => {
    const all = demoShelf
      .map((s) => ({ ...s, story: demoBySlug.get(s.slug)! }))
      .filter((x) => x.story.title.toLowerCase().includes(query.trim().toLowerCase()));
    if (sort === "progress") return [...all].sort((a, b) => b.progress - a.progress);
    if (sort === "title") return [...all].sort((a, b) => a.story.title.localeCompare(b.story.title, "vi"));
    return all;
  }, [query, sort]);

  const first = items[0];

  return (
    <>
      <div className="shelf-tools">
        <input
          type="search"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          placeholder="Tìm trong 5 cuốn đọc gần đây…"
          aria-label="Tìm trong tủ sách"
        />
        {SORTS.map((s) => (
          <button
            key={s.value}
            type="button"
            className={sort === s.value ? "on" : undefined}
            aria-pressed={sort === s.value}
            onClick={() => setSort(s.value)}
          >
            {s.label}
          </button>
        ))}
      </div>

      <div className="shelf-zone">
        <div className="shelf">
          {items.map(({ story, currentChapter, progress }) => (
            <Link
              key={story.slug}
              className="slot"
              href={`/truyen/${story.slug}/chuong-${currentChapter}`}
              aria-label={`Đọc tiếp ${story.title}, chương ${currentChapter}, đã đọc ${progress}%`}
            >
              <span
                className="spine"
                style={{ background: `linear-gradient(180deg, ${story.c2}, ${story.c1})` }}
              >
                <span className="st">{story.title}</span>
                <span className="prog" style={{ height: `${progress}%` }} />
                <span className="pct">{progress}%</span>
              </span>
            </Link>
          ))}
          {items.length === 0 && <p>Không có cuốn nào khớp “{query}”.</p>}
        </div>
        <div className="shelf-board" aria-hidden="true" />
        <div className="shelf-hint">GÁY SÁCH VÀNG DẦN THEO TIẾN ĐỘ · RÊ CHUỘT ĐỂ RÚT MỘT CUỐN RA</div>
      </div>

      {first && (
        <div className="continue-card reveal">
          <Cover story={first.story} />
          <div>
            <div className="lab">ĐỌC TIẾP · {first.lastRead.toUpperCase()}</div>
            <h2>{first.story.title}</h2>
            <p>
              Bạn đang ở chương {first.currentChapter}/{first.story.chapters} — {first.story.synopsis}
            </p>
            <div className="bigbar" aria-hidden="true">
              <i style={{ width: `${first.progress}%` }} />
            </div>
          </div>
          <Link className="btn-main" href={`/truyen/${first.story.slug}/chuong-${first.currentChapter}`}>
            Đọc tiếp chương {first.currentChapter} ↗
          </Link>
        </div>
      )}

      <section className="block reveal" aria-labelledby="shelf-list">
        <div className="shead">
          <h2 id="shelf-list">
            5 cuốn <em>đọc gần đây</em>
          </h2>
          <span className="sub">Tìm kiếm và sắp xếp ở trên</span>
        </div>
        <div className="grid">
          {items.map(({ story }) => (
            <StoryCard key={story.slug} story={story} chapters={story.chapters} />
          ))}
        </div>
        <div style={{ height: 60 }} />
      </section>
    </>
  );
}
