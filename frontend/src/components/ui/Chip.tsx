"use client";

import type { ReactNode } from "react";

export type ChipProps = {
  children: ReactNode;
  tone?: "neutral" | "success" | "danger";
  selected?: boolean;
  onToggle?: (selected: boolean) => void;
};

/** A status label, or a filter toggle when `onToggle` is given. */
export function Chip({ children, tone = "neutral", selected = false, onToggle }: ChipProps) {
  const className = `ui-chip${tone !== "neutral" ? ` ui-chip-${tone}` : ""}`;
  if (!onToggle) return <span className={className}>{children}</span>;
  return (
    <button type="button" className={className} aria-pressed={selected} onClick={() => onToggle(!selected)}>
      {selected ? <span aria-hidden="true">✓</span> : null}
      {children}
    </button>
  );
}
