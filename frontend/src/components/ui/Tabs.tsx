"use client";

import { useId, useRef, type KeyboardEvent, type ReactNode } from "react";

type Props = {
  label: string;
  tabs: { id: string; label: string; content: ReactNode }[];
  active: string;
  onChange: (id: string) => void;
};

export function Tabs({ label, tabs, active, onChange }: Props) {
  const base = useId();
  const list = useRef<HTMLDivElement>(null);
  const at = tabs.findIndex((tab) => tab.id === active);

  function onKeyDown(event: KeyboardEvent) {
    const next = { ArrowRight: at + 1, ArrowLeft: at - 1, Home: 0, End: tabs.length - 1 }[event.key];
    if (next === undefined) return;
    event.preventDefault();
    const index = (next + tabs.length) % tabs.length;
    onChange(tabs[index].id);
    list.current?.querySelectorAll<HTMLElement>("[role=tab]")[index].focus();
  }

  return (
    <div>
      <div ref={list} role="tablist" aria-label={label} onKeyDown={onKeyDown} className="flex border-b border-line">
        {tabs.map((tab) => (
          <button
            key={tab.id}
            type="button"
            role="tab"
            id={`${base}-${tab.id}`}
            aria-selected={tab.id === active}
            aria-controls={tab.id === active ? `${base}-panel` : undefined}
            tabIndex={tab.id === active ? 0 : -1}
            onClick={() => onChange(tab.id)}
            className={`min-h-11 min-w-11 border-b-2 px-3 text-sm font-semibold ${tab.id === active ? "border-action text-link" : "border-transparent text-text-2"}`}
          >
            {tab.label}
          </button>
        ))}
      </div>
      <div role="tabpanel" id={`${base}-panel`} aria-labelledby={`${base}-${active}`} tabIndex={0}>
        {tabs[at]?.content}
      </div>
    </div>
  );
}
