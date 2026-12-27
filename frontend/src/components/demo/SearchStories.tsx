"use client";

import { useEffect, useState, type FormEvent } from "react";
import { searchStories, type CatalogStory } from "../../lib/api/studio";
import { getStoryNumbers, type StoryNumber } from "../../lib/api/community";
import { RealStoryCard } from "../domain/RealStoryCard";

/** Search by title/author; accents optional (backend normalises). */
export function SearchStories({ initial }: { initial: string }) {
  const [q, setQ] = useState(initial);
  const [sent, setSent] = useState(initial);
  const [page, setPage] = useState(1);
  const [stories, setStories] = useState<CatalogStory[]>([]);
  const [total, setTotal] = useState(0);
  const [error, setError] = useState<string | null>(null);
  const [numbers, setNumbers] = useState<Map<string, StoryNumber>>(new Map());

  useEffect(() => {
    void getStoryNumbers().then((r) => {
      if (r.ok) setNumbers(new Map(r.data.items.map((n) => [n.slug, n])));
    });
  }, []);

  useEffect(() => {
    void searchStories(sent, page).then((result) => {
      if (!result.ok) return setError(result.error.message);
      setError(null);
      setStories(result.data.items);
      setTotal(result.data.total);
    });
  }, [sent, page]);

  function submit(event: FormEvent) {
    event.preventDefault();
    setPage(1);
    setSent(q.trim());
    const url = q.trim() ? `/tim-kiem?q=${encodeURIComponent(q.trim())}` : "/tim-kiem";
    window.history.replaceState(null, "", url);
  }

  const pages = Math.max(1, Math.ceil(total / 12));
  return (
    <div className="wrap">
      <form className="search-bar" onSubmit={submit} role="search">
        <input
          type="search"
          value={q}
          onChange={(e) => setQ(e.target.value)}
          placeholder="Tên truyện hoặc tác giả — gõ không dấu cũng được"
          aria-label="Tìm truyện"
        />
        <button type="submit" className="btn-main">Tìm kiếm</button>
      </form>
      <p role="status">
        {error ?? (sent ? `${total} kết quả cho “${sent}”` : `${total} truyện đang có`)}
      </p>
      <div className="grid">
        {stories.map((story) => (
          <RealStoryCard key={story.id} story={story} numbers={numbers.get(story.slug)} />
        ))}
      </div>
      {stories.length === 0 && !error && <p>Không tìm thấy truyện nào. Thử bỏ dấu hoặc rút ngắn từ khóa.</p>}
      <div className="pager">
        <button type="button" className="btn-ghost" disabled={page <= 1} onClick={() => setPage(page - 1)}>← Trước</button>
        <span>Trang {page}/{pages}</span>
        <button type="button" className="btn-ghost" disabled={page >= pages} onClick={() => setPage(page + 1)}>Sau →</button>
      </div>
    </div>
  );
}
