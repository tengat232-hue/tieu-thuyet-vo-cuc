"use client";

import { useRef, useState } from "react";
import { Button } from "./Button";

/** A double click loads one page; without more pages the button is gone. */
export function LoadMore({
  hasMore,
  onLoad,
}: {
  hasMore: boolean;
  onLoad: () => Promise<void>;
}) {
  const [loading, setLoading] = useState(false);
  const busy = useRef(false);
  if (!hasMore) return null;
  const click = async () => {
    if (busy.current) return;
    busy.current = true;
    setLoading(true);
    try {
      await onLoad();
    } catch {
      // The caller shows the error state; the button only stops being busy.
    } finally {
      busy.current = false;
      setLoading(false);
    }
  };
  return (
    <Button variant="secondary" loading={loading} onClick={click}>
      Xem thêm
    </Button>
  );
}
