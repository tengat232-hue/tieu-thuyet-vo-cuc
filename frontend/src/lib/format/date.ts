const VIETNAM_MS = 7 * 3_600_000;
const two = (n: number) => String(n).padStart(2, "0");
const inVietnam = (at: string) => new Date(Date.parse(at) + VIETNAM_MS);

/** "16/01/2027", the day in Vietnam. */
export function formatDate(at: string): string {
  const day = inVietnam(at);
  return `${two(day.getUTCDate())}/${two(day.getUTCMonth() + 1)}/${day.getUTCFullYear()}`;
}

/** "16/01/2027 00:05" */
export function formatDateTime(at: string): string {
  const day = inVietnam(at);
  return `${formatDate(at)} ${two(day.getUTCHours())}:${two(day.getUTCMinutes())}`;
}

/** "5 phút trước"; from 7 days on the date. */
export function formatRelative(at: string, now: number): string {
  const minutes = Math.floor((now - Date.parse(at)) / 60_000);
  if (minutes < 1) return "vừa xong";
  if (minutes < 60) return `${minutes} phút trước`;
  if (minutes < 24 * 60) return `${Math.floor(minutes / 60)} giờ trước`;
  if (minutes < 7 * 24 * 60) return `${Math.floor(minutes / (24 * 60))} ngày trước`;
  return formatDate(at);
}
