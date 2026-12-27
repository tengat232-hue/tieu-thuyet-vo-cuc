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

const LASTS_MS = 4_000;
const LASTS_WITH_ACTION_MS = 10_000;

/** Mount once. `role="status"`, errors `role="alert"`; pauses on hover/focus. */
export function Toaster() {
  const [toast, setToast] = useState<ToastState | null>(null);

  useEffect(() => {
    listener = setToast;
    return () => {
      if (listener === setToast) listener = null;
    };
  }, []);

  const dismiss = useCallback(() => setToast(null), []);

  return toast ? <Message key={toast.id} toast={toast} dismiss={dismiss} /> : null;
}

function Message({ toast, dismiss }: { toast: ToastState; dismiss: () => void }) {
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const until = useRef(0);
  const inside = useRef({ pointer: false, focus: false });

  /** Runs only while pointer and focus are away: to the end of its time, at least 4 s from now. */
  const run = useCallback(() => {
    clearTimeout(timer.current);
    if (inside.current.pointer || inside.current.focus) return;
    timer.current = setTimeout(dismiss, Math.max(until.current - Date.now(), LASTS_MS));
  }, [dismiss]);

  useEffect(() => {
    until.current = Date.now() + (toast.action ? LASTS_WITH_ACTION_MS : LASTS_MS);
    run();
    return () => clearTimeout(timer.current);
  }, [toast, run]);

  const set = (what: "pointer" | "focus", value: boolean) => {
    inside.current[what] = value;
    run();
  };

  return (
    <div
      className={`ui-toast${toast.tone === "danger" ? " ui-toast-danger" : ""}`}
      role={toast.tone === "danger" ? "alert" : "status"}
      onMouseEnter={() => set("pointer", true)}
      onMouseLeave={() => set("pointer", false)}
      onFocus={() => set("focus", true)}
      onBlur={(event) => set("focus", event.currentTarget.contains(event.relatedTarget))}
    >
      <span className="ui-toast-text">{toast.text}</span>
      {toast.action ? (
        <button
          type="button"
          onClick={() => {
            // First close: `run` may show the next message.
            dismiss();
            toast.action?.run();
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
