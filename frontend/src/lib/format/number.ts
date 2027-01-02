/** "1.234.567"; at most two decimals, with a comma. */
export function formatNumber(n: number): string {
  const [whole, rest] = String(Math.round(n * 100) / 100).split(".");
  const grouped = whole.replace(/\B(?=(\d{3})+$)/g, ".");
  return rest ? `${grouped},${rest}` : grouped;
}

/** "999", "1,2K", "12,4K", "1,2M": cut, never rounded up. */
export function formatCompact(n: number): string {
  if (n < 1_000) return formatNumber(n);
  const [unit, letter] = n < 1_000_000 ? ([1_000, "K"] as const) : ([1_000_000, "M"] as const);
  const tenths = Math.round((n * 10) / unit);
  const rest = tenths % 10;
  return `${formatNumber((tenths - rest) / 10)}${rest ? `,${rest}` : ""}${letter}`;
}

/** "4,6" */
export function formatRating(n: number): string {
  return (Math.round(n * 10) / 10).toFixed(1).replace(".", ",");
}
