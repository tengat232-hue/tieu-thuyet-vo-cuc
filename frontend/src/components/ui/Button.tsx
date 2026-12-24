"use client";

import type { ButtonHTMLAttributes, ReactNode } from "react";

type Look = {
  variant?: "primary" | "secondary" | "ghost" | "accent" | "danger";
  size?: "md" | "lg";
};

const VARIANTS = {
  primary: "bg-action text-on-action hover:bg-action-strong",
  secondary: "border border-action text-link hover:bg-subtle",
  ghost: "text-link hover:bg-subtle",
  accent: "bg-inverse text-on-inverse",
  danger: "border border-danger text-danger hover:bg-subtle",
};
const SIZES = { md: "min-h-11 px-4", lg: "min-h-13 px-6" };

/** The look of a button, also for a link. */
export function buttonClass({ variant = "primary", size = "md" }: Look = {}): string {
  return `inline-flex min-w-11 items-center justify-center gap-2 rounded-[10px] text-sm font-semibold ${SIZES[size]} ${VARIANTS[variant]}`;
}

type Props = Look & { loading?: boolean; icon?: ReactNode } & ButtonHTMLAttributes<HTMLButtonElement>;

export function Button({ variant, size, loading = false, icon, className = "", onClick, children, ...rest }: Props) {
  return (
    <button
      type="button"
      {...rest}
      aria-busy={loading || undefined}
      onClick={loading ? undefined : onClick}
      className={`${buttonClass({ variant, size })} disabled:opacity-40 ${className}`}
    >
      {loading ? <span aria-hidden="true">…</span> : icon}
      {children}
    </button>
  );
}
