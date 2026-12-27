"use client";

import Link from "next/link";
import { useEffect, useState } from "react";
import { getRankings, type Ranking } from "../../lib/api/community";
import { formatRating } from "../../lib/format";

type Period = "day" | "week" | "all";
const TABS: [Period, string][] = [
  ["day", "Ngày"],
  ["week", "Tuần"],
  ["all", "Mọi lúc"],
];

/** Rankings by simple read count, day/week/all-time (#367). */
export function Rankings() {
  const [period, setPeriod] = useState<Period>("week");
  const [data, setData] = useState<Ranking | null>(null);

  useEffect(() => {
    let alive = true;
    getRankings(period).then((r) => {
      if (alive && r.ok) setData(r.data);
    });
    return () => {
      alive = false;
    };
  }, [period]);

  return (
    <aside className="rank" aria-label="Bảng xếp hạng">
      <h3>Bảng xếp hạng</h3>
      <div className="rank-tabs" role="tablist" aria-label="Khoảng thời gian">
        {TABS.map(([value, label]) => (
          <button
            key={value}
            type="button"
            role="tab"
            aria-selected={period === value}
            className={period === value ? "chip on" : "chip"}
            onClick={() => setPeriod(value)}
          >
            {label}
          </button>
        ))}
      </div>
      {(data?.items ?? []).slice(0, 5).map((s, i) => (
        <Link key={s.slug} className="rrow" href={`/truyen/${s.slug}`}>
          <span className="rnum">0{i + 1}</span>
          <span>
            <b>{s.title}</b>
            <span>
              {s.author} · {s.reads.toLocaleString("vi-VN")} lượt đọc
              {s.ratingAverage ? ` · ★ ${formatRating(s.ratingAverage)}` : ""}
            </span>
          </span>
        </Link>
      ))}
      {data && data.items.length === 0 && <p>Chưa có truyện nào.</p>}
    </aside>
  );
}
