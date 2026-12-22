export type Mark = "bold" | "italic";

export interface MarkSpan {
  mark: Mark;
  start: number;
  end: number;
}

export interface Segment {
  text: string;
  marks: Mark[];
}

function makeSegment(cps: string[], start: number, end: number, isBold: boolean, isItalic: boolean): Segment {
  const segMarks: Mark[] = [];
  if (isBold) segMarks.push("bold");
  if (isItalic) segMarks.push("italic");
  return { text: cps.slice(start, end).join(""), marks: segMarks };
}

export function splitMarks(text: string, marks: MarkSpan[]): Segment[] {
  const cps = Array.from(text);
  if (cps.length === 0) return [];
  if (marks.length === 0) return [{ text, marks: [] }];

  const bold = new Uint8Array(cps.length);
  const italic = new Uint8Array(cps.length);
  for (const span of marks) {
    const arr = span.mark === "bold" ? bold : italic;
    const from = Math.max(0, span.start);
    const to = Math.min(cps.length, span.end);
    for (let i = from; i < to; i++) arr[i] = 1;
  }

  const out: Segment[] = [];
  let start = 0;
  for (let i = 1; i < cps.length; i++) {
    if (bold[i] !== bold[start] || italic[i] !== italic[start]) {
      out.push(makeSegment(cps, start, i, bold[start] === 1, italic[start] === 1));
      start = i;
    }
  }
  out.push(makeSegment(cps, start, cps.length, bold[start] === 1, italic[start] === 1));
  return out;
}
