"use client";

import { useState } from "react";
import type { components } from "../../lib/api/schema";

type Props = {
  id: string;
  title: string;
  cover: components["schemas"]["CoverDto"] | null;
  sizes: string;
  priority?: boolean;
};

const PAPERS = ["#e6efee", "#eadfc4", "#f3efe6", "#dfe7d8", "#eee0dc", "#e3e1ee"];

/** FNV-1a, 32 bits: the same paper for an id, everywhere and always. */
function patternOf(id: string): number {
  let hash = 0x811c9dc5;
  for (let i = 0; i < id.length; i++) hash = Math.imul(hash ^ id.charCodeAt(i), 0x01000193) >>> 0;
  return hash % PAPERS.length;
}

export function Cover({ id, title, cover, sizes, priority = false }: Props) {
  const [failed, setFailed] = useState(false);
  const [random] = useState(() => Math.floor(Math.random() * 6));
  if (!cover || failed) {
    const pattern = (patternOf(id) + random) % PAPERS.length;
    return (
      <div
        data-pattern={pattern}
        aria-hidden="true"
        className="flex aspect-[2/3] w-full items-center justify-center overflow-hidden p-2 text-center text-ink"
        style={{ backgroundColor: PAPERS[pattern] }}
      >
        <span dir="auto" className="min-w-0 wrap-anywhere">
          {title}
        </span>
      </div>
    );
  }
  const phone = `${cover.s} 160w, ${cover.m} 320w, ${cover.l} 640w`;
  return (
    <div
      className="relative aspect-[2/3] w-full overflow-hidden"
      style={{ backgroundColor: cover.color }}
    >
      <picture>
        <source media="(min-width: 640px)" srcSet={phone} sizes={sizes} />
        <img
          // The error may have come before React listened.
          ref={(img) => {
            if (img?.complete && img.naturalWidth === 0) setFailed(true);
          }}
          onError={() => setFailed(true)}
          loading={priority ? "eager" : "lazy"}
          decoding="async"
          sizes={sizes}
          srcSet={phone}
          src={cover.m}
          alt=""
          className="absolute inset-0 size-full object-cover"
        />
      </picture>
    </div>
  );
}
