// Acceptance test for CN-02 (verse on the page, #285, and typed blocks, #247).
// Written by claude-test-author (ADR-048). PROTECTED: installed from acceptance/packs/CN-02/.
import fs from "node:fs";
import path from "node:path";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, expectTypeOf, it } from "vitest";
import type { components } from "@/lib/api/schema";
import { ChapterContent } from "./render";

type Document = components["schemas"]["BlockDocument"];
type Block = Document["blocks"][number];

const root = process.env.VOCUC_REPO_ROOT ?? path.resolve(process.cwd(), "..");

function page(...blocks: Block[]): string {
  return renderToStaticMarkup(<ChapterContent doc={{ version: 1, blocks }} />);
}

describe("verse", () => {
  it("line_breaks_are_shown", () => {
    const text = "Trăm năm trong cõi người ta,\nChữ tài <b>chữ mệnh</b>\nkhéo là ghét nhau.";
    const lines = "Trăm năm trong cõi người ta,<br/>Chữ tài &lt;b&gt;chữ mệnh&lt;/b&gt;<br/>khéo là ghét nhau.";
    expect(page({ id: "p1", type: "paragraph", text, marks: [] })).toBe(`<p id="p-p1" data-pid="p1">${lines}</p>`);
    expect(page({ id: "q1", type: "quote", text, marks: [] })).toBe(
      `<blockquote id="p-q1"><p>${lines}</p></blockquote>`,
    );
  });

  it("marks_go_across_lines", () => {
    // "b" and "c" are bold; the line break between them counts as one character.
    const marks: Block["marks"] = [{ mark: "bold", start: 1, end: 4 }];
    expect(page({ id: "p1", type: "paragraph", text: "ab\ncd", marks })).toBe(
      '<p id="p-p1" data-pid="p1">a<strong>b<br/>c</strong>d</p>',
    );
  });

  it("imported_text_keeps_its_lines", () => {
    const file = path.join(root, "testdata/vectors/blocks.from_plain_text.json");
    const { cases } = JSON.parse(fs.readFileSync(file, "utf8")) as {
      cases: { name: string; expected_blocks: Block[]; expected_error_path: string | null }[];
    };
    const good = cases.filter((c) => c.expected_error_path === null);
    expect(good.length).toBeGreaterThanOrEqual(12);
    for (const { name, expected_blocks: blocks } of good) {
      const breaks = blocks.reduce((sum, block) => sum + block.text.split("\n").length - 1, 0);
      expect(page(...blocks).match(/<br\/>/g)?.length ?? 0, name).toBe(breaks);
    }
  });
});

describe("blocks", () => {
  it("are_typed_without_a_cast", () => {
    // `tsc` checks these lines, vitest runs the rest.
    expectTypeOf<Block["type"]>().toEqualTypeOf<"paragraph" | "heading" | "quote" | "scene_break">();
    expectTypeOf<Block["marks"][number]["mark"]>().toEqualTypeOf<"bold" | "italic">();
    expectTypeOf<Block["text"]>().toEqualTypeOf<string>();
    const source = fs
      .readFileSync(path.join(root, "frontend/src/lib/blocks/render.tsx"), "utf8")
      .replace(/\/\*[\s\S]*?\*\/|\/\/.*/g, "");
    expect(source).toContain('components["schemas"]');
    expect(source).not.toMatch(/\bas\s+(?!const\b)|@ts-|\bany\b/);
  });
});
