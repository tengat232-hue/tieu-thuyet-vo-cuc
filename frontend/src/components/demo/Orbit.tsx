"use client";

import Image from "next/image";
import Link from "next/link";
import { useEffect, useRef, useState } from "react";
import { formatRating } from "../../lib/format";
import { CoverArt, type StoryView } from "../domain/CoverArt";

/** Homepage P "Vòng Vô Cực": covers orbit the infinity curve (lemniscate). */
export function Orbit({ stories }: { stories: StoryView[] }) {
  const stageRef = useRef<HTMLDivElement>(null);
  const orbRefs = useRef<(HTMLAnchorElement | null)[]>([]);
  const [active, setActive] = useState(0);
  const state = useRef({ phase: 0, speed: 0.00045, target: 0.00045, hover: -1 });

  useEffect(() => {
    const stage = stageRef.current;
    if (!stage) return;
    if (matchMedia("(prefers-reduced-motion: reduce)").matches) {
      // Static ring: place covers once, no animation loop.
      place(0.6);
      return;
    }
    let raf = 0;
    const tick = () => {
      const s = state.current;
      s.speed += (s.target - s.speed) * 0.04;
      s.phase += s.speed;
      place(s.phase);
      raf = requestAnimationFrame(tick);
    };
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);

    function place(phase: number) {
      if (!stage) return;
      const W = stage.clientWidth;
      const H = stage.clientHeight;
      const orbW = W <= 980 ? 76 : 128;
      orbRefs.current.forEach((el, i) => {
        if (!el) return;
        const t = phase + (i / stories.length) * Math.PI * 2;
        const sn = Math.sin(t);
        const cs = Math.cos(t);
        const d = 1 + sn * sn;
        const x = cs / d;
        const y = (sn * cs) / d;
        const px = W / 2 + x * W * 0.44;
        const py = H / 2 + y * H * 0.78;
        const depth = (y + 1.6) / 2.2;
        // Keep the centre clear: a cover crossing the middle (logo, title,
        // button) shrinks and fades out completely before it gets there.
        const centre = Math.min(1, Math.abs(x) / 0.45);
        const clear = centre * centre * (3 - 2 * centre);
        const hovered = state.current.hover === i && clear > 0.5;
        const sc =
          (0.62 + depth * 0.5) * (0.45 + 0.55 * clear) * (hovered ? 1.22 : 1);
        el.style.transform = `translate(${px - orbW / 2}px, ${py - orbW * 0.75}px) scale(${sc}) rotate(${x * 7}deg)`;
        el.style.zIndex = hovered ? "20" : String(Math.round(depth * 10));
        el.style.opacity = String((0.55 + depth * 0.45) * clear);
        el.style.pointerEvents = clear > 0.35 ? "auto" : "none";
      });
    }
  }, [stories.length]);

  const current = stories[active] ?? stories[0];
  if (!current) return null;

  return (
    <>
      <div
        className="orbit-stage"
        ref={stageRef}
        onMouseMove={(e) => {
          const r = e.currentTarget.getBoundingClientRect();
          state.current.target =
            0.00045 + (Math.abs(e.clientX - r.left - r.width / 2) / r.width) * 0.0022;
        }}
        onMouseLeave={() => {
          state.current.target = 0.00045;
          state.current.hover = -1;
        }}
      >
        <svg className="orbit-path" viewBox="0 0 1200 560" preserveAspectRatio="none" aria-hidden="true">
          <path
            d="M600,280 C600,120 820,40 960,120 C1120,210 1120,350 960,440 C820,520 600,440 600,280 C600,120 380,40 240,120 C80,210 80,350 240,440 C380,520 600,440 600,280 Z"
            fill="none"
            stroke="rgba(11,90,104,.28)"
            strokeWidth="1.6"
            strokeDasharray="3 7"
          />
        </svg>
        <div className="orbit-center">
          <Image className="orbit-logo" src="/logo.png" alt="Logo Tiểu Thuyết Vô Cực" width={118} height={118} />
          <div className="orbit-title">{current.title}</div>
          <div className="orbit-sub">
            {[current.genre?.toUpperCase(), current.author.toUpperCase(), `★ ${formatRating(current.ratingAverage)}`]
              .filter(Boolean)
              .join(" · ")}
          </div>
          <Link className="orbit-btn" href={`/truyen/${current.slug}`}>
            Đọc ngay ↗
          </Link>
        </div>
        {stories.map((s, i) => (
          <Link
            key={s.slug}
            href={`/truyen/${s.slug}`}
            className="orb"
            ref={(el) => {
              orbRefs.current[i] = el;
            }}
            aria-label={`Đọc ${s.title}`}
            onMouseEnter={() => {
              state.current.hover = i;
              setActive(i);
            }}
            onFocus={() => {
              state.current.hover = i;
              setActive(i);
            }}
            onBlur={() => {
              state.current.hover = -1;
            }}
          >
            {s.coverUrl ? (
              // eslint-disable-next-line @next/next/no-img-element
              <img className="cover-img orb-img" src={s.coverUrl} alt="" loading="lazy" />
            ) : (
              <CoverArt story={s} />
            )}
            <div className="ct">
              <small>{s.genre ?? "Truyện"}</small>
              <h3>{s.title}</h3>
              <span>{s.author}</span>
            </div>
          </Link>
        ))}
      </div>
      <div className="orbit-hint">DI CHUỘT ĐỂ TĂNG TỐC VÒNG QUAY · BẤM VÀO BÌA ĐỂ CHỌN TRUYỆN</div>
    </>
  );
}
