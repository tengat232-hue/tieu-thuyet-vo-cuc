import { Fragment, type ReactNode } from "react";
import type { components } from "@/lib/api/schema";
import { splitMarks, type MarkSpan } from "./marks";

type Block = {
  id: string;
  type: "paragraph" | "heading" | "quote" | "scene_break";
  text: string;
  marks: MarkSpan[];
};

/** The block document of ADR-008. The generated API type has the same shape with untyped blocks. */
export type BlockDocument = { version: 1; blocks: Block[] };

const TAGS = { bold: "strong", italic: "em" } as const;

/** The id alphabet of the backend (`ParagraphId`). */
const SAFE_ID = /^[\w-]+$/;

const reportedTypes = new Set<string>();

function reportUnknownType(type: string) {
  if (reportedTypes.has(type)) return;
  reportedTypes.add(type);
  console.warn(`Chapter blocks of unknown type ${JSON.stringify(type)} are not shown`);
}

function withLineBreaks(text: string): ReactNode {
  return text.split("\n").map((line, index) => (
    <Fragment key={index}>
      {index > 0 && <br />}
      {line}
    </Fragment>
  ));
}

function inline({ text, marks }: Block, content: (text: string) => ReactNode = (plain) => plain) {
  return splitMarks(text, marks).map((segment, index) => (
    <Fragment key={index}>
      {segment.marks.reduceRight((child, mark) => {
        const Tag = TAGS[mark];
        return <Tag>{child}</Tag>;
      }, content(segment.text))}
    </Fragment>
  ));
}

/** `pid` is undefined when the block's id cannot be used: the block then has no anchor. */
function renderBlock(block: Block, pid: string | undefined) {
  const domId = pid && `p-${pid}`;
  switch (block.type) {
    case "paragraph":
      return (
        <p id={domId} data-pid={pid}>
          {inline(block)}
        </p>
      );
    case "heading":
      return <h2 id={domId}>{inline(block)}</h2>;
    case "quote":
      return (
        <blockquote id={domId}>
          <p>{inline(block, withLineBreaks)}</p>
        </blockquote>
      );
    case "scene_break":
      return <hr data-pid={pid} aria-hidden="true" />;
    default:
      reportUnknownType(block.type);
      return null;
  }
}

/**
 * A chapter as React elements, for server components. The text comes from strangers:
 * it only ever becomes text nodes, which React escapes.
 */
export function ChapterContent({ doc }: { doc: components["schemas"]["BlockDocument"] }) {
  const usedIds = new Set<string>();
  // The backend validates every document before it stores it.
  const blocks = doc.blocks as Block[];
  return (
    <>
      {blocks.map((block, index) => {
        const usable = SAFE_ID.test(block.id) && !usedIds.has(block.id);
        usedIds.add(block.id);
        return <Fragment key={index}>{renderBlock(block, usable ? block.id : undefined)}</Fragment>;
      })}
    </>
  );
}
