"use client";

import { useState } from "react";

export type ThreadChapter = { number: number; title: string };

/**
 * "Mạch truyện" of prototypes/story-detail.html: chapters on an infinity
 * thread. Marks come from the real published chapter list, so a hidden or
 * missing chapter is never linked, and each mark shows its real title.
 */
export function StoryThread({ chapters, slug }: { chapters: ThreadChapter[]; slug: string }) {
  const picks = [0, Math.floor(chapters.length / 3), Math.floor((chapters.length * 2) / 3), chapters.length - 1]
    .filter((v, i, a) => v >= 0 && a.indexOf(v) === i);
  const marks = picks.map((i) => chapters[i]);
  const [active, setActive] = useState(Math.max(0, marks.length - 1));
  const pos = (i: number) => 12 + (i / Math.max(1, marks.length - 1)) * 76;
  const clean = (c: ThreadChapter) =>
    c.title.replace(new RegExp(`^Chương\\s+${c.number}\\s*[:.\\-–]?\\s*`, "i"), "") || c.title;

  if (marks.length === 0) return null;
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
            key={ch.number}
            className={`mile${active === i ? " on" : ""}`}
            style={{ left: `${pos(i)}%`, top: i % 2 ? "68%" : "32%" }}
            href={`/truyen/${slug}/chuong-${ch.number}`}
            onMouseEnter={() => setActive(i)}
            onFocus={() => setActive(i)}
          >
            <span className="dot" />
            <span className="lab">CHƯƠNG {ch.number}</span>
            <span className="name">{clean(ch)}</span>
          </a>
        ))}
      </div>
      <p className="thread-note" role="status">
        Chương {marks[active].number}: {clean(marks[active])}. Bấm vào mốc để đọc.
      </p>
    </>
  );
}
