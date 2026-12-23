import { describe, expect, it } from "vitest";
import { splitMarks, type MarkSpan } from "./marks";

describe("splitMarks", () => {
  it("keeps a gap of one character between two marks", () => {
    expect(
      splitMarks("abc", [
        { mark: "bold", start: 0, end: 1 },
        { mark: "bold", start: 2, end: 3 },
      ]),
    ).toEqual([
      { text: "a", marks: ["bold"] },
      { text: "b", marks: [] },
      { text: "c", marks: ["bold"] },
    ]);
  });

  it("orders marks as bold, italic whatever the input order", () => {
    expect(
      splitMarks("ab", [
        { mark: "italic", start: 0, end: 2 },
        { mark: "bold", start: 0, end: 2 },
      ]),
    ).toEqual([{ text: "ab", marks: ["bold", "italic"] }]);
  });

  it("ignores a mark of an unknown kind and keeps its text", () => {
    const marks = [{ mark: "link", start: 0, end: 2, href: "javascript:alert(1)" }];
    expect(splitMarks("abc", marks as unknown as MarkSpan[])).toEqual([{ text: "abc", marks: [] }]);
  });

  it("loses no text when a range is empty, reversed or outside the text", () => {
    expect(
      splitMarks("abc", [
        { mark: "italic", start: 1, end: 1 },
        { mark: "italic", start: 2, end: 1 },
        { mark: "italic", start: 9, end: 12 },
        { mark: "bold", start: 2, end: 4_294_967_295 },
      ]),
    ).toEqual([
      { text: "ab", marks: [] },
      { text: "c", marks: ["bold"] },
    ]);
  });
});
