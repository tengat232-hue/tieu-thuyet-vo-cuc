import { QueryClient } from "@tanstack/react-query";

/**
 * One QueryClient per browser session (account, Studio, staff, admin areas).
 * Public pages stay server-rendered and do not load this.
 */
export function makeQueryClient(): QueryClient {
  return new QueryClient({
    defaultOptions: {
      queries: {
        staleTime: 30_000,
        retry: 1,
        refetchOnWindowFocus: false,
      },
      mutations: {
        retry: 0,
      },
    },
  });
}
