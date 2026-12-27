"use client";

import { useEffect, useState } from "react";
import { accountApi, getStoryState, loggedInHint } from "../../lib/api/account";

/**
 * Follow a story on the real account API (Release 0.9 step 3). Guests are
 * sent to log in and come back here; without a story id (sample data only)
 * the button still routes through login, never fakes a follow.
 */
export function FollowButton({ storyId, slug }: { storyId?: string; slug: string }) {
  const [on, setOn] = useState(false);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (!storyId || !loggedInHint()) return;
    let alive = true;
    getStoryState(storyId).then((result) => {
      if (alive && result.ok) setOn(result.data.following);
    });
    return () => {
      alive = false;
    };
  }, [storyId]);

  async function toggle() {
    if (!storyId || !loggedInHint()) {
      window.location.assign(`/dang-nhap?tiep=${encodeURIComponent(`/truyen/${slug}`)}`);
      return;
    }
    setBusy(true);
    const result = await accountApi(
      on ? "DELETE" : "PUT",
      `/stories/${encodeURIComponent(storyId)}/follow`,
    );
    setBusy(false);
    if (result.ok) setOn(!on);
    else if (result.error.status === 401)
      window.location.assign(`/dang-nhap?tiep=${encodeURIComponent(`/truyen/${slug}`)}`);
  }

  return (
    <button
      type="button"
      className="btn-ghost"
      aria-pressed={on}
      disabled={busy}
      onClick={() => void toggle()}
    >
      {on ? "♥ Đang theo dõi" : "♡ Theo dõi"}
    </button>
  );
}
