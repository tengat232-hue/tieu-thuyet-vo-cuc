"use client";

import { AccountMenu } from "./AccountMenu";
import { BellBadge } from "./BellBadge";

/** Loaded for members only (`AccountSlot`). */
export default function MemberTools() {
  return (
    <>
      <BellBadge />
      <AccountMenu />
    </>
  );
}
