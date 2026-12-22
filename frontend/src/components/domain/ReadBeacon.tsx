"use client";

import { useEffect } from "react";
import { browserApi } from "../../lib/api/browser";

const DAY_OFFSET_MS = 7 * 3_600_000; // Vietnam, no daylight saving

function send(body: { chapterId: string; ms: number; scrollPct: number }): void {
  try {
    if (browserApi.beacon("/reads", body)) return;
  } catch {
    // fall through to fetch
  }
  fetch("/api/v1/reads", {
    method: "POST",
    keepalive: true,
    credentials: "same-origin",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(body),
  }).catch(() => {});
}

/** Reports one read per chapter and Vietnam day (ADR-011, 04-READER §4). */
export function ReadBeacon({ chapterId, wordCount }: { chapterId: string; wordCount: number }) {
  useEffect(() => {
    let visibleMs = 0;
    let since = document.hidden ? null : Date.now();
    let top = 0;
    let done = false;
    const elapsed = () => visibleMs + (since === null ? 0 : Date.now() - since);

    const check = () => {
      if (done) return;
      const page = document.documentElement.scrollHeight;
      if (page > 0) top = Math.max(top, Math.min(100, ((window.scrollY + window.innerHeight) / page) * 100));
      const ms = elapsed();
      if (top < 80 && ms < 30 * wordCount) return;
      done = true;
      try {
        const key = `vc_read:${chapterId}:${new Date(Date.now() + DAY_OFFSET_MS).toISOString().slice(0, 10)}`;
        if (localStorage.getItem(key) !== null) return;
        localStorage.setItem(key, "1");
      } catch {
        return;
      }
      send({ chapterId, ms, scrollPct: Math.floor(top) });
    };
    const visibility = () => {
      if (document.hidden) {
        visibleMs = elapsed();
        since = null;
      } else {
        since ??= Date.now();
      }
    };

    const timer = setInterval(() => {
      if (!document.hidden) check();
    }, 1000);
    const onScroll = () => {
      if (!document.hidden) check();
    };
    document.addEventListener("visibilitychange", visibility);
    window.addEventListener("scroll", onScroll, { passive: true });
    window.addEventListener("pagehide", onScroll);
    return () => {
      clearInterval(timer);
      document.removeEventListener("visibilitychange", visibility);
      window.removeEventListener("scroll", onScroll);
      window.removeEventListener("pagehide", onScroll);
    };
  }, [chapterId, wordCount]);
  return null;
}
