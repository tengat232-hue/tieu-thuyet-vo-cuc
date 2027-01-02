/** Stand-in for `next/link`: a plain link. Protected (ADR-048): do not edit. */
import type { AnchorHTMLAttributes, Ref } from "react";

type Props = AnchorHTMLAttributes<HTMLAnchorElement> & {
  href: string;
  prefetch?: boolean | null;
  replace?: boolean;
  scroll?: boolean;
  ref?: Ref<HTMLAnchorElement>;
};

export default function Link({ prefetch, replace, scroll, ...rest }: Props) {
  void replace;
  void scroll;
  return <a {...rest} data-prefetch={String(prefetch)} />;
}
