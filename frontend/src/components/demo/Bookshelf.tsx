"use client";

import Link from "next/link";
import { useCallback, useEffect, useMemo, useState } from "react";
import { demoBySlug } from "../../demo/data";
import {
  accountApi,
  getBookmarks,
  getLibrary,
  getRecent,
  type Bookmark,
  type LibraryItem,
} from "../../lib/api/account";
import { Cover } from "../domain/CoverArt";

type Sort = "recent" | "progress" | "title";
const SORTS: { value: Sort; label: string }[] = [
  { value: "recent", label: "Đọc gần đây" },
  { value: "progress", label: "Sắp đọc xong" },
  { value: "title", label: "Tên A–Z" },
];

type ShelfState =
  | { kind: "loading" }
  | { kind: "guest" }
  | { kind: "error"; message: string }
  | { kind: "ready"; recent: LibraryItem[]; all: LibraryItem[]; bookmarks: Bookmark[] };

function percent(item: LibraryItem): number {
  if (!item.chapterNumber || item.publishedChapterCount === 0) return 0;
  return Math.min(100, Math.round((item.chapterNumber / item.publishedChapterCount) * 100));
}

function spineStyle(item: LibraryItem) {
  const demo = demoBySlug.get(item.slug);
  return {
    background: demo
      ? `linear-gradient(180deg, ${demo.c2}, ${demo.c1})`
      : "linear-gradient(180deg, #1193A5, #0B3D4A)",
  };
}

/**
 * Bookshelf of prototypes/bookshelf.html, on the real account API
 * (Release 0.9 step 3): only the 5 most recently read on the shelf, plus
 * followed stories and bookmarks below.
 */
