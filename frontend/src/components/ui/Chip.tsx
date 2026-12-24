"use client";

import type { ReactNode } from "react";

const TONES = { neutral: "text-text", success: "text-success", danger: "text-danger" };

type Props = {
  children: ReactNode;
  tone?: keyof typeof TONES;
  selected?: boolean;
  onToggle?: (selected: boolean) => void;
};

export function Chip({ children, tone = "neutral", selected = false, onToggle }: Props) {
  const look = `inline-flex h-8 items-center rounded-md border border-line-input px-3 text-sm ${selected ? "bg-subtle text-link" : `bg-surface ${TONES[tone]}`}`;
  if (!onToggle) return <span className={look}>{children}</span>;
  return (
    <button
      type="button"
      aria-pressed={selected}
      onClick={() => onToggle(!selected)}
      className="inline-flex min-h-11 min-w-11 items-center"
    >
      <span className={look}>
        {selected && <span aria-hidden="true">✓&nbsp;</span>}
        {children}
      </span>
    </button>
  );
}
