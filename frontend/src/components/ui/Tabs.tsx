"use client";

import { useRef, type KeyboardEvent, type ReactNode } from "react";

export type TabsProps = {
  label: string;
  tabs: { id: string; label: string; content: ReactNode }[];
  active: string;
  onChange: (id: string) => void;
};

/** One Tab stop; arrow keys, Home and End select, arrows wrap at the ends. */
export function Tabs({ label, tabs, active, onChange }: TabsProps) {
  const buttons = useRef<(HTMLButtonElement | null)[]>([]);
  const current = tabs.find((tab) => tab.id === active) ?? tabs[0];

  const select = (index: number) => {
    const next = tabs[(index + tabs.length) % tabs.length];
    onChange(next.id);
    buttons.current[(index + tabs.length) % tabs.length]?.focus();
  };

  const keyDown = (event: KeyboardEvent, index: number) => {
    if (event.key === "ArrowRight") select(index + 1);
    else if (event.key === "ArrowLeft") select(index - 1);
    else if (event.key === "Home") select(0);
    else if (event.key === "End") select(tabs.length - 1);
    else return;
    event.preventDefault();
  };

  return (
    <div>
      <div className="ui-tabs" role="tablist" aria-label={label}>
        {tabs.map((tab, index) => (
          <button
            key={tab.id}
            ref={(element) => {
              buttons.current[index] = element;
            }}
            type="button"
            role="tab"
            id={`tab-${tab.id}`}
            aria-selected={tab.id === current?.id}
            aria-controls={`tabpanel-${tab.id}`}
            tabIndex={tab.id === current?.id ? 0 : -1}
            className="ui-tab"
            onClick={() => onChange(tab.id)}
            onKeyDown={(event) => keyDown(event, index)}
          >
            {tab.label}
          </button>
        ))}
      </div>
      {current ? (
        <div
          role="tabpanel"
          id={`tabpanel-${current.id}`}
          aria-labelledby={`tab-${current.id}`}
          className="ui-tabpanel"
        >
          {current.content}
        </div>
      ) : null}
    </div>
  );
}
