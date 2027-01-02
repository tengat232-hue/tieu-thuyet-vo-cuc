"use client";

import type { ReactNode } from "react";
import type { Capability } from "./capabilities";
import { useMe } from "./me";

/** Only hides what would be refused; the API decides. */
export function CapabilityGate({ cap, children }: { cap: Capability; children: ReactNode }): ReactNode {
  const { me } = useMe();
  return me?.capabilities.includes(cap) ? children : null;
}
