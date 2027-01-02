import { formatCompact, formatNumber } from "../../lib/format/number";
import { EmptyState } from "../ui/EmptyState";
import { ErrorState } from "../ui/ErrorState";
import { Skeleton } from "../ui/Skeleton";
import type { LoadError } from "./StoryParts";

type Series = { name: string; values: (number | null)[] };
type Props = {
  title: string;
  labels: string[];
  series?: Series[];
  incomplete?: number;
  whole?: boolean;
  format?: (n: number) => string;
  error?: LoadError;
};

const MOST_LINES = 6;

/** The lines of the axis: the smallest step of 1, 2 or 5 × 10ᵏ that needs at most 6 lines. */
export function niceTicks(max: number, whole = true): number[] {
  if (!whole && max <= 0) return [0, 1];
  for (let k = whole ? 0 : Math.floor(Math.log10(max)) - 1; ; k++) {
    for (const digit of [1, 2, 5]) {
      const step = digit * 10 ** k;
      const above = Math.ceil(Number((max / step).toPrecision(12)));
      if (above + 1 > MOST_LINES) continue;
      const lines = Math.max(above, whole ? Math.ceil(4 / step) : 1);
      return Array.from({ length: lines + 1 }, (_, i) => Number((i * step).toPrecision(12)));
    }
  }
}

const LEFT = 64;
const RIGHT = 632;
const TOP = 12;
const BOTTOM = 210;
const COLOURS = ["var(--c-action)", "var(--c-accent)", "var(--c-danger)"];
const round = (n: number) => Math.round(n * 100) / 100;

/** First and last place of each unbroken stretch. */
function stretches(values: (number | null)[]): [number, number][] {
  const found: [number, number][] = [];
  values.forEach((value, i) => {
    if (value === null) return;
    const open = found.at(-1);
    if (open && open[1] === i - 1) open[1] = i;
    else found.push([i, i]);
  });
  return found;
}

export function LineChart({ title, labels, series, incomplete = 0, whole = true, format, error }: Props) {
  if (error) return <ErrorState {...error} />;
  if (!series) {
    return (
      <div aria-busy="true">
        <Skeleton lines={5} />
      </div>
    );
  }
  const numbers = series.flatMap(({ values }) => values.filter((value) => value !== null));
  if (numbers.length === 0) return <EmptyState title="Chưa có dữ liệu" />;

  const ticks = niceTicks(Math.max(...numbers), whole);
  const top = ticks[ticks.length - 1];
  const x = (i: number) => round(LEFT + (i * (RIGHT - LEFT)) / Math.max(labels.length - 1, 1));
  const y = (value: number) => round(BOTTOM - (value * (BOTTOM - TOP)) / top);
  const everyLabel = Math.ceil(labels.length / 6);
  const complete = labels.length - 1 - incomplete;

  return (
    <figure className="relative">
      {series.length > 1 ? (
        <p className="flex flex-wrap gap-4 text-sm">
          {series.map(({ name }, at) => (
            <span key={at} className="border-b-4" style={{ borderColor: COLOURS[at % COLOURS.length] }}>
              {name}
            </span>
          ))}
        </p>
      ) : null}
      <svg viewBox="0 0 640 240" className="w-full" aria-hidden="true">
        {ticks.map((tick) => (
          <g key={tick}>
            <line data-tick={tick} x1={LEFT} x2={RIGHT} y1={y(tick)} y2={y(tick)} stroke="var(--c-line)" />
            <text x={LEFT - 8} y={y(tick) + 4} textAnchor="end" fontSize="12" fill="var(--c-text-2)">
              {(format ?? formatCompact)(tick)}
            </text>
          </g>
        ))}
        {labels.map((label, i) =>
          i % everyLabel === 0 ? (
            <text key={i} x={x(i)} y={BOTTOM + 20} textAnchor="middle" fontSize="12" fill="var(--c-text-2)">
              {label}
            </text>
          ) : null,
        )}
        {series.map(({ values }, at) => {
          const draw = (from: number, to: number, dashed: boolean) => {
            if (to <= from) return null;
            const points = values.slice(from, to + 1).map((value, i) => `${x(from + i)} ${y(value ?? 0)}`);
            return <path key={`${from}-${dashed}`} d={`M${points.join("L")}`} strokeDasharray={dashed ? "5 5" : undefined} />;
          };
          const colour = COLOURS[at % COLOURS.length];
          return (
            <g key={at} data-series={at} fill="none" stroke={colour} strokeWidth="2">
              {stretches(values).map(([from, to]) =>
                from === to ? (
                  <circle key={from} data-alone="" cx={x(from)} cy={y(values[from] ?? 0)} r="3" fill={colour} />
                ) : (
                  [draw(from, Math.min(to, complete), false), draw(Math.max(from, complete), to, true)]
                ),
              )}
            </g>
          );
        })}
      </svg>
      <div className="ui-sr-only">
        <table aria-label={title}>
          <thead>
            <tr>
              <td />
              {series.map(({ name }, at) => (
                <th key={at} scope="col">
                  {name}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {labels.map((label, i) => (
              <tr key={i}>
                <th scope="row">{label}</th>
                {series.map(({ values }, at) => {
                  const value = values[i] ?? null;
                  return <td key={at}>{value === null ? "không có dữ liệu" : (format ?? formatNumber)(value)}</td>;
                })}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </figure>
  );
}
