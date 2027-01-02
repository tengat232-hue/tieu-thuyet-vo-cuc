import type { ReactNode } from "react";
import { ReaderControls } from "./ReaderControls";

/** The two bars over the text. They work as links without any script. */
export function ReaderBars({
  storyPath,
  storyTitle,
  number,
  prev,
  next,
  settings,
}: {
  storyPath: string;
  storyTitle: string;
  number: number;
  prev?: number | null;
  next?: number | null;
  settings: ReactNode;
}) {
  const toPrev = prev ? `${storyPath}/chuong-${prev}` : null;
  const toNext = next ? `${storyPath}/chuong-${next}` : null;
  return (
    <>
      <nav aria-label="Thanh đọc" className="reader-bar reader-top">
        <a href={storyPath} className="reader-story">
          {storyTitle}
        </a>
        <a href={storyPath} className="reader-tool" data-reader-list="">
          Mục lục
        </a>
        {settings}
      </nav>
      <nav aria-label="Chuyển chương" className="reader-bar reader-bottom">
        {toPrev ? (
          <a href={toPrev} rel="prev" className="reader-tool">
            Chương trước
          </a>
        ) : (
          <span />
        )}
        <div role="progressbar" aria-label="Đã đọc" aria-valuenow={0} className="reader-progress" />
        {toNext ? (
          <a href={toNext} rel="next" className="reader-tool">
            Chương sau
          </a>
        ) : (
          <span />
        )}
      </nav>
      <ReaderControls storyPath={storyPath} number={number} toPrev={toPrev} toNext={toNext} />
    </>
  );
}
