"use client";

import { usePathname } from "next/navigation";
import { useEffect, useState, type ReactNode } from "react";
import type { Capability } from "../../lib/auth/capabilities";
import { loginHref } from "../../lib/auth/login-href";
import { useMe, type Me } from "../../lib/auth/me";
import { QueryProvider } from "../../lib/query/QueryProvider";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";
import { Sheet } from "../ui/Sheet";
import { Skeleton } from "../ui/Skeleton";
import { Toaster } from "../ui/Toast";
import { AccountSlot } from "./AccountSlot";
import { AppLink } from "./AppLink";

type Props = {
  title: string;
  nav: { href: string; label: string; cap?: Capability }[];
  cap?: Capability;
  guestPaths?: string[];
  children: ReactNode;
};

const here = () => window.location.pathname + window.location.search;

/** The frame of pages that are not cached: account, Studio, staff. */
export function AppShell({ title, nav, cap, guestPaths = [], children }: Props) {
  const { state, me } = useMe();
  const path = usePathname();
  const [last, setLast] = useState<Me | null>(null);
  const [closed, setClosed] = useState<Me | null>(null);
  const [menu, setMenu] = useState(false);
  if (me && me !== last) setLast(me);
  // Who works here, also after the session has ended.
  const person = me ?? last;
  const open = guestPaths.includes(path);
  const sendAway = state === "guest" && !person && !open;

  useEffect(() => {
    if (sendAway) window.location.replace(loginHref(here()));
  }, [sendAway]);

  const links = (
    <nav aria-label={title} className="flex flex-col gap-1">
      {nav
        .filter((entry) => !entry.cap || person?.capabilities.includes(entry.cap))
        .map(({ href, label }) => (
          <AppLink key={href} href={href} aria-current={href === path ? "page" : undefined} className="flex min-h-11 items-center text-link">
            {label}
          </AppLink>
        ))}
    </nav>
  );

  let content: ReactNode;
  if (!person && !(open && state === "guest")) {
    content = (
      <div aria-busy="true">
        <Skeleton lines={4} />
      </div>
    );
  } else if (person && cap && !person.capabilities.includes(cap)) {
    content = <p className="p-4">Bạn không có quyền xem trang này.</p>;
  } else {
    content = <QueryProvider key={person?.id ?? "guest"}>{children}</QueryProvider>;
  }

  return (
    <>
      <header className="flex items-center gap-3 border-b border-line bg-surface px-4 py-2">
        <div className="md:hidden">
          <Button variant="secondary" onClick={() => setMenu(true)}>
            Mở menu
          </Button>
        </div>
        <p className="mr-auto font-semibold">{title}</p>
        <AccountSlot />
      </header>
      <div className="md:flex">
        <div className="hidden w-56 p-4 md:block">{links}</div>
        <div className="min-w-0 flex-1 p-4">{content}</div>
      </div>
      <Sheet open={menu} onClose={() => setMenu(false)} title={title}>
        {menu ? links : null}
      </Sheet>
      <Dialog open={state === "guest" && last !== null && closed !== last} onClose={() => setClosed(last)} title="Phiên đăng nhập đã hết">
        <p>Nội dung trên trang vẫn còn. Hãy đăng nhập lại để tiếp tục.</p>
        {state === "guest" && last ? <a href={loginHref(here())} className="inline-flex min-h-11 items-center text-link underline">Đăng nhập lại</a> : null}
      </Dialog>
      <Toaster />
    </>
  );
}
