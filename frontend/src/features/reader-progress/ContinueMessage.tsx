"use client";

import { useEffect } from "react";
import { showToast, Toaster } from "../../components/ui/Toast";

/** Loaded when there is a place to go back to. */
export default function ContinueMessage() {
  useEffect(() => {
    showToast({
      text: "Tiếp tục từ chỗ bạn đọc dở",
      action: { label: "Về đầu chương", run: () => scrollTo({ top: 0, behavior: "instant" }) },
    });
  }, []);
  return <Toaster />;
}
