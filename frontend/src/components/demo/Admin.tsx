"use client";

import { useEffect, useRef, useState } from "react";
import { demoAdmin, demoBySlug } from "../../demo/data";
import { Cover } from "../domain/CoverArt";

function Kpi({ label, value, delta, up, delay }: (typeof demoAdmin.kpis)[number] & { delay: number }) {
  const [shown, setShown] = useState(0);
  useEffect(() => {
    if (matchMedia("(prefers-reduced-motion: reduce)").matches) {
      const id = requestAnimationFrame(() => setShown(value));
      return () => cancelAnimationFrame(id);
    }
    let raf = 0;
    const t0 = performance.now() + delay;
    const step = (t: number) => {
      const p = Math.min(1, Math.max(0, (t - t0) / 1500));
      setShown(Math.round(value * (1 - Math.pow(1 - p, 3))));
      if (p < 1) raf = requestAnimationFrame(step);
    };
    raf = requestAnimationFrame(step);
    return () => cancelAnimationFrame(raf);
  }, [value, delay]);
  return (
    <div className="kpi">
      <span className="lab">{label}</span>
      <b>{shown.toLocaleString("vi-VN")}</b>
      <span className={`delta ${up ? "up" : "down"}`}>{delta}</span>
    </div>
  );
}

/** Admin room of prototypes/admin.html. Sample data; approve/reject and the
 * live feed are local until the moderation API lands. */
export function Admin() {
  const [queue, setQueue] = useState(demoAdmin.queue.map((q, i) => ({ ...q, id: i, done: false })));
  const [feed, setFeed] = useState<string[]>(demoAdmin.feed.slice(0, 3));
  const feedIndex = useRef(3);

  useEffect(() => {
    if (matchMedia("(prefers-reduced-motion: reduce)").matches) return;
    const id = setInterval(() => {
      setFeed((f) => [demoAdmin.feed[feedIndex.current++ % demoAdmin.feed.length], ...f].slice(0, 7));
    }, 4200);
    return () => clearInterval(id);
  }, []);

  const pts = demoAdmin.hourly.map(
    (v, i) => `${(i / (demoAdmin.hourly.length - 1)) * 700},${240 - 14 - (v / 100) * 200}`,
  );
  const line = `M${pts.join(" L")}`;

  const decide = (id: number) => {
    setQueue((q) => q.map((row) => (row.id === id ? { ...row, done: true } : row)));
    setTimeout(() => setQueue((q) => q.filter((row) => row.id !== id)), 600);
  };

  return (
    <>
      <div className="kpis">
        {demoAdmin.kpis.map((k, i) => (
          <Kpi key={k.label} {...k} delay={i * 130} />
        ))}
      </div>
      <div className="ad-grid">
        <div>
          <div className="panel" style={{ marginBottom: 26 }}>
            <h3>Lượt đọc 24 giờ qua</h3>
            <div className="sub">Đỉnh lúc 21:00 — giờ vàng đọc truyện</div>
            <svg className="chart" viewBox="0 0 700 240" preserveAspectRatio="none" role="img"
              aria-label="Biểu đồ lượt đọc theo giờ, cao nhất vào buổi tối">
              <path className="area" d={`${line} L700,240 L0,240 Z`} />
              <path className="line" d={line} />
            </svg>
          </div>
          <div className="panel">
            <h3>Hàng chờ kiểm duyệt</h3>
            <div className="sub">Truyện/chương mới cần duyệt trước khi công khai</div>
            {queue.map((row) => {
              const story = demoBySlug.get(row.slug)!;
              return (
                <div key={row.id} className={`queue-row${row.done ? " done" : ""}`}>
                  <Cover story={story} />
                  <div>
                    <b>{row.title}</b>
                    <span>{row.meta}</span>
                  </div>
                  <div className="acts">
                    <button type="button" className="qbtn ok" onClick={() => decide(row.id)}>
                      Duyệt
                    </button>
                    <button type="button" className="qbtn" onClick={() => decide(row.id)}>
                      Từ chối
                    </button>
                  </div>
                </div>
              );
            })}
            {queue.length === 0 && <p>Hàng chờ trống — đã xử lý hết 🎉</p>}
          </div>
        </div>
        <aside className="panel" aria-label="Dòng hoạt động trực tiếp">
          <h3>Dòng hoạt động trực tiếp</h3>
          <div className="sub">Cập nhật theo thời gian thực (mẫu)</div>
          {feed.map((f, i) => (
            <div key={`${f}-${i}`} className="feed-row">
              <span className="dot" aria-hidden="true" />
              <div>
                {f}
                <br />
                <span>vừa xong</span>
              </div>
            </div>
          ))}
        </aside>
      </div>
    </>
  );
}
