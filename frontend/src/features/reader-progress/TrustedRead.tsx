"use client";

import { useEffect } from "react";
import { claimToday, scrollPosition, sendSignal, type Read } from "../../components/domain/ReadBeacon";

const IDLE_MS = 60_000;
const LEAST_MS = 20_000;
/** 1,500 words a minute. */
const MS_PER_WORD = 40;
const SIGNS = ["scroll", "touchstart", "keydown"];

/** The strict rule of ALGORITHMS-R1 §8: 80% seen and long enough really there. Renders nothing. */
export function TrustedRead({ chapterId, wordCount }: { chapterId: string; wordCount: number }) {
  useEffect(() => {
    const isVisible = () => document.visibilityState === "visible";
    const needed = Math.max(LEAST_MS, wordCount * MS_PER_WORD);
    let since = performance.now();
    let lastSign = since;
    let visible = isVisible();
    let activeMs = 0;
    let highest = 0;

    const update = () => {
      const now = performance.now();
      const wasVisible = visible;
      const from = since;
      visible = isVisible();
      since = now;
      if (!wasVisible) return;
      activeMs += Math.max(0, Math.min(now, lastSign + IDLE_MS) - from);
      highest = Math.max(highest, scrollPosition());
      if (highest < 80 || activeMs < needed) return;
      stop();
      if (!claimToday(chapterId, "vc_read_trusted")) return;
      const read: Read = { chapterId, ms: Math.floor(activeMs), scrollPct: Math.floor(highest) };
      void sendSignal("reads", read);
    };
    const sign = () => {
      update();
      lastSign = performance.now();
    };
    const timer = setInterval(update, 1_000);
    const stop = () => {
      clearInterval(timer);
      for (const type of SIGNS) window.removeEventListener(type, sign);
      window.removeEventListener("pagehide", update);
      document.removeEventListener("visibilitychange", update);
    };
    for (const type of SIGNS) window.addEventListener(type, sign, { passive: true });
    window.addEventListener("pagehide", update);
    document.addEventListener("visibilitychange", update);
    return stop;
  }, [chapterId, wordCount]);

  return null;
}
