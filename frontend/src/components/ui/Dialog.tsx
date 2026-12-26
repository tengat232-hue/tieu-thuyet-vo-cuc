"use client";

import { useEffect, useId, useRef, type MouseEvent, type ReactNode } from "react";

export type DialogProps = {
  open: boolean;
  onClose: () => void;
  title: string;
  children: ReactNode;
  closeOnBackdrop?: boolean;
};

/**
 * The browser's `<dialog>`: focus stays inside and returns to the opener,
 * Escape closes, the page behind does not scroll. The title is the name.
 */
export function Dialog({ open, onClose, title, children, closeOnBackdrop = true }: DialogProps) {
  return (
    <Window open={open} onClose={onClose} title={title} closeOnBackdrop={closeOnBackdrop} className="ui-dialog">
      {children}
    </Window>
  );
}

export function Window({
  open,
  onClose,
  title,
  children,
  closeOnBackdrop = true,
  className,
}: DialogProps & { className: string }) {
  const ref = useRef<HTMLDialogElement>(null);
  const opener = useRef<Element | null>(null);
  const closing = useRef(false);
  const titleId = useId();

  useEffect(() => {
    const dialog = ref.current;
    if (!dialog) return;
    if (open && !dialog.open) {
      opener.current = document.activeElement;
      dialog.showModal();
      document.documentElement.style.overflow = "hidden";
    } else if (!open && dialog.open) {
      closing.current = true;
      dialog.close();
    }
    if (!open) {
      document.documentElement.style.overflow = "";
      if (opener.current instanceof HTMLElement) opener.current.focus();
      opener.current = null;
    }
  }, [open ]);

  const closed = () => {
    document.documentElement.style.overflow = "";
    if (closing.current) {
      closing.current = false;
      return;
    }
    onClose();
  };

  const click = (event: MouseEvent<HTMLDialogElement>) => {
    if (closeOnBackdrop && event.target === ref.current) onClose();
  };

  return (
    <dialog ref={ref} className={className} aria-labelledby={titleId} onClose={closed} onClick={click}>
      <div className="ui-dialog-body">
        <div className="ui-dialog-head">
          <h2 className="ui-dialog-title" id={titleId}>
            {title}
          </h2>
          <button type="button" className="ui-icon-btn ui-close" aria-label="Đóng" onClick={onClose}>
            ×
          </button>
        </div>
        {children}
      </div>
    </dialog>
  );
}
