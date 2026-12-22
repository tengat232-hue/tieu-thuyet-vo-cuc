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
  for (let i = 1; i <= cps.length; i++) {
    const same =
      i < cps.length && bold[i] === bold[start] && italic[i] === italic[start];
    if (!same) {
      const segMarks: Mark[] = [];
      if (bold[start] === 1) segMarks.push("bold");
      if (italic[start] === 1) segMarks.push("italic");
      out.push({ text: cps.slice(start, i).join(""), marks: segMarks });
      start = i;
    }
  }
  return out;
}
