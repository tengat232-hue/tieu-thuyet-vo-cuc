"use client";

import { useEffect, useRef, useState } from "react";
import { Button } from "../../components/ui/Button";
import { ErrorState } from "../../components/ui/ErrorState";
import { LoadMore } from "../../components/ui/LoadMore";
import { Sheet } from "../../components/ui/Sheet";
import { browserApi } from "../../lib/api/browser";
import type { ApiError } from "../../lib/api/errors";
import type { components } from "../../lib/api/schema";

type Row = components["schemas"]["ChapterRowDto"];
type List = { rows: Row[]; cursor: string | null };

/** One page more, or, with `until`, as many as are needed to reach that chapter. */
async function loadMore(slug: string, { rows, cursor }: List, until?: number): Promise<List | ApiError> {
  do {
    const query = cursor ? { limit: 1000, cursor } : { limit: 1000 };
    const result = await browserApi.get("/api/v1/stories/{slug}/chapters", { slug }, { query });
    if (!result.ok) return result.error;
    rows = [...rows, ...result.data.items];
    cursor = result.data.nextCursor;
  } while (cursor && until !== undefined && !rows.some(({ number }) => number === until));
  return { rows, cursor };
}

const EMPTY: List = { rows: [], cursor: null };

type State = { list?: List; error?: ApiError };

const taken = (before: State, result: List | ApiError): State =>
  "rows" in result ? { list: result } : { ...before, error: result };

export default function ChapterSheet({
  open,
  onClose,
  storyPath,
  current,
}: {
  open: boolean;
  onClose: () => void;
  storyPath: string;
  current: number;
}) {
  const [{ list, error }, setState] = useState<State>({});
  const [round, setRound] = useState(0);
  const here = useRef<HTMLAnchorElement>(null);
  const slug = storyPath.slice("/truyen/".length);

  useEffect(() => {
    let gone = false;
    void loadMore(slug, EMPTY, current).then((result) => {
      if (!gone) setState((before) => taken(before, result));
    });
    return () => {
      gone = true;
    };
  }, [slug, current, round]);

  const loaded = list !== undefined;
  useEffect(() => {
    if (open && loaded) here.current?.scrollIntoView({ block: "center" });
  }, [open, loaded]);

  const retry = () => {
    setState({ list });
    if (!list) setRound(round + 1);
  };

  return (
    <Sheet open={open} onClose={onClose} title="Mục lục">
      <form
        className="reader-goto"
        onSubmit={(event) => {
          event.preventDefault();
          location.assign(`${storyPath}/chuong-${Number(new FormData(event.currentTarget).get("number"))}`);
        }}
      >
        <input type="number" name="number" aria-label="Số chương" min={1} max={100000} step={1} required className="ui-input" />
        <Button type="submit">Đi</Button>
      </form>
      {!list && !error && <p aria-busy="true">Đang tải mục lục…</p>}
      {list?.rows.length === 0 && <p>Chưa có chương nào.</p>}
      {list && (
        <ol className="reader-list">
          {list.rows.map(({ id, number, title }) => (
            <li key={id}>
              <a
                href={`${storyPath}/chuong-${number}`}
                ref={number === current ? here : undefined}
                aria-current={number === current ? "page" : undefined}
              >
                {`Chương ${number}: ${title}`}
              </a>
            </li>
          ))}
        </ol>
      )}
      {error && <ErrorState message={error.message} requestId={error.requestId} onRetry={retry} />}
      {list && !error && (
        <LoadMore
          hasMore={list.cursor !== null}
          onLoad={async () => {
            const result = await loadMore(slug, list);
            setState((before) => taken(before, result));
          }}
        />
      )}
    </Sheet>
  );
}
