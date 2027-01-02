/** The first paragraph whose lower edge is below the line; after the last one the last, without any -1. */
export function findPlace(bottoms: ArrayLike<number>, line: number): number {
  let low = 0;
  let high = bottoms.length;
  while (low < high) {
    const middle = (low + high) >> 1;
    if (bottoms[middle] >= line) high = middle;
    else low = middle + 1;
  }
  return Math.min(low, bottoms.length - 1);
}
