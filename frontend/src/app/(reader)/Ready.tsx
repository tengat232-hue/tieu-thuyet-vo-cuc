"use client";

import { useEffect } from "react";

/** The last part of the page: when its effect runs, all others have their listeners. */
export function Ready() {
  useEffect(() => {
    document.documentElement.setAttribute("data-reader-ready", "");
  }, []);
  return null;
}
