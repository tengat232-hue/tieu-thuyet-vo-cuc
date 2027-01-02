/** Stand-in for `next/navigation`: the address bar. Protected (ADR-048): do not edit. */
const router = {
  push: (href: string) => location.assign(href),
  replace: (href: string) => location.replace(href),
  refresh: () => location.reload(),
  back: () => history.back(),
  forward: () => history.forward(),
  prefetch: () => {},
};

export const useRouter = () => router;
export const usePathname = () => location.pathname;
export const useSearchParams = () => new URLSearchParams(location.search);
