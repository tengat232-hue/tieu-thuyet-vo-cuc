"use client";

import { useState } from "react";

/** Sample follow toggle until the account API lands (step 3+). */
export function FollowButton() {
  const [on, setOn] = useState(false);
  return (
    <button type="button" className="btn-ghost" aria-pressed={on} onClick={() => setOn(!on)}>
      {on ? "♥ Đang theo dõi" : "♡ Theo dõi"}
    </button>
  );
}
