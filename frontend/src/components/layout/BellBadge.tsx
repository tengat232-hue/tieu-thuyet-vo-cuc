"use client";

import { useEffect, useState } from "react";
import { browserApi } from "../../lib/api/browser";
import { useMe } from "../../lib/auth/me";
import { Badge } from "../ui/Badge";
import { AppLink } from "./AppLink";

const EVERY_MS = 60_000;

export function BellBadge() {
  const { state } = useMe();
  const [count, setCount] = useState(0);
  const member = state === "member";

  useEffect(() => {
    if (!member) return;
    let alive = true;
    let askedAt = -Infinity;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const askIfSeen = () => {
      if (document.visibilityState !== "visible" || Date.now() - askedAt < EVERY_MS) return;
      askedAt = Date.now();
      clearTimeout(timer);
      timer = setTimeout(askIfSeen, EVERY_MS);
      void browserApi.get("/api/v1/me/notifications/unread-count", {}).then((result) => {
        if (alive && result.ok) setCount(result.data.count);
      });
    };
    askIfSeen();
    document.addEventListener("visibilitychange", askIfSeen);
    return () => {
      alive = false;
      clearTimeout(timer);
      document.removeEventListener("visibilitychange", askIfSeen);
    };
  }, [member]);

  if (!member) return null;
  return (
    <AppLink href="/thong-bao" className="relative inline-flex size-11 items-center justify-center">
      <span className="ui-sr-only">Thông báo</span>{" "}
      <svg viewBox="0 0 20 20" width="20" height="20" aria-hidden="true">
        <path d="M4 14h12l-2-3V8a4 4 0 0 0-8 0v3zM8 16h4" fill="none" stroke="currentColor" />
      </svg>
      {count > 0 ? <Badge count={count} label="thông báo mới" /> : null}
    </AppLink>
  );
}
