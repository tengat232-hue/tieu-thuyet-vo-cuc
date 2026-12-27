"use client";

import { useEffect, useId, useRef, useState, type MouseEvent, type ReactNode, type SyntheticEvent } from "react";

export type DialogProps = {
  open: boolean;
  onClose: () => void;
  title: string;
  children: ReactNode;
  closeOnBackdrop?: boolean;
};

let locks = 0;
let overflowBefore = "";

/** Holds the page behind still until every caller has given its lock back. Call the result once. */
function lockPage(): () => void {
  const { style } = document.documentElement;
  if (locks === 0) {
    overflowBefore = style.overflow;
    style.overflow = "hidden";
  }
  locks += 1;
  return () => {
    locks -= 1;
    if (locks === 0) style.overflow = overflowBefore;
  };
}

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
  /** `close` events still to come from our own `close()`: the browser sends them later. */
  const ownCloses = useRef(0);
  const pressedInside = useRef(false);
  const [closedByBrowser, setClosedByBrowser] = useState(0);
  const titleId = useId();

  // The cleanup also runs when the component goes away while open. `closedByBrowser` is there
  // so that a page that keeps `open` gets its window back.
  useEffect(() => {
    const dialog = ref.current;
    if (!dialog || !open) return;
    const opener = document.activeElement;
    dialog.showModal();
    const unlock = lockPage();
    return () => {
      unlock();
      if (dialog.open) {
        ownCloses.current += 1;
        dialog.close();
      }
      if (opener instanceof HTMLElement) opener.focus();
    };
  }, [open, closedByBrowser]);

  const closed = () => {
    if (ownCloses.current > 0) {
      ownCloses.current -= 1;
      return;
    }
    setClosedByBrowser((n) => n + 1);
    onClose();
  };

  // Escape. The browser may refuse to be stopped (a second Escape at once): then `closed` asks the page.
  const cancel = (event: SyntheticEvent<HTMLDialogElement>) => {
    if (event.target !== ref.current || !event.cancelable) return;
    event.preventDefault();
    onClose();
  };

  const click = (event: MouseEvent<HTMLDialogElement>) => {
    if (closeOnBackdrop && event.target === ref.current && !pressedInside.current) onClose();
  };

  return (
    <dialog
      ref={ref}
      className={className}
      aria-labelledby={titleId}
      onClose={closed}
      onCancel={cancel}
      onPointerDown={(event) => {
        pressedInside.current = event.target !== ref.current;
      }}
      onClick={click}
    >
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
