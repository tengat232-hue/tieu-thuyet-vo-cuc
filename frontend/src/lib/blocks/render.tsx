import type { ReactNode } from "react";
import { splitMarks } from "./marks";
import type { Block, BlockDocument, Mark } from "./types";

function renderMarks(text: string, marks: Mark[], keyPrefix: string): ReactNode[] {
  return splitMarks(text, marks).map((seg, i) => {
    let node: ReactNode = seg.text;
    if (seg.italic) node = <em>{node}</em>;
    if (seg.bold) node = <strong>{node}</strong>;
    return <span key={`${keyPrefix}-${i}`}>{node}</span>;
  });
}

function renderQuote(text: string, marks: Mark[], id: string): ReactNode {
  const lines = text.split("\n");
  let offset = 0;
  return (
    <p>
      {lines.map((line, i) => {
        const lineMarks = marks
          .filter((m) => m.end > offset && m.start < offset + Array.from(line).length)
          .map((m) => ({
            ...m,
            start: Math.max(0, m.start - offset),
            end: Math.min(Array.from(line).length, m.end - offset),
          }));
        offset += Array.from(line).length + 1;
        return (
          <span key={`${id}-line-${i}`}>
            {i > 0 && <br />}
            {renderMarks(line, lineMarks, `${id}-${i}`)}
          </span>
        );
      })}
    </p>
  );
}

let warnedUnknown = false;

function renderBlock(block: Block): ReactNode {
  switch (block.type) {
    case "paragraph":
      return (
        <p key={block.id} id={`p-${block.id}`} data-pid={block.id}>
          {renderMarks(block.text ?? "", block.marks ?? [], block.id)}
        </p>
      );
    case "heading":
      return (
        <h2 key={block.id} id={`p-${block.id}`} data-pid={block.id}>
          {renderMarks(block.text ?? "", block.marks ?? [], block.id)}
        </h2>
      );
    case "quote":
      return (
        <blockquote key={block.id} id={`p-${block.id}`} data-pid={block.id}>
          {renderQuote(block.text ?? "", block.marks ?? [], block.id)}
        </blockquote>
      );
    case "scene_break":
      return <hr key={block.id} data-pid={block.id} aria-hidden="true" />;
    default:
      if (!warnedUnknown) {
        warnedUnknown = true;
        console.warn(`unknown block type skipped: ${block.type}`);
      }
      return null;
  }
}

/** React Server Component: block document -> semantic HTML, no client JS. */
export function ChapterContent({ doc }: { doc: BlockDocument }) {
  return <div className="chapter-content">{doc.blocks.map(renderBlock)}</div>;
}
