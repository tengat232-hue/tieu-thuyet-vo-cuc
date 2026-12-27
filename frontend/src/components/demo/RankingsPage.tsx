"use client";

import Image from "next/image";
import Link from "next/link";
import { useEffect, useState } from "react";
import { getRankings, type Ranking } from "../../lib/api/community";
import { getCatalog, type CatalogStory } from "../../lib/api/studio";
import { formatRating } from "../../lib/format";
import { Cover } from "../domain/CoverArt";

type Period = "day" | "week" | "all";
const TABS: [Period, string][] = [
  ["day", "Hôm nay"],
  ["week", "Tuần này"],
  ["all", "Mọi lúc"],
];

/** Owner-approved rankings: top 3 on the infinity loop (leader at the
 * crossing), real reads from the API, no invented movement arrows. */
export function RankingsPage() {
  const [period, setPeriod] = useState<Period>("week");
  const [data, setData] = useState<Ranking | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [catalog, setCatalog] = useState<Map<string, CatalogStory>>(new Map());

  useEffect(() => {
    void getCatalog(null, 1).then((r) => {
      if (r.ok) setCatalog(new Map(r.data.items.map((s) => [s.slug, s])));
    });
  }, []);

  useEffect(() => {
    let alive = true;
    void getRankings(period).then((r) => {
      if (!alive) return;
      if (r.ok) setData(r.data);
      else setError(r.error.message);
    });
    return () => { alive = false; };
  }, [period]);

  const items = data?.items ?? [];
  const view = (slug: string, title: string, author: string) => {
    const c = catalog.get(slug);
    return { slug, title, author, genre: c?.genre ?? null, coverUrl: c?.coverUrl ?? null };
  };
  const podium = (index: number, cls: string) => {
    const s = items[index];
    if (!s) return null;
    return (
      <Link key={s.slug} className={`sr-podium ${cls}`} href={`/truyen/${s.slug}`}>
        <span className="sr-sealwrap">
          <Cover story={view(s.slug, s.title, s.author)} />
          <span className="sr-seal">{index + 1}</span>
        </span>
        <h3>{s.title}</h3>
        <span className="sr-pauthor">{s.author}</span>
        <span className="sr-preads">{s.reads.toLocaleString("vi-VN")} <small>lượt đọc</small></span>
      </Link>
    );
  };

  return (
    <div className="wrap sr-rankpage">
      <section className="sr-rankhero">
        <Image className="sr-logo" src="/logo.png" alt="" width={68} height={68} priority />
        <h1>Vòng xoay <em>dẫn đầu</em></h1>
        <p>Những cuốn được đọc nhiều nhất, xếp theo lượt đọc thật. Truyện dẫn đầu ngồi ở điểm giao của vòng vô cực.</p>
        <div className="sr-period" role="tablist" aria-label="Khoảng thời gian xếp hạng">
          {TABS.map(([value, label]) => (
            <button key={value} type="button" role="tab" aria-selected={period === value}
              className={period === value ? "on" : undefined}
              onClick={() => { setError(null); setPeriod(value); }}>{label}</button>
          ))}
        </div>
      </section>

      {error && <p className="sr-meta" role="status"><b>{error}</b></p>}
      {!error && data && items.length === 0 && (
        <section className="sr-empty"><h3>Chưa có lượt đọc nào</h3>
          <p>Đọc một chương bất kỳ, bảng xếp hạng sẽ bắt đầu chuyển động.</p></section>
      )}

      {items.length > 0 && (
        <>
          <section className="sr-orbit" aria-label="Ba truyện dẫn đầu">
            <svg className="sr-orbit-svg" viewBox="0 0 900 360" preserveAspectRatio="none" aria-hidden="true">
              <defs>
                <linearGradient id="srOrbitGrad" x1="0" y1="0" x2="1" y2="0">
                  <stop offset="0" stopColor="#B98A2E" /><stop offset=".5" stopColor="#0B5A68" />
                  <stop offset="1" stopColor="#B98A2E" />
                </linearGradient>
              </defs>
              <path className="loop" d="M450 180 C450 70 320 15 215 55 C95 100 95 260 215 305 C320 345 450 290 450 180 C450 70 580 15 685 55 C805 100 805 260 685 305 C580 345 450 290 450 180 Z" />
              <path className="flow" d="M450 180 C450 70 320 15 215 55 C95 100 95 260 215 305 C320 345 450 290 450 180 C450 70 580 15 685 55 C805 100 805 260 685 305 C580 345 450 290 450 180 Z" />
            </svg>
            {podium(0, "leader")}
            {podium(1, "second")}
            {podium(2, "third")}
          </section>

          <section className="sr-ranklist" aria-label="Các hạng tiếp theo">
            {items.slice(3).map((s, i) => {
              const c = catalog.get(s.slug);
              return (
                <Link key={s.slug} className="sr-rrow" href={`/truyen/${s.slug}`}
                  style={{ animationDelay: `${i * 40}ms` }}>
                  <span className="sr-rno">{i + 4}</span>
                  <Cover story={view(s.slug, s.title, s.author)} />
                  <span className="sr-rmain">
                    <h3>{s.title}</h3>
                    <span className="sr-rsub">
                      <span>{s.author}</span>
                      {c?.genre && <span>{c.genre}</span>}
                      {c && <span>{c.publishedChapterCount} chương</span>}
                    </span>
                  </span>
                  <span className="sr-rnums">
                    <span className="sr-rreads">{s.reads.toLocaleString("vi-VN")}<small>lượt đọc</small></span>
                    <span className="sr-rrate">★ {formatRating(s.ratingAverage)}</span>
                  </span>
                </Link>
              );
            })}
          </section>
          <p className="sr-rankfoot">Xếp hạng tính theo lượt đọc thật trong khoảng đã chọn.</p>
        </>
      )}
    </div>
  );
}
