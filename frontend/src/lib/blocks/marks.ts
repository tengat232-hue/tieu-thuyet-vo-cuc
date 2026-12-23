/** Every inline mark, outermost element first. */
const MARKS = ["bold", "italic"] as const;

export type Mark = (typeof MARKS)[number];

/** `start` and `end` count Unicode code points, as the backend does, not UTF-16 units. */
export type MarkSpan = { mark: Mark; start: number; end: number };

export type Segment = { text: string; marks: Mark[] };

/**
 * Cuts `text` where the set of marks changes. The segments joined are always `text`:
 * a mark of an unknown kind, or the part of a mark outside the text, has no effect.
 */
export function splitMarks(text: string, marks: MarkSpan[]): Segment[] {
  const points = Array.from(text);
  const layers = MARKS.map((mark) => {
    const covered = new Array<boolean>(points.length).fill(false);
    for (const span of marks) {
      if (span.mark === mark) covered.fill(true, span.start, span.end);
    }
    return { mark, covered };
  });

  const segments: Segment[] = [];
  let start = 0;
  // One step past the end, where `covered` is undefined, closes the last segment.
  for (let i = 1; i <= points.length; i++) {
    if (layers.some(({ covered }) => covered[i] !== covered[i - 1])) {
      segments.push({
        text: points.slice(start, i).join(""),
        marks: layers.filter(({ covered }) => covered[start]).map(({ mark }) => mark),
      });
      start = i;
    }
  }
  return segments;
}
