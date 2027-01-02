"use client";

import { useEffect } from "react";
import { sendSignal } from "../../components/domain/ReadBeacon";

const EVERY_MS = 60_000;

/** "Somebody is reading": once a minute while the chapter is seen. Renders nothing. */
export function Presence() {
  useEffect(() => {
    let last = -Infinity;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const beat = () => {
      clearTimeout(timer);
      if (document.visibilityState !== "visible") return;
      const now = performance.now();
      if (now - last >= EVERY_MS) {
        last = now;
        void sendSignal("presence", {});
      }
      timer = setTimeout(beat, last + EVERY_MS - now);
    };
    beat();
    document.addEventListener("visibilitychange", beat);
    return () => {
      clearTimeout(timer);
      document.removeEventListener("visibilitychange", beat);
    };
  }, []);

  return null;
}
