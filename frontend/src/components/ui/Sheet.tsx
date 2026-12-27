"use client";

import { Window, type DialogProps } from "./Dialog";

/** Like Dialog; right side on a laptop, bottom on a phone. */
export function Sheet(props: DialogProps) {
  return <Window {...props} className="ui-dialog ui-sheet" />;
}
