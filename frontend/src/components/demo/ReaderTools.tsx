"use client";

import { useEffect, useRef, useState, type ReactNode } from "react";
import { accountApi, getBookmarks, loggedInHint } from "../../lib/api/account";

type Theme = "" | "sepia" | "night";
const THEMES: { value: Theme; label: string }[] = [
  { value: "", label: "Giấy" },
  { value: "sepia", label: "Vàng" },
  { value: "night", label: "Đêm" },
];

/**
 * Reader toolbar + infinity-thread progress rail (prototypes/reader.html).
 * Theme uses the FE-01 tokens (html[data-theme]). With a real story/chapter
 * id and a logged-in reader, opening the chapter saves reading progress and
 * the bookmark button writes to the account API (Release 0.9 step 3);
 * guests keep the local-only behaviour and are sent to log in for bookmarks.
 */
export function ReaderTools({
  children,
  storyId,
  chapterId,
  chapterNumber,
  slug,
}: {
  children: ReactNode;
  storyId?: string;
  chapterId?: string;
  chapterNumber?: number;
  slug?: string;
}) {
  const [theme, setTheme] = useState<Theme>("");
  const [fontSize, setFontSize] = useState(19);
  const [saved, setSaved] = useState(false);
  const [bookmarkId, setBookmarkId] = useState<string | null>(null);
  const [pct, setPct] = useState(0);
  const dotRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const stored = localStorage.getItem("vc-reader-theme");
    let raf = 0;
    if (stored === "sepia" || stored === "night") {
      document.documentElement.setAttribute("data-theme", stored);
      raf = requestAnimationFrame(() => setTheme(stored));
    }
    return () => {
      cancelAnimationFrame(raf);
      document.documentElement.removeAttribute("data-theme");
    };
  }, []);

  // Save where the reader stopped, so the bookshelf can continue here.
  useEffect(() => {
    if (!storyId || !chapterNumber || !loggedInHint()) return;
    void accountApi("PUT", `/me/progress/${encodeURIComponent(storyId)}`, {
      chapterNumber,
    });
  }, [storyId, chapterNumber]);

  useEffect(() => {
    if (!chapterId || !loggedInHint()) return;
    let alive = true;
    getBookmarks().then((result) => {
      if (!alive || !result.ok) return;
      const found = result.data.items.find((b) => b.chapterId === chapterId);
      if (found) {
        setSaved(true);
        setBookmarkId(found.id);
      }
    });
    return () => {
      alive = false;
    };
  }, [chapterId]);

  async function toggleBookmark() {
    if (!chapterId || !loggedInHint()) {
      const back = slug && chapterNumber ? `/truyen/${slug}/chuong-${chapterNumber}` : "/";
      window.location.assign(`/dang-nhap?tiep=${encodeURIComponent(back)}`);
      return;
    }
    if (saved && bookmarkId) {
      const result = await accountApi(
        "DELETE",
        `/me/bookmarks/${encodeURIComponent(bookmarkId)}`,
      );
      if (result.ok) {
        setSaved(false);
        setBookmarkId(null);
      }
      return;
    }
    const result = await accountApi<{ id: string }>("POST", "/me/bookmarks", { chapterId });
    if (result.ok) {
      setSaved(true);
      setBookmarkId(result.data.id);
    }
  }

  useEffect(() => {
    let ticking = false;
    const onScroll = () => {
      if (ticking) return;
      ticking = true;
      requestAnimationFrame(() => {
        const h = document.documentElement.scrollHeight - innerHeight;
        const p = h > 0 ? Math.min(1, Math.max(0, scrollY / h)) : 0;
        setPct(Math.round(p * 100));
        // Dot rides the lemniscate rail as reading progresses.
        const t = p * Math.PI * 2 - Math.PI / 2;
        const sn = Math.sin(t);
        const cs = Math.cos(t);
        const d = 1 + sn * sn;
        if (dotRef.current) {
          dotRef.current.style.left = `${22 + (cs / d) * 18}px`;
          dotRef.current.style.top = `${((sn * cs) / d + 0.5) * 100}%`;
        }
        ticking = false;
      });
    };
    addEventListener("scroll", onScroll, { passive: true });
    onScroll();
    return () => removeEventListener("scroll", onScroll);
  }, []);

  const pickTheme = (value: Theme) => {
    setTheme(value);
    if (value) {
      document.documentElement.setAttribute("data-theme", value);
      localStorage.setItem("vc-reader-theme", value);
    } else {
      document.documentElement.removeAttribute("data-theme");
      localStorage.removeItem("vc-reader-theme");
    }
  };

  return (
    <>
      <div className="thread-rail" aria-hidden="true">
        <svg viewBox="0 0 44 400" preserveAspectRatio="none">
          <path
            d="M22,200 C22,80 40,40 22,10 C4,40 4,160 22,200 C40,240 40,360 22,390 C4,360 4,240 22,200 Z"
            fill="none"
            stroke="rgba(11,90,104,.35)"
            strokeWidth="1.6"
            strokeDasharray="3 6"
          />
        </svg>
        <div className="rail-dot" ref={dotRef} />
        <div className="rail-pct">{pct}%</div>
      </div>
      <div className="toolbar" role="toolbar" aria-label="Tùy chọn đọc">
        <button type="button" aria-label="Chữ nhỏ hơn" onClick={() => setFontSize(Math.max(16, fontSize - 1))}>
          A−
        </button>
        <button type="button" aria-label="Chữ lớn hơn" onClick={() => setFontSize(Math.min(24, fontSize + 1))}>
          A+
        </button>
        <span className="sep" aria-hidden="true" />
        {THEMES.map((t) => (
          <button
            key={t.label}
            type="button"
            className={theme === t.value ? "on" : undefined}
            aria-pressed={theme === t.value}
            onClick={() => pickTheme(t.value)}
          >
            {t.label}
          </button>
        ))}
        <span className="sep" aria-hidden="true" />
        <button type="button" aria-pressed={saved} onClick={() => void toggleBookmark()}>
          {saved ? "♥ Đã lưu dấu" : "♡ Lưu dấu"}
        </button>
      </div>
      <article className="chapter" style={{ fontSize }}>
        {children}
      </article>
    </>
  );
}
