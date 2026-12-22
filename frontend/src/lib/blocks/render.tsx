import { Fragment, type ReactNode } from "react";
import { splitMarks, type MarkSpan } from "./marks";

export type BlockType = "paragraph" | "heading" | "quote" | "scene_break";

export interface Block {
  id: string;
  type: BlockType;
  text: string;
  marks: MarkSpan[];
}

export interface BlockDocument {
  version: number;
  blocks: Block[];
}

function renderWithLineBreaks(text: string, preserveNewlines: boolean, keyPrefix: string): ReactNode {
  if (!preserveNewlines || !text.includes("\n")) return text;
  const parts = text.split("\n");
  return parts.map((part, idx) => (
    <Fragment key={`${keyPrefix}-${idx}`}>
      {idx > 0 ? <br /> : null}
      {part}
    </Fragment>
  ));
}

function renderInline(block: Block, preserveNewlines: boolean): ReactNode {
  const segs = splitMarks(block.text, block.marks);
  return segs.map((seg, idx) => {
    const key = `${block.id}-${idx}`;
    let node: ReactNode = renderWithLineBreaks(seg.text, preserveNewlines, key);
    if (seg.marks.includes("italic")) node = <em>{node}</em>;
    if (seg.marks.includes("bold")) node = <strong>{node}</strong>;
    return <Fragment key={key}>{node}</Fragment>;
  });
}

export function ChapterContent({ doc }: { doc: BlockDocument }) {
  const seenUnknown = new Set<string>();
  return (
    <>
      {doc.blocks.map((block) => {
        const domId = `p-${block.id}`;
        switch (block.type) {
          case "paragraph":
            return (
              <p key={block.id} id={domId} data-pid={block.id}>
                {renderInline(block, false)}
              </p>
            );
          case "heading":
            return (
              <h2 key={block.id} id={domId}>
                {renderInline(block, false)}
              </h2>
            );
          case "quote":
            return (
              <blockquote key={block.id} id={domId}>
                <p>{renderInline(block, true)}</p>
              </blockquote>
            );
          case "scene_break":
            return <hr key={block.id} data-pid={block.id} aria-hidden="true" />;
          default: {
            const kind = String(block.type);
            if (!seenUnknown.has(kind)) {
              seenUnknown.add(kind);
              console.warn(`Unknown block type skipped: ${kind}`);
            }
            return null;
          }
        }
      })}
    </>
  );
}
