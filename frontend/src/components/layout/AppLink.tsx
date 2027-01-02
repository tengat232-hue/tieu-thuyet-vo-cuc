import Link from "next/link";
import type { ComponentProps } from "react";

/** A link that loads nothing before somebody wants it. */
export function AppLink({ prefetch = false, ...rest }: ComponentProps<typeof Link>) {
  return <Link prefetch={prefetch} {...rest} />;
}
