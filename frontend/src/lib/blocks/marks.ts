import type { Mark, Segment } from "./types";

/** Split text into segments by bold/italic ranges. Offsets are Unicode
 * code points, not UTF-16 units, so Vietnamese diacritics and emoji
 * before a mark never shift it. */
export function splitMarks(text: string, marks: Mark[]): Segment[] {
  const chars = Array.from(text);
  const bounds = new Set<number>([0, chars.length]);
  for (const m of marks) {
    bounds.add(Math.max(0, Math.min(chars.length, m.start)));
    bounds.add(Math.max(0, Math.min(chars.length, m.end)));
  }
  const sorted = [...bounds].sort((a, b) => a - b);
  const segments: Segment[] = [];
  for (let i = 0; i + 1 < sorted.length; i++) {
    const [start, end] = [sorted[i], sorted[i + 1]];
    if (start === end) continue;
    const bold = marks.some((m) => m.mark === "bold" && m.start <= start && end <= m.end);
    const italic = marks.some((m) => m.mark === "italic" && m.start <= start && end <= m.end);
    const seg: Segment = { text: chars.slice(start, end).join(""), bold, italic };
    const last = segments[segments.length - 1];
    if (last && last.bold === bold && last.italic === italic) last.text += seg.text;
    else segments.push(seg);
  }
  return segments;
}
