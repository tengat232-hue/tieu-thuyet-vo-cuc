"use client";

import { useEffect, useRef, useState } from "react";
import { browserApi } from "../../lib/api/browser";
import type { Capability } from "../../lib/auth/capabilities";
import { clearHint } from "../../lib/auth/hint";
import { useMe } from "../../lib/auth/me";
import { Button } from "../ui/Button";
import { showToast } from "../ui/Toast";
import { AppLink } from "./AppLink";

const LINKS: { href: string; label: string; cap?: Capability }[] = [
  { href: "/tu-sach", label: "Tủ sách" },
  { href: "/thong-bao", label: "Thông báo" },
  { href: "/tai-khoan", label: "Tài khoản" },
  { href: "/studio", label: "Studio", cap: "story.create" },
  { href: "/kiem-duyet", label: "Kiểm duyệt", cap: "moderation.queue.view" },
  { href: "/quan-tri", label: "Quản trị", cap: "admin.dashboard.view" },
];
const LOGOUT: string = "/api/v1/auth/logout";

export function AccountMenu() {
  const { me } = useMe();
  const [open, setOpen] = useState(false);
  const [leaving, setLeaving] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  const button = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    if (!open) return;
    const elsewhere = (event: PointerEvent) => {
      if (event.target instanceof Node && !box.current?.contains(event.target)) setOpen(false);
    };
    document.addEventListener("pointerdown", elsewhere);
    return () => document.removeEventListener("pointerdown", elsewhere);
  }, [open]);

  if (!me) return <span className="size-11 rounded-full bg-subtle" aria-hidden="true" />;

  const logOut = async () => {
    setLeaving(true);
    const result = await browserApi.post(LOGOUT, undefined);
    if (!result.ok && result.error.code !== "auth.required") {
      setLeaving(false);
      showToast({ text: result.error.message, tone: "danger" });
      return;
    }
    for (const key of Object.keys(localStorage)) {
      if (key.startsWith("vc_progress:")) localStorage.removeItem(key);
    }
    clearHint();
    // A new document: nothing of this person stays in memory.
    window.location.assign("/");
  };

  return (
    <div
      ref={box}
      className="relative"
      onKeyDown={(event) => {
        if (event.key !== "Escape" || !open) return;
        setOpen(false);
        button.current?.focus();
      }}
    >
      <button
        ref={button}
        type="button"
        className="size-11 rounded-full bg-subtle font-semibold text-text"
        aria-label={`Tài khoản: ${me.displayName}`}
        aria-expanded={open}
        onClick={() => setOpen(!open)}
      >
        {[...me.displayName][0]}
      </button>
      {open ? (
        <nav
          aria-label="Tài khoản"
          className="absolute top-12 right-0 z-30 flex w-64 flex-col gap-1 border border-line bg-surface p-3 text-text"
        >
          {LINKS.filter(({ cap }) => !cap || me.capabilities.includes(cap)).map(({ href, label }) => (
            <AppLink key={href} href={href} className="flex min-h-11 items-center">
              {label}
            </AppLink>
          ))}
          <p dir="auto" className="wrap-anywhere">
            {me.displayName}
          </p>
          <Button variant="secondary" loading={leaving} onClick={() => void logOut()}>
            Đăng xuất
          </Button>
        </nav>
      ) : null}
    </div>
  );
}
