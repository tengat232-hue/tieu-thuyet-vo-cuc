"use client";

import { useEffect } from "react";
import { browserApi } from "../../lib/api/browser";
import type { components } from "../../lib/api/schema";

const TICK_MS = 1_000;
const MS_PER_WORD = 30;
const READ_PCT = 80;
const VIETNAM_OFFSET_MS = 7 * 3_600_000;

/** How far the bottom of the window is down the page. A page without layout has no position. */
function scrollPosition(): number {
  const height = document.documentElement.scrollHeight;
  // Some browsers scroll past the end for a moment, and the API refuses more than 100.
  return height > 0 ? Math.min(100, ((window.scrollY + window.innerHeight) * 100) / height) : 0;
}

/**
 * True once per chapter and Vietnam day. False also when storage is blocked: such a browser
 * drops the device cookie too, so every reload would count as a new reader.
 */
function claimToday(chapterId: string): boolean {
  const day = new Date(Date.now() + VIETNAM_OFFSET_MS).toISOString().slice(0, 10);
  const key = `vc_read:${chapterId}:${day}`;
  try {
    if (localStorage.getItem(key) !== null) return false;
    localStorage.setItem(key, "1");
    return true;
  } catch {
    return false;
  }
}

/** Fails silently: the reader can do nothing about a lost read. */
async function send(read: components["schemas"]["ReadRequest"]): Promise<void> {
  try {
    if (browserApi.beacon("/reads", read)) return;
  } catch {
    // sendBeacon is missing or blocked: fetch may still work.
  }
  try {
    await fetch("/api/v1/reads", {
      method: "POST",
      keepalive: true,
      headers: { "content-type": "application/json" },
      body: JSON.stringify(read),
    });
  } catch {
    // Offline or blocked.
  }
}

/**
 * Reports that the chapter was read: 80% scrolled, or 30 s per 1,000 words with the tab visible
 * (04-READER §4). At most one beacon for each page view. Renders nothing.
 */
export function ReadBeacon({ chapterId, wordCount }: { chapterId: string; wordCount: number }) {
  useEffect(() => {
    const isVisible = () => document.visibilityState === "visible";
    let visible = isVisible();
    let since = performance.now();
    let visibleMs = 0;
    let highest = 0;

    function update() {
      const now = performance.now();
      const elapsed = now - since;
      const wasVisible = visible;
      since = now;
      visible = isVisible();
      if (!wasVisible) return;
      visibleMs += elapsed;
      highest = Math.max(highest, scrollPosition());
      if (highest < READ_PCT && visibleMs < wordCount * MS_PER_WORD) return;
      stop();
      if (claimToday(chapterId)) {
        void send({ chapterId, ms: Math.floor(visibleMs), scrollPct: Math.floor(highest) });
      }
    }

    function stop() {
      clearInterval(timer);
      window.removeEventListener("scroll", update);
      window.removeEventListener("pagehide", update);
      document.removeEventListener("visibilitychange", update);
    }

    const timer = setInterval(update, TICK_MS);
    window.addEventListener("scroll", update, { passive: true });
    window.addEventListener("pagehide", update);
    document.addEventListener("visibilitychange", update);
    return stop;
  }, [chapterId, wordCount]);

  return null;
}
