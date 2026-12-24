"use client";

import { useEffect, useId, useRef, type ReactNode } from "react";

export type DialogProps = {
  open: boolean;
  onClose: () => void;
  title: string;
  children: ReactNode;
  closeOnBackdrop?: boolean;
};

/** The browser's own modal window: it holds the focus and closes with Escape. */
export function Modal({ open, onClose, title, children, closeOnBackdrop = true, place }: DialogProps & { place: string }) {
  const id = useId();
  const ref = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    const dialog = ref.current;
    if (!open || !dialog) return;
    const opener = document.activeElement;
    dialog.showModal();
    return () => {
      dialog.close();
      if (opener instanceof HTMLElement) opener.focus();
    };
  }, [open]);
  return (
    <dialog
      ref={ref}
      aria-labelledby={id}
      onCancel={(event) => {
        event.preventDefault();
        onClose();
      }}
      onClick={(event) => {
        if (closeOnBackdrop && event.target === event.currentTarget) onClose();
      }}
      className={`bg-surface text-text backdrop:bg-black/50 ${place}`}
    >
      {open && (
        <div className="flex flex-col gap-4 p-5">
          <h2 id={id} className="text-lg font-semibold">
            {title}
          </h2>
          {children}
        </div>
      )}
    </dialog>
  );
}

export function Dialog(props: DialogProps) {
  return <Modal {...props} place="m-auto w-full max-w-[min(560px,calc(100vw-2rem))] rounded-2xl" />;
}
