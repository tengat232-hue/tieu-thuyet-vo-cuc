"use client";

import { lazy, Suspense, useEffect, useState } from "react";
import { moveBars } from "./bars";
import { keyTurn, swipeTurn, tapAction, type Turn } from "./gestures";

const ChapterSheet = lazy(() => import("./ChapterSheet"));

type Connection = { saveData?: boolean; effectiveType?: string };

/** One request in advance, as the browser does it best. */
function fetchAhead(href: string) {
  const line = (navigator as Navigator & { connection?: Connection }).connection;
  if (line?.saveData || line?.effectiveType?.endsWith("2g")) return;
  const link = document.createElement("link");
  if (link.relList.supports("prefetch")) {
    link.rel = "prefetch";
    link.href = href;
    document.head.append(link);
  } else {
    fetch(href).catch(() => {});
  }
}

const textSelected = () => getSelection()?.isCollapsed === false;

/** Listeners of the bars, which are plain HTML (`ReaderBars`). Draws only the list, once it is opened. */
export function ReaderControls({
  storyPath,
  number,
  toPrev,
  toNext,
}: {
  storyPath: string;
  number: number;
  toPrev: string | null;
  toNext: string | null;
}) {
  const [list, setList] = useState<"never" | "open" | "closed">("never");

  useEffect(() => {
    const stop = new AbortController();
    const on = (target: EventTarget, type: string, run: (event: Event) => void) =>
      target.addEventListener(type, run, { passive: true, signal: stop.signal });

    let turned = false;
    const turn = (to: Turn | null) => {
      const href = to === "next" ? toNext : to === "prev" ? toPrev : null;
      if (!href || turned) return;
      turned = true;
      location.assign(href);
    };
    on(window, "pageshow", () => {
      turned = false;
    });

    let bars = { shown: true, sum: 0 };
    const show = (state: typeof bars) => {
      if (state.shown !== bars.shown) document.documentElement.toggleAttribute("data-reader-bars-hidden", !state.shown);
      bars = state;
    };
    let y = scrollY;
    let ahead = false;
    const article = document.querySelector("article");
    const progress = document.querySelector<HTMLElement>(".reader-progress");
    const measure = () => {
      if (!article) return;
      const { top, height } = article.getBoundingClientRect();
      const part = Math.min(1, Math.max(0, (innerHeight - top) / height));
      progress?.setAttribute("aria-valuenow", String(Math.floor(part * 100)));
      progress?.style.setProperty("--part", String(part));
      if (part >= 0.7 && toNext && !ahead) {
        ahead = true;
        fetchAhead(toNext);
      }
    };
    on(window, "scroll", () => {
      show(moveBars(bars, scrollY - y));
      y = scrollY;
      measure();
    });
    measure();

    let start: { x: number; y: number; time: number; touches: number } | null = null;
    on(document, "touchstart", (event) => {
      const { touches, timeStamp } = event as TouchEvent;
      if (start) start.touches = Math.max(start.touches, touches.length);
      else if (!document.querySelector("dialog[open]")) {
        start = { x: touches[0].clientX, y: touches[0].clientY, time: timeStamp, touches: touches.length };
      }
    });
    on(document, "touchcancel", () => {
      start = null;
    });
    on(document, "touchend", (event) => {
      const { touches, changedTouches, timeStamp } = event as TouchEvent;
      if (!start || touches.length > 0) return;
      const from = start;
      start = null;
      const { clientX, clientY } = changedTouches[0];
      turn(
        swipeTurn({
          startX: from.x,
          width: innerWidth,
          dx: clientX - from.x,
          dy: clientY - from.y,
          ms: timeStamp - from.time,
          touches: from.touches,
          selected: textSelected(),
        }),
      );
    });
    document.addEventListener("click", (event) => {
      const { target, clientX, pointerType, ctrlKey, metaKey, shiftKey } = event as PointerEvent;
      if (target instanceof Element && target.closest("[data-reader-list]") && !ctrlKey && !metaKey && !shiftKey) {
        event.preventDefault();
        setList("open");
        return;
      }
      if (pointerType === "mouse" || event.defaultPrevented || textSelected()) return;
      if (target instanceof Element && target.closest("a,button,input,label,dialog,.ui-toast")) return;
      const edgeTap = document.documentElement.hasAttribute("data-reader-edge-tap");
      const action = tapAction({ x: clientX, width: innerWidth, edgeTap });
      if (action === "bars") show({ shown: !bars.shown, sum: 0 });
      else turn(action);
    }, { signal: stop.signal });
    on(window, "keydown", (event) => turn(keyTurn(event as KeyboardEvent)));
    return () => stop.abort();
  }, [toPrev, toNext]);

  if (list === "never") return null;
  return (
    <Suspense fallback={null}>
      <ChapterSheet open={list === "open"} onClose={() => setList("closed")} storyPath={storyPath} current={number} />
    </Suspense>
  );
}
