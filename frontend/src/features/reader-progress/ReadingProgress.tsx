"use client";

import { lazy, Suspense, useEffect, useState } from "react";
import { hasHint } from "../../lib/auth/hint";
import { findPlace } from "./place";
import { readRecord, writeRecord } from "./record";
import type { Sync } from "./sync";

const ContinueMessage = lazy(() => import("./ContinueMessage"));

/** The reading line: as far under the top of the window as the top bar is high. */
const LINE = 56;
const REST_MS = 1_000;
const OPEN_MS = 10_000;

/** Remembers the place, goes back to it, and keeps it when the text changes its size. */
export function ReadingProgress({
  storyId,
  slug,
  title,
  chapterNumber,
}: {
  storyId: string;
  slug: string;
  title: string;
  chapterNumber: number;
}) {
  const [wentBack, setWentBack] = useState(false);

  useEffect(() => {
    const places = [...document.querySelectorAll<HTMLElement>("p[data-pid]")];
    if (places.length === 0) return;
    const stop = new AbortController();
    const { signal } = stop;
    const openedAt = Date.now();
    const topOf = (index: number) => places[index].getBoundingClientRect().top;

    let bottoms: number[] = [];
    const measure = () => {
      bottoms = places.map((place) => place.getBoundingClientRect().bottom + scrollY);
    };
    /** The place on the screen, to hold it there. */
    let anchor = { index: 0, top: 0 };
    const look = () => {
      const index = findPlace(bottoms, scrollY + LINE);
      anchor = { index, top: topOf(index) };
    };
    /** Where our own scrolling ended: its event says nothing about the reader. */
    let ownY = scrollY;
    const scrollOwn = (by: number) => {
      scrollBy({ top: by, behavior: "instant" });
      ownY = scrollY;
    };
    const hold = () => {
      const by = topOf(anchor.index) - anchor.top;
      if (Math.abs(by) > 0.5) scrollOwn(by);
      measure();
    };
    measure();
    look();

    let moved = scrollY > 0;
    let sync: Sync | undefined;
    let unsaved: { index: number; at: number } | null = null;
    let rest: ReturnType<typeof setTimeout> | undefined;
    const store = () => {
      clearTimeout(rest);
      if (!unsaved) return;
      const { index, at } = unsaved;
      unsaved = null;
      const paragraphId = places[index].dataset.pid ?? "";
      const known = readRecord(storyId);
      // Another tab may have read on since.
      if (known && Date.parse(known.at) > at) return;
      if (known?.chapterNumber === chapterNumber && known.paragraphId === paragraphId) return;
      writeRecord({
        storyId, slug, title, chapterNumber, paragraphId, index, at: new Date(at).toISOString(), saved: false,
      });
      sync?.send();
    };

    window.addEventListener(
      "scroll",
      () => {
        if (Math.abs(scrollY - ownY) < 1) return;
        ownY = NaN;
        moved = true;
        const before = anchor.index;
        look();
        if (!unsaved || before !== anchor.index) unsaved = { index: anchor.index, at: Date.now() };
        clearTimeout(rest);
        rest = setTimeout(store, REST_MS);
      },
      { passive: true, signal },
    );
    window.addEventListener("resize", hold, { signal });
    window.addEventListener("vc:reader-settings", hold, { signal });
    const observer = new ResizeObserver(hold); // letters that arrive late
    observer.observe(places[0].parentElement ?? places[0]);

    const goTo = (index: number) => {
      if (index <= 0) return;
      scrollOwn(topOf(index) - LINE);
      look();
      queueMicrotask(() => setWentBack(true));
    };
    const indexOf = (paragraphId: string) => places.findIndex((place) => place.dataset.pid === paragraphId);
    const canGo = () => !moved && !location.hash;

    history.scrollRestoration = "manual";
    const known = readRecord(storyId);
    if (known?.chapterNumber === chapterNumber && canGo()) {
      const index = indexOf(known.paragraphId);
      goTo(index >= 0 ? index : Math.min(known.index, places.length - 1));
    }

    let opening: ReturnType<typeof setTimeout> | undefined;
    const stay = () => {
      clearTimeout(opening);
      if (moved || document.visibilityState !== "visible") return;
      opening = setTimeout(() => {
        if (moved || readRecord(storyId)?.chapterNumber === chapterNumber) return;
        unsaved = { index: anchor.index, at: openedAt };
        store();
      }, OPEN_MS);
    };
    stay();

    const leave = () => {
      store();
      sync?.send(true);
    };
    window.addEventListener("pagehide", leave, { signal });
    document.addEventListener(
      "visibilitychange",
      () => {
        if (document.visibilityState === "hidden") leave();
        stay();
      },
      { signal },
    );

    if (hasHint()) {
      void import("./sync").then(({ startSync }) => {
        if (signal.aborted) return;
        sync = startSync(storyId, chapterNumber, (paragraphId) => {
          const index = indexOf(paragraphId);
          if (!canGo() || index < 0) return;
          writeRecord({
            storyId, slug, title, chapterNumber, paragraphId, index, at: new Date().toISOString(), saved: true,
          });
          goTo(index);
        });
      }, () => {});
    }

    return () => {
      stop.abort();
      observer.disconnect();
      clearTimeout(rest);
      clearTimeout(opening);
      sync?.stop();
    };
  }, [storyId, slug, title, chapterNumber]);

  return wentBack ? (
    <Suspense fallback={null}>
      <ContinueMessage />
    </Suspense>
  ) : null;
}
