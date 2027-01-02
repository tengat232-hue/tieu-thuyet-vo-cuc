"use client";

import { useSyncExternalStore } from "react";
import { formatRelative } from "./date";

const never = () => () => {};

/** The date in the HTML, because a stored page does not know how old it is; then the time since. */
export function TimeAgo({ at }: { at: string }) {
  const text = useSyncExternalStore(never, () => formatRelative(at, Date.now()), () => formatRelative(at, Date.now()));
  return <time dateTime={at}>{text}</time>;
}
