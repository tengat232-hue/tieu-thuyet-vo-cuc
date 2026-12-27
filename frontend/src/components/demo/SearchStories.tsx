"use client";

import Image from "next/image";
import Link from "next/link";
import {
  useEffect,
  useMemo,
  useRef,
  useState,
  type FormEvent,
  type PointerEvent,
} from "react";
import {
  getCatalog,
  getGenres,
  searchStories,
  type CatalogStory,
  type Genre,
} from "../../lib/api/studio";
import { getStoryNumbers, type StoryNumber } from "../../lib/api/community";
import { formatRating, formatReads } from "../../lib/format";
import { Cover } from "../domain/CoverArt";

type Status = "all" | "ongoing" | "completed";
type Sort = "relevance" | "reads" | "rating" | "updated" | "chapters";
const RECENT_KEY = "vc-recent-searches";

/** Owner-approved search design: full-width vivid hero, real API results,
 * genre/status/rating filters and sorting on the returned page. */
export function SearchStories({ initial }: { initial: string }) {
  const [q, setQ] = useState(initial);
  const [sent, setSent] = useState(initial);
  const [page, setPage] = useState(1);
  const [stories, setStories] = useState<CatalogStory[]>([]);
  const [total, setTotal] = useState(0);
  const [error, setError] = useState<string | null>(null);
  const [loadedKey, setLoadedKey] = useState("");
  const [numbers, setNumbers] = useState<Map<string, StoryNumber>>(new Map());
  const [genres, setGenres] = useState<Genre[]>([]);
  const [floatingStories, setFloatingStories] = useState<CatalogStory[]>([]);
  const [genre, setGenre] = useState<string | null>(null);
  const [status, setStatus] = useState<Status>("all");
  const [rated, setRated] = useState(false);
  const [sort, setSort] = useState<Sort>("relevance");
  const [recent, setRecent] = useState<string[]>(() => {
    if (typeof window === "undefined") return [];
    try {
      const saved = JSON.parse(localStorage.getItem(RECENT_KEY) ?? "[]") as unknown;
      return Array.isArray(saved)
        ? saved.filter((x): x is string => typeof x === "string").slice(0, 6)
        : [];
    } catch { return []; }
  });
  const inputRef = useRef<HTMLInputElement>(null);
  const heroRef = useRef<HTMLElement>(null);

  useEffect(() => {
    void getStoryNumbers().then((r) => {
      if (r.ok) setNumbers(new Map(r.data.items.map((n) => [n.slug, n])));
    });
    void getGenres().then((r) => { if (r.ok) setGenres(r.data.items); });
    void getCatalog(null, 1).then((r) => {
      if (r.ok) setFloatingStories(r.data.items.slice(0, 4));
    });
    const onKey = (e: KeyboardEvent) => {
      const el = e.target as HTMLElement | null;
      if (e.key === "/" && el && !["INPUT", "TEXTAREA", "SELECT"].includes(el.tagName)) {
        e.preventDefault();
        inputRef.current?.focus();
      }
    };
    addEventListener("keydown", onKey);
    return () => removeEventListener("keydown", onKey);
  }, []);

  useEffect(() => {
    let alive = true;
    const key = `${sent}|${page}|${genre ?? ""}`;
    const request = genre && !sent ? getCatalog(genre, page) : searchStories(sent, page);
    void request.then((result) => {
      if (!alive) return;
      setLoadedKey(key);
      if (!result.ok) return setError(result.error.message);
      setError(null);
      setStories(result.data.items);
      setTotal(result.data.total);
    });
    return () => { alive = false; };
  }, [sent, page, genre]);

  const visible = useMemo(() => {
    const filtered = stories.filter((s) =>
      (!genre || s.genreSlug === genre) &&
      (status === "all" || s.progress === status) &&
      (!rated || (numbers.get(s.slug)?.ratingAverage ?? 0) >= 4.7));
    const by = {
      relevance: () => 0,
      reads: (a: CatalogStory, b: CatalogStory) =>
        (numbers.get(b.slug)?.reads ?? 0) - (numbers.get(a.slug)?.reads ?? 0),
      rating: (a: CatalogStory, b: CatalogStory) =>
        (numbers.get(b.slug)?.ratingAverage ?? 0) - (numbers.get(a.slug)?.ratingAverage ?? 0),
      updated: (a: CatalogStory, b: CatalogStory) =>
        (b.lastChapterAt ?? "").localeCompare(a.lastChapterAt ?? ""),
      chapters: (a: CatalogStory, b: CatalogStory) =>
        b.publishedChapterCount - a.publishedChapterCount,
    }[sort];
    return [...filtered].sort(by);
  }, [stories, genre, status, rated, sort, numbers]);

  function runSearch(value: string) {
    const term = value.trim();
    setQ(term);
    setPage(1);
    setSent(term);
    window.history.replaceState(null, "", term ? `/tim-kiem?q=${encodeURIComponent(term)}` : "/tim-kiem");
    if (term) {
      const next = [term, ...recent.filter((x) => x !== term)].slice(0, 6);
      setRecent(next);
      try { localStorage.setItem(RECENT_KEY, JSON.stringify(next)); } catch { /* ignore */ }
    }
  }
  function submit(event: FormEvent) { event.preventDefault(); runSearch(q); }
  function reset() {
    setGenre(null); setStatus("all"); setRated(false); setSort("relevance"); runSearch("");
  }
  function parallax(e: PointerEvent<HTMLElement>) {
    const el = heroRef.current;
    if (!el || matchMedia("(prefers-reduced-motion: reduce)").matches) return;
    const r = el.getBoundingClientRect();
    el.style.setProperty("--mx", String(((e.clientX - r.left) / r.width - 0.5) * 2));
    el.style.setProperty("--my", String(((e.clientY - r.top) / r.height - 0.5) * 2));
  }

  const loading = loadedKey !== `${sent}|${page}|${genre ?? ""}`;
  const pages = Math.max(1, Math.ceil(total / 12));
  const floating = floatingStories.length ? floatingStories : stories.slice(0, 4);
  return (
    <>
      <section className="sr-hero" ref={heroRef} onPointerMove={parallax}>
        <div className="sr-glow sr-g1" aria-hidden="true" />
        <div className="sr-glow sr-g2" aria-hidden="true" />
        <div className="sr-stars" aria-hidden="true" />
        <div className="sr-covers" aria-hidden="true">
          {floating.map((s, i) => (
            <div key={s.id} className={`sr-fcover sr-c${i + 1}`}>
              <Cover story={s} />
            </div>
          ))}
        </div>
        <div className="sr-shade" aria-hidden="true" />
        <svg className="sr-thread" viewBox="0 0 900 300" preserveAspectRatio="none" aria-hidden="true">
          <defs>
            <linearGradient id="srHeroGrad" x1="0" y1="0" x2="1" y2="0">
              <stop offset="0" stopColor="#D9B45C" /><stop offset=".5" stopColor="#7FD4DE" />
              <stop offset="1" stopColor="#D9B45C" />
            </linearGradient>
          </defs>
          <path className="solid" d="M450 150 C450 60 320 10 215 45 C95 85 95 215 215 255 C320 290 450 240 450 150 C450 60 580 10 685 45 C805 85 805 215 685 255 C580 290 450 240 450 150 Z" />
          <path d="M450 150 C450 60 320 10 215 45 C95 85 95 215 215 255 C320 290 450 240 450 150 C450 60 580 10 685 45 C805 85 805 215 685 255 C580 290 450 240 450 150 Z" />
        </svg>
        <div className="sr-hero-in">
          <Image className="sr-logo" src="/logo.png" alt="" width={74} height={74} priority />
          <h1>Tìm truyện theo <em>sợi chỉ</em> của riêng bạn</h1>
          <p>Gõ tên truyện hoặc tác giả. <b>Không dấu cũng tìm được</b> — sợi chỉ vô cực sẽ tự nối tới đúng cuốn sách.</p>
          <form className="sr-searchbar" onSubmit={submit} role="search">
            <span aria-hidden="true">⌕</span>
            <label className="ui-sr-only" htmlFor="sr-q">Tìm truyện hoặc tác giả</label>
            <input id="sr-q" ref={inputRef} type="search" value={q}
              onChange={(e) => setQ(e.target.value)}
              placeholder="Ví dụ: vong xoay, kim cham, thanh kiem go…" autoComplete="off" />
            {q && <button type="button" className="sr-clear" aria-label="Xóa từ khóa"
              onClick={() => runSearch("")}>✕</button>}
            <button type="submit" className="sr-search-btn">Tìm</button>
          </form>
          <p className="sr-noaccent">Thử gõ không dấu: <code>thanh kiem go</code> · nhấn <kbd>/</kbd> để nhảy vào ô tìm kiếm</p>
        </div>
      </section>

      <div className="wrap sr-body">
        {recent.length > 0 && (
          <section className="sr-panel" aria-label="Tìm gần đây">
            <h2><span className="sr-dot" />Tìm gần đây
              <button type="button" onClick={() => {
                setRecent([]);
                try { localStorage.removeItem(RECENT_KEY); } catch { /* ignore */ }
              }}>Xóa hết</button>
            </h2>
            <div className="sr-recent">
              {recent.map((term) => (
                <button key={term} type="button" onClick={() => runSearch(term)}>↺ {term}</button>
              ))}
            </div>
          </section>
        )}

        <section className="sr-filters" aria-label="Bộ lọc truyện">
          <h2>Khám phá theo thể loại</h2>
          <p>Chạm một thể loại để lọc, kết hợp thêm trạng thái và cách sắp xếp bên dưới.</p>
          <div className="sr-chips" role="group" aria-label="Lọc theo thể loại">
            <button type="button" className={!genre ? "sr-chip on" : "sr-chip"}
              aria-pressed={!genre} onClick={() => { setGenre(null); setPage(1); }}>Tất cả</button>
            {genres.map((g) => (
              <button key={g.slug} type="button"
                className={genre === g.slug ? "sr-chip on" : "sr-chip"}
                aria-pressed={genre === g.slug}
                onClick={() => { setGenre(genre === g.slug ? null : g.slug); setPage(1); }}>
                {g.name} <small>{g.storyCount}</small>
              </button>
            ))}
          </div>
          <div className="sr-filterbar">
            <div className="sr-seg" role="group" aria-label="Lọc theo trạng thái">
              {([["all", "Tất cả"], ["ongoing", "Đang ra"], ["completed", "Hoàn thành"]] as const).map(([v, label]) => (
                <button key={v} type="button" className={status === v ? "on" : undefined}
                  aria-pressed={status === v} onClick={() => setStatus(v)}>{label}</button>
              ))}
            </div>
            <button type="button" className={rated ? "sr-chip on" : "sr-chip"}
              aria-pressed={rated} onClick={() => setRated(!rated)}>★ Đánh giá từ 4,7</button>
            <label className="sr-sort">Sắp xếp
              <select value={sort} onChange={(e) => setSort(e.target.value as Sort)}>
                <option value="relevance">Liên quan nhất</option>
                <option value="reads">Đọc nhiều nhất</option>
                <option value="rating">Đánh giá cao nhất</option>
                <option value="updated">Mới cập nhật</option>
                <option value="chapters">Nhiều chương nhất</option>
              </select>
            </label>
          </div>
        </section>

        <div className="sr-meta" role="status">
          <b>{loading ? "Đang nối sợi chỉ…" : error ?? `${visible.length} kết quả`}</b>
          {sent && !error && <span>cho “{sent}”</span>}
          {(sent || genre || status !== "all" || rated) &&
            <button type="button" onClick={reset}>Đặt lại bộ lọc</button>}
        </div>

        {!loading && !error && visible.length === 0 ? (
          <section className="sr-empty">
            <svg viewBox="0 0 360 130" aria-hidden="true">
              <path d="M180 65 C180 25 130 8 92 24 C48 42 48 88 92 106 C130 122 180 105 180 65" fill="none" stroke="#0B5A68" strokeWidth="2.4" strokeDasharray="5 7" strokeLinecap="round" />
              <path d="M180 65 C180 25 230 8 268 24 C312 42 312 88 268 106 C230 122 180 105 180 65" fill="none" stroke="#D8CFB4" strokeWidth="2.4" strokeDasharray="2 9" strokeLinecap="round" />
              <circle cx="180" cy="65" r="5" fill="#B98A2E" />
            </svg>
            <h3>Sợi chỉ chưa nối tới cuốn nào</h3>
            <p>Không có truyện khớp với tìm kiếm này. Thử gõ ngắn hơn, bỏ dấu, hoặc chọn một thể loại khác.</p>
            <button type="button" className="btn-main" onClick={reset}>Xem tất cả truyện</button>
          </section>
        ) : (
          <div className="sr-grid">
            {visible.map((story, i) => {
              const n = numbers.get(story.slug);
              return (
                <Link key={story.id} className="sr-card" href={`/truyen/${story.slug}`}
                  style={{ animationDelay: `${i * 45}ms` }}>
                  <Cover story={story} />
                  <span className="sr-card-body">
                    <h3>{story.title}</h3>
                    <span className="sr-author">{story.author}</span>
                    <span className="sr-tags">
                      {story.genre && <i>{story.genre}</i>}
                      <i className={story.progress === "completed" ? "done" : "doing"}>
                        {story.progress === "completed" ? "Hoàn thành" : "Đang ra"}
                      </i>
                    </span>
                    <span className="sr-syn">{story.synopsis}</span>
                    <span className="sr-stats">
                      <b>★ {formatRating(n?.ratingAverage)}</b>
                      <span>{formatReads(n?.reads ?? 0)} lượt đọc</span>
                      <span>{story.publishedChapterCount} chương</span>
                      <span className="sr-read">Đọc ngay →</span>
                    </span>
                  </span>
                </Link>
              );
            })}
          </div>
        )}

        <div className="pager">
          <button type="button" className="btn-ghost" disabled={page <= 1}
            onClick={() => setPage(page - 1)}>← Trước</button>
          <span>Trang {page}/{pages}</span>
          <button type="button" className="btn-ghost" disabled={page >= pages}
            onClick={() => setPage(page + 1)}>Sau →</button>
        </div>
      </div>
    </>
  );
}
