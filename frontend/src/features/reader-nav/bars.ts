export type BarsState = { shown: boolean; sum: number };

const NEEDED = 24;

/** `sum`: how far the page went in one direction; it starts again when the direction changes. */
export function moveBars({ shown, sum }: BarsState, dy: number): BarsState {
  const next = sum * dy < 0 ? dy : sum + dy;
  if (next >= NEEDED) return { shown: false, sum: next };
  if (next <= -NEEDED) return { shown: true, sum: next };
  return { shown, sum: next };
}
