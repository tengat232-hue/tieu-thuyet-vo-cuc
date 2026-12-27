"use client";

import { useCallback, useEffect, useRef, useState } from "react";

export type ToastOptions = {
  text: string;
  tone?: "neutral" | "danger";
  action?: { label: string; run: () => void };
};

type ToastState = ToastOptions & { id: number };

let listener: ((toast: ToastState) => void) | null = null;
let nextId = 1;

/** Shows a message; a new message replaces the old one. */
export function showToast(options: ToastOptions): void {
  listener?.({ ...options, id: nextId++ });
}

/** Mount once. `role="status"`, errors `role="alert"`; pauses on hover/focus. */
export function Toaster() {
  const [toast, setToast] = useState<ToastState | null>(null);
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);

  useEffect(() => {
    listener = setToast;
    return () => {
      if (listener === setToast) listener = null;
    };
  }, []);

  const dismiss = useCallback(() => setToast(null), []);
  const arm = useCallback(
    (current: ToastState) => {
      if (timer.current) clearTimeout(timer.current);
      timer.current = setTimeout(dismiss, current.action ? 8000 : 4000);
    },
    [dismiss],
  );

  useEffect(() => {
    if (!toast) return;
    arm(toast);
    return () => {
      if (timer.current) clearTimeout(timer.current);
    };
  }, [toast, arm]);

  if (!toast) return null;
  return (
    <div
      key={toast.id}
      className={`ui-toast${toast.tone === "danger" ? " ui-toast-danger" : ""}`}
      role={toast.tone === "danger" ? "alert" : "status"}
      onMouseEnter={() => timer.current && clearTimeout(timer.current)}
      onMouseLeave={() => arm(toast)}
      onFocus={() => timer.current && clearTimeout(timer.current)}
      onBlur={() => arm(toast)}
    >
      <span className="ui-toast-text">{toast.text}</span>
      {toast.action ? (
        <button
          type="button"
          onClick={() => {
            toast.action?.run();
            dismiss();
          }}
        >
          {toast.action.label}
        </button>
      ) : null}
      <button type="button" aria-label="Đóng thông báo" onClick={dismiss}>
        ×
      </button>
    </div>
  );
}
