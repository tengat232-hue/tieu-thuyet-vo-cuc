"use client";

import { QueryClientProvider, type QueryClient } from "@tanstack/react-query";
import { useState, type ReactNode } from "react";
import { makeQueryClient } from "./client";

/** Wraps an app-like area (account, Studio, staff, admin) in TanStack Query. */
export function QueryProvider({ children }: { children: ReactNode }) {
  const [client] = useState<QueryClient>(makeQueryClient);
  return <QueryClientProvider client={client}>{children}</QueryClientProvider>;
}
