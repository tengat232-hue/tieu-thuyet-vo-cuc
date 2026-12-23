import { ChapterContent } from "@/lib/blocks/render";
import type { BlockDocument } from "@/lib/blocks/types";

const doc: BlockDocument = {
  version: 1,
  blocks: [
    { id: "h1", type: "heading", text: "Chương 1 — Vòng Vô Cực", marks: [] },
    {
      id: "p1",
      type: "paragraph",
      text: "Đêm ấy, trên đỉnh Vô Cực Phong, gió thổi qua những tán tùng già như tiếng ai gảy một dây đàn đã đứt từ nghìn năm trước. Lâm Vô Cực đứng lặng, tay nắm chặt thanh kiếm gãy, mắt nhìn xuống biển mây cuồn cuộn dưới chân.",
      marks: [{ mark: "bold", start: 46, end: 59 }],
    },
    {
      id: "p2",
      type: "paragraph",
      text: "Ba năm trước, hắn là thiên tài của Thanh Vân Tông. Ba năm sau, hắn chỉ còn là một phế nhân bị trục xuất, kinh mạch đứt đoạn, tu vi tan biến. Nhưng chính trong đêm tối nhất của đời mình, hắn đã nhìn thấy vòng tròn ấy — một vòng vô cực xoay chậm giữa hư không, không đầu, không cuối.",
      marks: [{ mark: "italic", start: 196, end: 210 }],
    },
    {
      id: "q1",
      type: "quote",
      text: "Đạo sinh nhất, nhất sinh nhị,\nnhị sinh tam, tam sinh vạn vật.",
      marks: [],
    },
    {
      id: "p3",
      type: "paragraph",
      text: "Giọng nói ấy không đến từ đâu cả, mà vang lên từ chính trong huyết mạch của hắn. Từng giọt máu như sôi lên, từng sợi kinh mạch đứt đoạn bắt đầu nối lại bằng những sợi chỉ vàng mỏng như tơ trời.",
      marks: [],
    },
    { id: "s1", type: "scene_break" },
    {
      id: "p4",
      type: "paragraph",
      text: "Ở dưới chân núi, chuông của Thanh Vân Tông bỗng ngân lên chín tiếng. Chín tiếng chuông chỉ vang khi tông môn có đại sự — hoặc khi một truyền thuyết tưởng đã chết, đang sống lại.",
      marks: [{ mark: "bold", start: 86, end: 97 }],
    },
    {
      id: "p5",
      type: "paragraph",
      text: "Lâm Vô Cực mở mắt. Trong đáy mắt hắn, một vòng vô cực màu vàng kim xoay tròn, nuốt trọn cả bầu trời sao. Hắn khẽ nói, giọng nhẹ như gió thoảng qua đỉnh núi: “Ba năm nợ, hôm nay bắt đầu tính.”",
      marks: [{ mark: "italic", start: 143, end: 175 }],
    },
  ],
};

export default function DemoChapterPage() {
  return (
    <main className="reader">
      <p className="reader-kicker">Vô Cực Kiếm Tôn · demo renderer M0-14</p>
      <ChapterContent doc={doc} />
      <p className="reader-end">— hết chương —</p>
      <style>{`
        .reader { max-width: 42rem; margin: 0 auto; padding: 3rem 1.25rem 5rem; }
        .reader-kicker { font-family: ui-monospace, monospace; font-size: .75rem; letter-spacing: .18em; text-transform: uppercase; color: #8a6d1f; text-align: center; }
        .chapter-content { font-family: "Noto Serif", Georgia, serif; font-size: 1.125rem; line-height: 1.9; color: #14181b; }
        .chapter-content h2 { font-family: "Instrument Serif", Georgia, serif; font-weight: 400; font-size: 2.25rem; line-height: 1.2; text-align: center; margin: 1.5rem 0 2.5rem; color: #0b2230; }
        .chapter-content p { margin: 0 0 1.4em; text-align: justify; hyphens: auto; }
        .chapter-content > p:first-of-type::first-letter { font-family: "Instrument Serif", Georgia, serif; font-size: 3.4em; float: left; line-height: .82; padding: .06em .12em 0 0; color: #b98a2e; }
        .chapter-content blockquote { margin: 2em 1.5em; padding-left: 1.25em; border-left: 2px solid #b98a2e; font-style: italic; color: #0b5a68; }
        .chapter-content blockquote p { margin: 0; text-align: left; }
        .chapter-content hr { display: block; height: 1.6em; border: 0; text-align: center; margin: 2.5em 0; }
        .chapter-content hr::after { content: "∞"; color: #b98a2e; font-size: 1.4rem; letter-spacing: .6em; }
        .reader-end { text-align: center; color: #8a6d1f; font-style: italic; margin-top: 3rem; }
      `}</style>
    </main>
  );
}
