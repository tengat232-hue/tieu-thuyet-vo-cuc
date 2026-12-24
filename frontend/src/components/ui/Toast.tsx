"use client";

import { useEffect, useState } from "react";

type Toast = {
  text: string;
  tone?: "neutral" | "danger";
  action?: { label: string; run: () => void };
};

let show: ((toast: Toast) => void) | undefined;

/** Shows one message; a new one replaces the old one. Needs one `Toaster` on the page. */
export function showToast(toast: Toast): void {
  show?.(toast);
}

export function Toaster() {
  const [toast, setToast] = useState<Toast | null>(null);
  const [held, setHeld] = useState(false);
  useEffect(() => {
    show = setToast;
    return () => {
      show = undefined;
    };
  }, []);
  useEffect(() => {
    if (!toast || held) return;
    const timer = setTimeout(() => setToast(null), toast.action ? 8000 : 4000);
    return () => clearTimeout(timer);
  }, [toast, held]);
  return (
    <div
      onMouseEnter={() => setHeld(true)}
      onMouseLeave={() => setHeld(false)}
      onFocus={() => setHeld(true)}
      onBlur={() => setHeld(false)}
      className="fixed bottom-20 left-4 z-50 max-w-[calc(100vw-2rem)] lg:bottom-4"
    >
      <div role="status">{toast && toast.tone !== "danger" && <Message toast={toast} close={() => setToast(null)} />}</div>
      <div role="alert">{toast?.tone === "danger" && <Message toast={toast} close={() => setToast(null)} />}</div>
    </div>
  );
}

function Message({ toast, close }: { toast: Toast; close: () => void }) {
  return (
    <div className="flex items-center gap-4 rounded-[10px] bg-inverse px-4 py-1 text-on-inverse">
      <p className="py-2">{toast.text}</p>
      {toast.action && (
        <button
          type="button"
          onClick={() => {
            toast.action?.run();
            close();
          }}
          className="min-h-11 min-w-11 font-semibold underline"
        >
          {toast.action.label}
        </button>
      )}
    </div>
  );
}
