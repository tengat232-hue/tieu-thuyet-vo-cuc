"use client";

import { useRef, useState, useSyncExternalStore, type KeyboardEvent, type MouseEvent, type ReactNode } from "react";
import { EmptyState } from "../ui/EmptyState";
import { ErrorState } from "../ui/ErrorState";
import { Select } from "../ui/Select";
import { Skeleton } from "../ui/Skeleton";
import type { LoadError } from "./StoryParts";

export type Column<Row> = {
  key: string;
  label: string;
  render: (row: Row) => ReactNode;
  sortBy?: (row: Row) => string | number | null;
  numeric?: boolean;
};
export type Filter = { key: string; label: string; options: { value: string; label: string }[] };
type Props<Row> = {
  caption: string;
  columns: Column<Row>[];
  rows: Row[] | undefined;
  rowKey: (row: Row) => string;
  filters?: Filter[];
  onOpen?: (row: Row) => void;
  error?: LoadError;
  empty?: string;
};

const CHANGED = "vocuc:address";

function watch(look: () => void) {
  window.addEventListener("popstate", look);
  window.addEventListener(CHANGED, look);
  return () => {
    window.removeEventListener("popstate", look);
    window.removeEventListener(CHANGED, look);
  };
}

function write(patch: Record<string, string | null>) {
  const query = new URLSearchParams(window.location.search);
  for (const [key, value] of Object.entries(patch)) {
    if (value === null) query.delete(key);
    else query.set(key, value);
  }
  const text = query.toString();
  window.history.replaceState(null, "", window.location.pathname + (text ? `?${text}` : "") + window.location.hash);
  window.dispatchEvent(new Event(CHANGED));
}

/** These keys of the address bar, and a way to change them. */
export function useAddress(keys: string[]): [Record<string, string>, (patch: Record<string, string | null>) => void] {
  const search = useSyncExternalStore(watch, () => window.location.search, () => "");
  const query = new URLSearchParams(search);
  const found = keys.flatMap((key): [string, string][] => {
    const value = query.get(key);
    return value === null ? [] : [[key, value]];
  });
  return [Object.fromEntries(found), write];
}

const order = new Intl.Collator("vi");

function sorted<Row>(rows: Row[], sortBy: (row: Row) => string | number | null, sign: number): Row[] {
  return [...rows].sort((a, b) => {
    const [left, right] = [sortBy(a), sortBy(b)];
    if (left === null || right === null) return sign * (Number(left === null) - Number(right === null));
    if (typeof left === "number" && typeof right === "number") return sign * (left - right);
    return sign * order.compare(String(left), String(right));
  });
}

export function DataTable<Row>({ caption, columns, rows, rowKey, filters = [], onOpen, error, empty = "Chưa có dữ liệu" }: Props<Row>) {
  const [address, change] = useAddress(["sap", ...filters.map(({ key }) => key)]);
  const [active, setActive] = useState<string | null>(null);
  const body = useRef<HTMLTableSectionElement>(null);

  const sap = address.sap ?? "";
  const down = sap.startsWith("-");
  const column = columns.find(({ key, sortBy }) => sortBy && key === (down ? sap.slice(1) : sap));
  const shown = rows && column?.sortBy ? sorted(rows, column.sortBy, down ? -1 : 1) : rows;
  const stop = shown?.some((row) => rowKey(row) === active) ? active : shown?.[0] && rowKey(shown[0]);

  const next = (key: string) => {
    if (column?.key !== key) return key;
    return down ? null : `-${key}`;
  };

  const press = (event: KeyboardEvent<HTMLTableRowElement>, row: Row, at: number) => {
    // A field inside the row keeps its keys.
    if (event.target !== event.currentTarget || !shown) return;
    if (event.key === "Enter") return onOpen?.(row);
    const last = shown.length - 1;
    const places: Partial<Record<string, number>> = { ArrowDown: Math.min(at + 1, last), ArrowUp: Math.max(at - 1, 0), Home: 0, End: last };
    const to = places[event.key];
    if (to === undefined) return;
    event.preventDefault();
    body.current?.rows[to]?.focus();
  };

  const click = (event: MouseEvent<HTMLTableRowElement>, row: Row) => {
    if (event.target instanceof Element && event.target.closest("a, button, input, select, textarea, label")) return;
    onOpen?.(row);
  };

  let content: ReactNode;
  if (error) content = <ErrorState {...error} />;
  else if (!shown) {
    content = (
      <div aria-busy="true">
        <Skeleton lines={5} />
      </div>
    );
  } else if (shown.length === 0) content = <EmptyState title={empty} />;
  else {
    content = (
      <div className="max-h-[70vh] overflow-auto border border-line">
        <table aria-label={caption} className="w-full border-separate border-spacing-0">
          <thead>
            <tr>
              {columns.map(({ key, label, sortBy }) => (
                <th
                  key={key}
                  scope="col"
                  className="sticky top-0 z-10 bg-surface p-2 text-left"
                  aria-sort={!sortBy ? undefined : column?.key !== key ? "none" : down ? "descending" : "ascending"}
                >
                  {sortBy ? (
                    <button type="button" className="min-h-11 min-w-11 font-semibold" onClick={() => change({ sap: next(key) })}>
                      {label} <span aria-hidden="true">{column?.key !== key ? "↕" : down ? "↓" : "↑"}</span>
                    </button>
                  ) : (
                    label
                  )}
                </th>
              ))}
            </tr>
          </thead>
          <tbody ref={body}>
            {shown.map((row, at) => (
              <tr
                key={rowKey(row)}
                tabIndex={rowKey(row) === stop ? 0 : -1}
                onFocus={() => setActive(rowKey(row))}
                onKeyDown={(event) => press(event, row, at)}
                onClick={(event) => click(event, row)}
              >
                {columns.map(({ key, render, numeric }) => (
                  <td key={key} className={`p-2 ${numeric ? "text-right" : ""}`}>
                    {render(row)}
                  </td>
                ))}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    );
  }

  return (
    <section aria-label={caption}>
      {filters.map(({ key, label, options }) => (
        <Select
          key={key}
          name={key}
          label={label}
          value={address[key] ?? ""}
          options={[{ value: "", label: "Tất cả" }, ...options]}
          onChange={(event) => change({ [key]: event.target.value || null })}
        />
      ))}
      {content}
    </section>
  );
}
