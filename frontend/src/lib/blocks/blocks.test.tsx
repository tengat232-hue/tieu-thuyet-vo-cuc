import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { splitMarks } from "./marks";
import { ChapterContent } from "./render";
import type { BlockDocument } from "./types";

const doc = (blocks: BlockDocument["blocks"]): BlockDocument => ({ version: 1, blocks });

describe("render", () => {
  it("paragraph_id", () => {
    const html = renderToStaticMarkup(
      <ChapterContent doc={doc([{ id: "a1", type: "paragraph", text: "Xin chào", marks: [] }])} />,
    );
    expect(html).toContain('<p id="p-a1" data-pid="a1">');
  });
  it("heading_quote_scene_break", () => {
    const html = renderToStaticMarkup(
      <ChapterContent
        doc={doc([
          { id: "h", type: "heading", text: "Chương 1", marks: [] },
          { id: "q", type: "quote", text: "Đạo khả đạo", marks: [] },
          { id: "s", type: "scene_break" },
        ])}
      />,
    );
    expect(html).toContain('<h2 id="p-h"');
    expect(html).toContain('<blockquote id="p-q"');
    expect(html).toContain('<hr data-pid="s" aria-hidden="true"/>');
  });
  it("escapes_html", () => {
    const html = renderToStaticMarkup(
      <ChapterContent
        doc={doc([{ id: "x", type: "paragraph", text: "<script>alert(1)</script> &", marks: [] }])}
      />,
    );
    expect(html).not.toContain("<script>");
    expect(html).toContain("&lt;script&gt;");
  });
  it("unknown_type_skipped", () => {
    const html = renderToStaticMarkup(
      <ChapterContent doc={doc([{ id: "u", type: "video", text: "x", marks: [] }])} />,
    );
    expect(html).not.toContain("video");
  });
  it("quote_newlines_br", () => {
    const html = renderToStaticMarkup(
      <ChapterContent doc={doc([{ id: "q", type: "quote", text: "dòng một\ndòng hai", marks: [] }])} />,
    );
    expect(html).toContain("<br/>");
  });
});

describe("marks", () => {
  it("codepoint_offsets_vietnamese", () => {
    const segs = splitMarks("Tiểu Thuyết", [{ mark: "bold", start: 0, end: 4 }]);
    expect(segs[0]).toEqual({ text: "Tiểu", bold: true, italic: false });
  });
  it("emoji_before_mark", () => {
    const segs = splitMarks("🔥Tiểu", [{ mark: "bold", start: 1, end: 5 }]);
    expect(segs[1].text).toBe("Tiểu");
    expect(segs[1].bold).toBe(true);
  });
  it("overlap_bold_italic_valid", () => {
    const segs = splitMarks("abcdefgh", [
      { mark: "bold", start: 0, end: 5 },
      { mark: "italic", start: 3, end: 8 },
    ]);
    expect(segs.map((s) => s.text).join("")).toBe("abcdefgh");
    expect(segs.some((s) => s.bold && s.italic)).toBe(true);
  });
});
