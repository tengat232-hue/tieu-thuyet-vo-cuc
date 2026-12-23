import fs from "node:fs";
import path from "node:path";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ChapterContent, type BlockDocument } from "./render";

const FIXTURE = "backend/crates/kernel/tests/fixtures/blocks/valid_chapter.json";
// Stryker runs the tests in a copy of frontend/ and sets the variable.
const repoRoot = process.env.VOCUC_REPO_ROOT ?? path.resolve(process.cwd(), "..");

/** One line per block of the fixture. */
const FIXTURE_HTML = [
  '<h2 id="p-h1">Chương 1: Người Ở Lại</h2>',
  '<p id="p-p1" data-pid="p1"><em>Trời vừa hửng sán</em>g, sương còn đọng trên mái ngói rêu phong của ngôi nhà cũ.</p>',
  '<p id="p-p2" data-pid="p2">Anh ấy <strong>— n</strong><strong><em>gười lạ — </em></strong><em>bước vào, </em>tay cầm một lá thư 😀 đã ố vàng.</p>',
  '<blockquote id="p-q1"><p><em>Ai ơi đừng bỏ ruộng hoang,<br/>Bao nhiêu tấc đất tấc vàng bấy nhiêu</em>.</p></blockquote>',
  '<hr data-pid="s1" aria-hidden="true"/>',
  '<p id="p-p3" data-pid="p3">Cô viết lên bảng: &lt;script&gt;alert(&#x27;xin chào&#x27;)&lt;/script&gt; &amp; &lt;b&gt;không&lt;/b&gt; phải HTML.</p>',
  '<p id="p-p_4" data-pid="p_4"><strong>Ỷ Thiên Đồ Long Ký</strong>, Đấu Phá Thương Khung, Quỷ Bí Chi Chủ — ba bộ truyện cô thích nhất.</p>',
  '<h2 id="p-A-9">Hồi kết</h2>',
  '<p id="p-zZ_-12345678" data-pid="zZ_-12345678"><strong><em>Hết.</em></strong></p>',
];

/** Renders blocks as they could arrive from outside: the types are not checked. */
function html(...blocks: object[]) {
  const complete = blocks.map((block) => ({ type: "paragraph", text: "x", marks: [], ...block }));
  const doc = { version: 1, blocks: complete } as unknown as BlockDocument;
  return renderToStaticMarkup(<ChapterContent doc={doc} />);
}

afterEach(() => vi.restoreAllMocks());

describe("ChapterContent", () => {
  it("renders the backend's fixture chapter to exactly this HTML", () => {
    const doc = JSON.parse(fs.readFileSync(path.join(repoRoot, FIXTURE), "utf8")) as BlockDocument;
    expect(renderToStaticMarkup(<ChapterContent doc={doc} />)).toBe(FIXTURE_HTML.join(""));
  });

  it("keeps leading, double and trailing newlines of a quote", () => {
    expect(html({ id: "q", type: "quote", text: "\na\n\nb\n" })).toBe(
      '<blockquote id="p-q"><p><br/>a<br/><br/>b<br/></p></blockquote>',
    );
  });

  it("escapes markup inside marks and quotes", () => {
    const text = '<img src=x onerror="alert(1)">\n</p>';
    const marks = [{ mark: "bold", start: 0, end: 30 }];
    expect(html({ id: "q", type: "quote", text, marks })).toBe(
      '<blockquote id="p-q"><p><strong>&lt;img src=x onerror=&quot;alert(1)&quot;&gt;</strong><br/>&lt;/p&gt;</p></blockquote>',
    );
  });

  it("shows the text of an unknown mark without the mark", () => {
    const marks = [{ mark: "link", start: 0, end: 1, href: "javascript:alert(1)" }];
    expect(html({ id: "a", marks })).toBe('<p id="p-a" data-pid="a">x</p>');
  });

  it("gives a repeated id to the first block only and keeps the text of both", () => {
    expect(html({ id: "a" }, { id: "a", text: "y" }, { id: "a", type: "scene_break", text: "" })).toBe(
      '<p id="p-a" data-pid="a">x</p><p>y</p><hr aria-hidden="true"/>',
    );
  });

  it.each(["", " a", "a ", "a b", '"><script>', "a\n", "ế"])("uses no id for the unsafe id %j", (id) => {
    expect(html({ id }, { id, type: "heading" }, { id, type: "quote" })).toBe(
      "<p>x</p><h2>x</h2><blockquote><p>x</p></blockquote>",
    );
  });

  it("reports each unknown block type once, on one line, over several renders", () => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    const blocks = [{ id: "a", type: "poll\nx" }, { id: "b", type: "constructor" }, { id: "c" }];
    expect(html(...blocks)).toBe('<p id="p-c" data-pid="c">x</p>');
    html(...blocks);
    expect(warn.mock.calls).toEqual([
      ['Chapter blocks of unknown type "poll\\nx" are not shown'],
      ['Chapter blocks of unknown type "constructor" are not shown'],
    ]);
  });
});
