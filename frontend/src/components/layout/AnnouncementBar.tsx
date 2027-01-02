"use client";

import { useSyncExternalStore } from "react";

const KEY = "vocuc:banner";
const CHANGED = "vocuc:banner";

function watch(look: () => void) {
  window.addEventListener(CHANGED, look);
  return () => window.removeEventListener(CHANGED, look);
}

/** Lies over the page, so nothing moves when it is left out. */
export function AnnouncementBar({ text, link, endsAt }: { text: string; link: string | null; endsAt: string }) {
  const id = JSON.stringify([text, link, endsAt]);
  const gone = useSyncExternalStore(
    watch,
    () => Date.parse(endsAt) <= Date.now() || localStorage.getItem(KEY) === id,
    () => false,
  );
  if (gone) return null;
  return (
    <section
      aria-label="Thông báo chung"
      className="fixed inset-x-0 bottom-16 z-20 flex items-center gap-3 bg-inverse px-4 py-2 text-on-inverse sm:bottom-0"
    >
      <p dir="auto" className="min-w-0 flex-1 wrap-anywhere">
        {text}
      </p>
      {link ? (
        <a href={link} className="inline-flex min-h-11 items-center underline">
          Xem thêm
        </a>
      ) : null}
      <button
        type="button"
        className="size-11"
        aria-label="Đóng thông báo"
        onClick={() => {
          localStorage.setItem(KEY, id);
          window.dispatchEvent(new Event(CHANGED));
        }}
      >
        ×
      </button>
    </section>
  );
}
