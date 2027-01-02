"use client";

import { useSyncExternalStore } from "react";

const CHANGED = "vocuc:hint";

/** The cookie that says "somebody is logged in here". It proves nothing; only the API knows. */
export function hasHint(): boolean {
  return /(?:^|; )vc_li=1(?:;|$)/.test(document.cookie);
}

export function clearHint(): void {
  document.cookie = "vc_li=; Max-Age=0; Path=/";
  window.dispatchEvent(new Event(CHANGED));
}

/** Calls back whenever the hint may have changed: here, in another tab, or after "Back". */
export function watchHint(look: () => void): () => void {
  const seen = () => {
    if (document.visibilityState === "visible") look();
  };
  document.addEventListener("visibilitychange", seen);
  window.addEventListener("pageshow", look);
  window.addEventListener(CHANGED, look);
  return () => {
    document.removeEventListener("visibilitychange", seen);
    window.removeEventListener("pageshow", look);
    window.removeEventListener(CHANGED, look);
  };
}

/** Undefined on the server and in the first render: the HTML is the same for everybody. */
export function useHint(): boolean | undefined {
  return useSyncExternalStore<boolean | undefined>(watchHint, hasHint, () => undefined);
}
