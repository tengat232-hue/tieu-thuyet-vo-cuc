"use client";

import { useState } from "react";

/** "Mạch truyện" of prototypes/story-detail.html: chapters on an infinity thread. */
export function StoryThread({ chapters, slug }: { chapters: number; slug: string }) {
  const marks = [1, Math.max(2, Math.round(chapters / 3)), Math.max(3, Math.round((chapters * 2) / 3)), chapters]
    .filter((v, i, a) => a.indexOf(v) === i);
  const names = ["Khởi đầu", "Vòng xoay thứ nhất", "Vòng xoay thứ hai", "Chương mới nhất"];
  const [active, setActive] = useState(marks.length - 1);
  const pos = (i: number) => 12 + (i / Math.max(1, marks.length - 1)) * 76;

  return (
    <>
      <div className="thread">
        <svg viewBox="0 0 1200 190" preserveAspectRatio="none" aria-hidden="true">
          <path
            d="M60,95 C300,10 420,180 600,95 C780,10 900,180 1140,95"
            fill="none"
            stroke="rgba(11,90,104,.35)"
            strokeWidth="2"
            strokeDasharray="3 7"
          />
        </svg>
        {marks.map((ch, i) => (
          <a
            key={ch}
            className={`mile${active === i ? " on" : ""}`}
            style={{ left: `${pos(i)}%`, top: i % 2 ? "68%" : "32%" }}
            href={`/truyen/${slug}/chuong-${ch}`}
            onMouseEnter={() => setActive(i)}
            onFocus={() => setActive(i)}
          >
            <span className="dot" />
            <span className="lab">CHƯƠNG {ch}</span>
            <span className="name">{names[i] ?? `Chương ${ch}`}</span>
          </a>
        ))}
      </div>
      <p className="thread-note" role="status">
        {names[active]} — chương {marks[active]}. Bấm vào mốc để đọc.
      </p>
    </>
  );
}
