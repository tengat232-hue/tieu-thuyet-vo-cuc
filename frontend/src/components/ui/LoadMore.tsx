"use client";

import { useRef, useState } from "react";
import { Button } from "./Button";

export function LoadMore({ hasMore, onLoad }: { hasMore: boolean; onLoad: () => Promise<void> }) {
  const running = useRef(false);
  const [loading, setLoading] = useState(false);
  if (!hasMore) return null;

  async function load() {
    // The ref, not the state: a second click can come before React draws again.
    if (running.current) return;
    running.current = true;
    setLoading(true);
    try {
      await onLoad();
    } finally {
      running.current = false;
      setLoading(false);
    }
  }

  return (
    <Button variant="secondary" loading={loading} onClick={() => void load()}>
      Xem thêm
    </Button>
  );
}
