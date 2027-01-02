"use client";

import { useEffect } from "react";
import type { components } from "../../lib/api/schema";

export type Read = components["schemas"]["ReadRequest"];

const TICK_MS = 1_000;
const MS_PER_WORD = 30;
const READ_PCT = 80;
const VIETNAM_OFFSET_MS = 7 * 3_600_000;

/** How far the bottom of the window is down the page. A page without layout has no position. */
export function scrollPosition(): number {
  const height = document.documentElement.scrollHeight;
  // Some browsers scroll past the end for a moment, and the API refuses more than 100.
  return height > 0 ? Math.min(100, ((window.scrollY + window.innerHeight) * 100) / height) : 0;
}

/**
 * True once per chapter and Vietnam day. False also when storage is blocked: such a browser
 * drops the device cookie too, so every reload would count as a new reader.
 */
export function claimToday(chapterId: string, kind = "vc_read"): boolean {
  const day = new Date(Date.now() + VIETNAM_OFFSET_MS).toISOString().slice(0, 10);
  const key = `${kind}:${chapterId}:${day}`;
  try {
    if (localStorage.getItem(key) !== null) return false;
    localStorage.setItem(key, "1");
    return true;
  } catch {
    return false;
  }
}

/**
 * A signal that survives leaving the page. Fails silently: the reader can do nothing about it.
 * Without `browserApi`, which would bring all error texts into the first load of every chapter.
 */
export async function sendSignal(path: "reads" | "presence", message: object): Promise<void> {
  const url = `/api/v1/${path}`;
  const body = JSON.stringify(message);
  try {
    if (navigator.sendBeacon(url, new Blob([body], { type: "text/plain;charset=UTF-8" }))) return;
  } catch {
    // sendBeacon is missing or blocked: fetch may still work.
  }
  try {
    await fetch(url, {
      method: "POST",
      keepalive: true,
      headers: { "content-type": "application/json" },
      body,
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
        const read: Read = { chapterId, ms: Math.floor(visibleMs), scrollPct: Math.floor(highest) };
        void sendSignal("reads", read);
      }
    }

    function stop() {
      clearInterval(timer);
      window.removeEventListener("scroll", update);
      window.removeEventListener("pagehide", update);
      document.removeEventListener("visibilitychange", update);
    }

    const timer = setInterval(update, TICK_MS);
    window.addEventListener("scroll", update);
    window.addEventListener("pagehide", update);
    document.addEventListener("visibilitychange", update);
    return stop;
  }, [chapterId, wordCount]);

  return null;
}
