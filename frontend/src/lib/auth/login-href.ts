const HERE = "https://vocuc.invalid";
/** Coming back to these after the login makes no sense. */
const LOGIN_PAGES = ["/dang-nhap", "/dang-ky", "/quen-mat-khau", "/dat-lai-mat-khau", "/xac-minh-email"];

/** A path of our own site, or `/`. */
export function safePath(path: string | null | undefined): string {
  if (!path || !/^\/(?![/\\])/.test(path)) return "/";
  let url: URL;
  try {
    url = new URL(path, HERE);
  } catch {
    return "/";
  }
  if (url.origin !== HERE || url.pathname.startsWith("//") || LOGIN_PAGES.includes(url.pathname)) return "/";
  return path;
}

export function loginHref(path: string): string {
  return `/dang-nhap?tiep=${encodeURIComponent(safePath(path))}`;
}
