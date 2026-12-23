"use client";

import { useEffect, useRef } from "react";

const books = [
  "Vô Cực Kiếm Tôn",
  "Đế Vương Hồi Sinh",
  "Thần Y Xuống Núi",
  "Ma Tôn Trọng Sinh",
  "Tổng Tài Bá Đạo",
  "Chiến Thần Vô Song",
  "Hệ Thống Vô Địch",
  "Kiếm Lai Cửu Thiên",
];
const hues = [190, 210, 160, 265, 330, 20, 140, 230];

export default function DemoHomePage() {
  const stageRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const stage = stageRef.current;
    if (!stage) return;
    const cards = [...stage.querySelectorAll<HTMLElement>(".orbit-card")];
    const reduced = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    let raf = 0;
    const start = performance.now();
    const tick = (now: number) => {
      const t = reduced ? 0 : (now - start) / 24000;
      const rect = stage.getBoundingClientRect();
      const a = rect.width * 0.36;
      const b = rect.height * 0.34;
      cards.forEach((card, i) => {
        const phase = (i / cards.length + t) * Math.PI * 2;
        // Lemniscate of Gerono: x = a*cos, y = b*sin*cos
        const x = a * Math.cos(phase);
        const y = b * Math.sin(phase) * Math.cos(phase) * 1.6;
        const depth = 0.85 + 0.15 * Math.sin(phase);
        card.style.transform = `translate(-50%,-50%) translate(${x}px,${y}px) scale(${depth})`;
        card.style.zIndex = String(Math.round(depth * 100));
        card.style.opacity = String(0.55 + depth * 0.45);
      });
      raf = requestAnimationFrame(tick);
    };
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
  }, []);

  return (
    <main className="home">
      <div className="curtain" aria-hidden="true" />
      <nav className="home-nav">
        <span className="brand"><img src="/logo.svg" alt="" className="brand-logo" /> Tiểu Thuyết Vô Cực</span>
        <span className="nav-links">Thể loại · Bảng xếp hạng · Kệ sách · Đăng nhập</span>
      </nav>
      <section className="hero">
        <div className="orbit-stage" ref={stageRef}>
          <svg className="orbit-path" viewBox="0 0 100 50" preserveAspectRatio="none" aria-hidden="true">
            <path
              d="M50 25 C38 4 6 4 6 25 C6 46 38 46 50 25 C62 4 94 4 94 25 C94 46 62 46 50 25 Z"
              fill="none"
              stroke="#c9bfa5"
              strokeWidth="0.35"
              strokeDasharray="1.2 1.6"
            />
          </svg>
          <div className="orbit-center">
            <img src="/logo.svg" alt="Tiểu Thuyết Vô Cực" className="center-logo" />
          </div>
          {books.map((title, i) => (
            <a
              key={title}
              className="orbit-card"
              href="/demo/story"
              style={{ background: `linear-gradient(160deg, hsl(${hues[i]} 55% 22%), hsl(${hues[i]} 65% 38%))` }}
            >
              <span className="orbit-card-mark">∞</span>
              <span className="orbit-card-title">{title}</span>
            </a>
          ))}
        </div>
        <h1 className="hero-title">
          {"Truyện hay, đọc không hồi kết".split(" ").map((w, i) => (
            <span key={i} className="word" style={{ animationDelay: `${0.15 + i * 0.09}s` }}>
              {w}{" "}
            </span>
          ))}
        </h1>
        <p className="hero-sub">Hàng nghìn chương mới mỗi ngày · Miễn phí hoàn toàn</p>
        <div className="hero-actions">
          <a className="btn-primary" href="/demo/story">
            Bắt đầu đọc
          </a>
          <a className="btn-ghost" href="/demo/chapter">
            Đọc thử chương 1
          </a>
        </div>
      </section>
      <section className="home-row">
        <h2>Mới cập nhật</h2>
        <div className="book-row">
          {books.map((title, i) => (
            <a key={title} className="book-card" href="/demo/story">
              <span
                className="book-cover"
                style={{ background: `linear-gradient(160deg, hsl(${hues[i]} 55% 22%), hsl(${hues[i]} 65% 38%))` }}
              >
                ∞
              </span>
              <span className="book-title">{title}</span>
              <small>Chương {120 + i * 37} · {i + 1} giờ trước</small>
            </a>
          ))}
        </div>
      </section>
      <style>{`
        .home { min-height: 100vh; background: #f3efe6; color: #14181b; font-family: "Be Vietnam Pro", system-ui, sans-serif; overflow-x: hidden; position: relative; }
        .home::after { content: ""; position: fixed; inset: 0; pointer-events: none; opacity: .05; background-image: url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='140' height='140'%3E%3Cfilter id='n'%3E%3CfeTurbulence baseFrequency='0.9' numOctaves='2'/%3E%3C/filter%3E%3Crect width='140' height='140' filter='url(%23n)'/%3E%3C/svg%3E"); }
        .curtain { position: fixed; inset: 0; background: #0b2230; z-index: 50; animation: curtain 1.1s cubic-bezier(.76,0,.24,1) .15s forwards; pointer-events: none; }
        @keyframes curtain { to { transform: translateY(-100%); } }
        .home-nav { display: flex; justify-content: space-between; align-items: center; padding: 1.1rem 2rem; }
        .brand { font-family: "Instrument Serif", Georgia, serif; font-size: 1.35rem; color: #0b2230; }
        .nav-links { color: #555; font-size: .92rem; }
        .hero { text-align: center; padding: 1rem 1rem 3rem; }
        .orbit-stage { position: relative; height: min(58vh, 30rem); max-width: 64rem; margin: 0 auto; }
        .orbit-path { position: absolute; inset: 8% 4%; width: 92%; height: 84%; }
        .orbit-center { position: absolute; left: 50%; top: 50%; transform: translate(-50%,-50%); z-index: 200; pointer-events: none; }
        .center-logo { width: 9rem; height: 9rem; object-fit: contain; filter: drop-shadow(0 14px 30px rgba(185,138,46,.35)); } .brand-logo { width: 2rem; height: 2rem; object-fit: contain; vertical-align: -0.55rem; }
        .orbit-card { position: absolute; left: 50%; top: 50%; width: 6.4rem; aspect-ratio: 2/3; border-radius: .45rem; color: #f3efe6; text-decoration: none; display: flex; flex-direction: column; align-items: center; justify-content: center; gap: .4rem; padding: .6rem; text-align: center; box-shadow: 0 16px 36px rgba(11,34,48,.35); will-change: transform; }
        .orbit-card-mark { color: #d9b45c; font-size: 1.3rem; }
        .orbit-card-title { font-family: "Instrument Serif", Georgia, serif; font-size: .92rem; line-height: 1.25; }
        .hero-title { font-family: "Instrument Serif", Georgia, serif; font-weight: 400; font-size: clamp(2.2rem, 6vw, 4rem); color: #0b2230; margin: .5rem 0 .6rem; }
        .word { display: inline-block; margin-right: .28em; opacity: 0; transform: translateY(.5em); animation: rise .8s cubic-bezier(.22,1,.36,1) forwards; }
        @keyframes rise { to { opacity: 1; transform: none; } }
        .hero-sub { color: #666; margin: 0 0 1.6rem; }
        .hero-actions { display: flex; gap: .8rem; justify-content: center; flex-wrap: wrap; }
        .btn-primary { background: #0b5a68; color: #fff; padding: .85rem 1.7rem; border-radius: 999px; text-decoration: none; font-weight: 600; }
        .btn-ghost { color: #0b2230; border: 1px solid #c9bfa5; padding: .85rem 1.5rem; border-radius: 999px; text-decoration: none; }
        .home-row { max-width: 72rem; margin: 0 auto; padding: 1rem 1.5rem 4rem; }
        .home-row h2 { font-family: "Instrument Serif", Georgia, serif; font-weight: 400; font-size: 1.9rem; color: #0b2230; }
        .book-row { display: grid; grid-template-columns: repeat(auto-fill, minmax(8.5rem, 1fr)); gap: 1.4rem; }
        .book-card { display: flex; flex-direction: column; gap: .35rem; color: inherit; text-decoration: none; transition: transform .35s cubic-bezier(.22,1,.36,1); }
        .book-card:hover { transform: translateY(-6px); }
        .book-cover { aspect-ratio: 2/3; border-radius: .5rem; color: #d9b45c; display: grid; place-items: center; font-size: 2.6rem; box-shadow: 0 14px 30px rgba(11,34,48,.28); }
        .book-title { font-weight: 600; line-height: 1.3; }
        .book-card small { color: #888; }
        @media (max-width: 640px) { .nav-links { display: none; } .orbit-card { width: 4.6rem; } .orbit-card-title { font-size: .72rem; } .center-logo { width: 6rem; height: 6rem; } }
        @media (prefers-reduced-motion: reduce) { .curtain { display: none; } .word { animation: none; opacity: 1; transform: none; } }
      `}</style>
    </main>
  );
}
