/** "128K" / "12,4K" / "960" for read counts. */
export function formatReads(reads: number): string {
  if (reads < 1000) return String(reads);
  const k = reads / 1000;
  return `${(k >= 100 ? Math.round(k) : Math.round(k * 10) / 10).toString().replace(".", ",")}K`;
}

export function formatRating(rating: number | null | undefined): string {
  return rating ? rating.toFixed(1).replace(".", ",") : "—";
}

/** "2 phút trước" / "3 giờ trước" / "5 ngày trước" from an ISO time. */
export function relativeTime(iso: string): string {
  const seconds = Math.max(0, (Date.now() - Date.parse(iso)) / 1000);
  if (seconds < 3600) return `${Math.max(1, Math.floor(seconds / 60))} phút trước`;
  if (seconds < 86400) return `${Math.floor(seconds / 3600)} giờ trước`;
  return `${Math.floor(seconds / 86400)} ngày trước`;
}
