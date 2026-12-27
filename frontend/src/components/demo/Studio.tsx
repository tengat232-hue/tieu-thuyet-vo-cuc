"use client";

import { useEffect, useRef, useState } from "react";
import { demoBySlug, demoStudio } from "../../demo/data";
import { Cover } from "../domain/CoverArt";

/** Author studio of prototypes/author-studio.html. Local draft only —
 * publish shows a toast until the author API lands (steps 3–5). */
export function Studio() {
  const books = demoStudio.mySlugs.map((slug) => demoBySlug.get(slug)!).filter(Boolean);
  const [selected, setSelected] = useState(0);
  const [title, setTitle] = useState(demoStudio.draftTitle);
  const [body, setBody] = useState(demoStudio.draftBody);
  const [saved, setSaved] = useState(true);
  const [toast, setToast] = useState(false);
  const [heatOn, setHeatOn] = useState(false);
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);

  useEffect(() => {
    const t = setTimeout(() => setHeatOn(true), 250);
    return () => clearTimeout(t);
  }, []);

  const words = body.trim() ? body.trim().split(/\s+/).length : 0;
  const book = books[selected];

  const edit = (value: string, setter: (v: string) => void) => {
    setter(value);
    setSaved(false);
    if (timer.current) clearTimeout(timer.current);
    timer.current = setTimeout(() => setSaved(true), 900);
  };

  return (
    <>
      <div className="st-grid">
        <aside className="panel" aria-label="Truyện của tôi">
          <h3>Truyện của tôi</h3>
          {books.map((b, i) => (
            <button
              key={b.slug}
              type="button"
              className={`mybook${i === selected ? " on" : ""}`}
              aria-pressed={i === selected}
              onClick={() => setSelected(i)}
            >
              <Cover story={b} />
              <span>
                <b>{b.title}</b>
                <span>
                  {b.chapters} chương · {b.reads} lượt đọc
                </span>
              </span>
            </button>
          ))}
        </aside>

        <section className="editor" aria-label="Soạn chương mới">
          <div className="ed-bar">
            <span className="ch">
              {book.title} · Chương {book.chapters + 1}
            </span>
            <span className="saved" role="status">
              {saved ? (
                <>
                  Bản nháp · <b>đã lưu tự động</b>
                </>
              ) : (
                "Đang viết…"
              )}
            </span>
          </div>
          <input
            className="ed-title"
            value={title}
            onChange={(e) => edit(e.target.value, setTitle)}
            aria-label="Tên chương"
          />
          <textarea
            className="ed-body"
            value={body}
            onChange={(e) => edit(e.target.value, setBody)}
            aria-label="Nội dung chương"
          />
          <div className="ed-foot">
            <span className="wordcount">
              <b>{words.toLocaleString("vi-VN")}</b> / 2.000 chữ
            </span>
            <div className="goal" aria-hidden="true">
              <i style={{ width: `${Math.min(100, (words / 2000) * 100)}%` }} />
            </div>
            <button type="button" className="btn-ghost" onClick={() => setSaved(true)}>
              Lưu nháp
            </button>
            <button
              type="button"
              className="btn-main"
              onClick={() => {
                setToast(true);
                setTimeout(() => setToast(false), 4200);
              }}
            >
              Đăng chương ↗
            </button>
          </div>
        </section>

        <aside>
          <div className="panel" style={{ marginBottom: 26 }}>
            <h3>Độc giả đang đọc</h3>
            <div className="heat" aria-hidden="true">
              {demoStudio.heat.map((h, i) => (
                <i
                  key={i}
                  title={`Chương ${book.chapters - demoStudio.heat.length + 1 + i}: ${h}%`}
                  style={{ height: heatOn ? `${h}%` : 0, transitionDelay: `${i * 70}ms` }}
                />
              ))}
            </div>
            <div className="heat-lab">
              <span>Chương {book.chapters - demoStudio.heat.length + 1}</span>
              <span>{book.chapters}</span>
            </div>
            <p style={{ fontSize: 13.5, color: "#43555e", lineHeight: 1.65, marginTop: 12 }}>
              Cột càng cao, chương càng được đọc lại nhiều. Độc giả đang quay lại đọc đoạn cao trào nhất.
            </p>
          </div>
          <div className="panel" style={{ marginBottom: 26 }}>
            <h3>Hôm nay</h3>
            {demoStudio.today.map((s) => (
              <div key={s.label} className="stat-row">
                <span>{s.label}</span>
                <span>
                  <b>{s.value}</b> <span className="up">{s.delta}</span>
                </span>
              </div>
            ))}
          </div>
          <div className="panel">
            <h3>Bình luận mới</h3>
            {demoStudio.comments.map((c) => (
              <div key={c.who} className="cmt-row">
                <b>{c.who}</b> {c.text}
                <span>{c.where}</span>
              </div>
            ))}
          </div>
        </aside>
      </div>
      <div className={`toast${toast ? " show" : ""}`} role="status">
        ✓ Đã đăng chương {book.chapters + 1} (mẫu) — người theo dõi sẽ nhận thông báo
      </div>
    </>
  );
}
