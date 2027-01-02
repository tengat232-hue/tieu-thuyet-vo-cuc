"use client";

import { lazy, Suspense, useState } from "react";

const SettingsDialog = lazy(() => import("./SettingsDialog"));

export function SettingsButton() {
  const [open, setOpen] = useState(false);
  const [used, setUsed] = useState(false);
  return (
    <>
      <button
        type="button"
        className="reader-tool"
        aria-label="Cài đặt đọc"
        onClick={() => {
          setUsed(true);
          setOpen(true);
        }}
      >
        Aa
      </button>
      {used && (
        <Suspense fallback={null}>
          <SettingsDialog open={open} onClose={() => setOpen(false)} />
        </Suspense>
      )}
    </>
  );
}