export function Bookshelf() {
  const [state, setState] = useState<ShelfState>({ kind: "loading" });
  const [query, setQuery] = useState("");
  const [sort, setSort] = useState<Sort>("recent");

  const load = useCallback(async (): Promise<ShelfState> => {
    const [recent, all, bookmarks] = await Promise.all([
      getRecent(),
      getLibrary(),
      getBookmarks(),
    ]);
    if (!recent.ok) {
      return recent.error.status === 401
        ? { kind: "guest" }
        : { kind: "error", message: recent.error.message };
    }
    return {
      kind: "ready",
      recent: recent.data.items,
      all: all.ok ? all.data.items : recent.data.items,
      bookmarks: bookmarks.ok ? bookmarks.data.items : [],
    };
  }, []);

  useEffect(() => {
    let alive = true;
    load().then((next) => {
      if (alive) setState(next);
    });
    return () => {
      alive = false;
    };
  }, [load]);

  const reload = useCallback(() => {
    load().then(setState);
  }, [load]);

  const items = useMemo(() => {
    if (state.kind !== "ready") return [];
    const filtered = state.recent.filter((item) =>
      item.title.toLowerCase().includes(query.trim().toLowerCase()),
    );
    if (sort === "progress") return [...filtered].sort((a, b) => percent(b) - percent(a));
    if (sort === "title")
      return [...filtered].sort((a, b) => a.title.localeCompare(b.title, "vi"));
    return filtered;
  }, [state, query, sort]);

  if (state.kind === "loading") {
    return (
      <div className="auth-card" aria-busy="true">
        <p>Đang mở tủ sách của bạn…</p>
      </div>
    );
  }
  if (state.kind === "guest") {
    return (
      <div className="auth-card">
        <p>Đăng nhập để thấy tủ sách, dấu trang và chỗ bạn đang đọc dở.</p>
        <p className="auth-alt">
          <Link href="/dang-nhap?tiep=/tu-sach">Đăng nhập</Link> hoặc{" "}
          <Link href="/dang-ky">đăng ký tài khoản mới</Link>.
        </p>
      </div>
    );
  }
  if (state.kind === "error") {
    return (
      <div className="auth-card">
        <p>Chưa kết nối được tới máy chủ tài khoản. {state.message}</p>
        <p className="auth-alt">
          <button type="button" className="btn-ghost" onClick={reload}>
            Thử lại
          </button>
        </p>
      </div>
    );
  }

  const first = items[0];
  const following = state.all.filter((item) => item.following);

  async function removeBookmark(id: string) {
    const result = await accountApi("DELETE", `/me/bookmarks/${encodeURIComponent(id)}`);
    if (result.ok) reload();
  }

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
          {items.map((item) => (
            <Link
              key={item.storyId}
              className="slot"
              href={`/truyen/${item.slug}/chuong-${item.chapterNumber ?? 1}`}
              aria-label={`Đọc tiếp ${item.title}, chương ${item.chapterNumber ?? 1}, đã đọc ${percent(item)}%`}
            >
              <span className="spine" style={spineStyle(item)}>
                <span className="st">{item.title}</span>
                <span className="prog" style={{ height: `${percent(item)}%` }} />
                <span className="pct">{percent(item)}%</span>
              </span>
            </Link>
          ))}
          {items.length === 0 && (
            <p>
              {state.recent.length === 0
                ? "Kệ còn trống. Mở một truyện và đọc chương đầu, cuốn sách sẽ tự lên kệ."
                : `Không có cuốn nào khớp “${query}”.`}
            </p>
          )}
        </div>
        <div className="shelf-board" aria-hidden="true" />
        <div className="shelf-hint">GÁY SÁCH VÀNG DẦN THEO TIẾN ĐỘ · RÊ CHUỘT ĐỂ RÚT MỘT CUỐN RA</div>
      </div>

      {first && (
        <div className="continue-card reveal in">
          {demoBySlug.get(first.slug) ? (
            <Cover story={demoBySlug.get(first.slug)!} />
          ) : (
            <span className="spine" style={spineStyle(first)} aria-hidden="true" />
          )}
          <div>
            <div className="lab">ĐỌC TIẾP</div>
            <h2>{first.title}</h2>
            <p>
              Bạn đang ở chương {first.chapterNumber ?? 1}/{first.publishedChapterCount}
              {first.newChapters > 0 ? ` — còn ${first.newChapters} chương mới chưa đọc.` : "."}
            </p>
            <div className="bigbar" aria-hidden="true">
              <i style={{ width: `${percent(first)}%` }} />
            </div>
          </div>
          <Link
            className="btn-main"
            href={`/truyen/${first.slug}/chuong-${first.chapterNumber ?? 1}`}
          >
            Đọc tiếp chương {first.chapterNumber ?? 1} ↗
          </Link>
        </div>
      )}

      {following.length > 0 && (
        <section className="block" aria-labelledby="shelf-following">
          <div className="shead">
            <h2 id="shelf-following">
              Đang <em>theo dõi</em>
            </h2>
            <span className="sub">{following.length} truyện</span>
          </div>
          <ul className="auth-list">
            {following.map((item) => (
              <li key={item.storyId}>
                <Link href={`/truyen/${item.slug}`}>
                  <b>{item.title}</b>
                  <span>
                    {item.visible
                      ? `${item.publishedChapterCount} chương${item.newChapters > 0 ? ` · ${item.newChapters} chương mới` : ""}`
                      : "Không còn khả dụng"}
                  </span>
                </Link>
              </li>
            ))}
          </ul>
        </section>
      )}

      {state.bookmarks.length > 0 && (
        <section className="block" aria-labelledby="shelf-bookmarks">
          <div className="shead">
            <h2 id="shelf-bookmarks">
              Dấu <em>trang</em>
            </h2>
            <span className="sub">{state.bookmarks.length} dấu</span>
          </div>
          <ul className="auth-list">
            {state.bookmarks.map((bookmark) => (
              <li key={bookmark.id}>
                <Link href={`/truyen/${bookmark.slug}/chuong-${bookmark.chapterNumber}`}>
                  <b>{bookmark.title}</b>
                  <span>
                    Chương {bookmark.chapterNumber}
                    {bookmark.note ? ` · ${bookmark.note}` : ""}
                  </span>
                </Link>
                <button
                  type="button"
                  className="btn-ghost"
                  onClick={() => void removeBookmark(bookmark.id)}
                >
                  Bỏ dấu
                </button>
              </li>
            ))}
          </ul>
        </section>
      )}
      <div style={{ height: 60 }} />
    </>
  );
}
