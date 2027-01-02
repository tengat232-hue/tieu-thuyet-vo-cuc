"use client";

import { lazy, Suspense } from "react";
import { useHint } from "../../lib/auth/hint";
import { loginHref } from "../../lib/auth/login-href";

const MemberTools = lazy(() => import("./MemberTools"));

/** The place keeps its size, whoever is there. */
export function AccountSlot() {
  const hint = useHint();
  const href = hint === undefined ? "/dang-nhap" : loginHref(window.location.pathname + window.location.search);
  return (
    <div className={`flex ${hint ? "h-16" : "h-11"} w-28 shrink-0 items-center justify-end`}>
      {hint ? (
        <Suspense fallback={<span className="size-11 rounded-full bg-subtle" aria-hidden="true" />}>
          <MemberTools />
        </Suspense>
      ) : (
        <a href={href} className="inline-flex min-h-11 items-center font-semibold text-link">
          Đăng nhập
        </a>
      )}
    </div>
  );
}
