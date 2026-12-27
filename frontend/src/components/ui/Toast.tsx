"use client";

import { useEffect, useState } from "react";

export type ToastOptions = {
  text: string;
  tone?: "neutral" | "danger";
  action?: { label: string; run: () => void };
};

type ToastState = ToastOptions & { id: number };
type Show = (toast: ToastState | null) => void;

let listener: Show | null = null;

/** Shows a message; a new message replaces the old one. */
export function showToast(options: ToastOptions): void {
  // The id only has to differ from the one of the message before.
  listener?.({ ...options, id: Math.random() });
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
  });

  return toast ? <Message key={toast.id} {...toast} show={setToast} /> : null;
}

function Message({ text, tone, action, show }: ToastOptions & { show: Show }) {
  const [until] = useState(() => Date.now() + (action ? LASTS_WITH_ACTION_MS : LASTS_MS));
  const [pointer, setPointer] = useState(false);
  const [focus, setFocus] = useState(false);

  // The time runs only while pointer and focus are away: to its end, at least 4 s from now.
  useEffect(() => {
    if (pointer || focus) return;
    const timer = setTimeout(() => show(null), Math.max(until - Date.now(), LASTS_MS));
    return () => clearTimeout(timer);
  }, [pointer, focus, until, show]);

  return (
    <div
      className={`ui-toast${tone === "danger" ? " ui-toast-danger" : ""}`}
      role={tone === "danger" ? "alert" : "status"}
      onMouseEnter={() => setPointer(true)}
      onMouseLeave={() => setPointer(false)}
      onFocus={() => setFocus(true)}
      onBlur={(event) => setFocus(event.currentTarget.contains(event.relatedTarget))}
    >
      <span className="ui-toast-text">{text}</span>
      {action ? (
        <button
          type="button"
          onClick={() => {
            // First close: `run` may show the next message.
            show(null);
            action.run();
          }}
        >
          {action.label}
        </button>
      ) : null}
      <button type="button" aria-label="Đóng thông báo" onClick={() => show(null)}>
        ×
      </button>
    </div>
  );
}
