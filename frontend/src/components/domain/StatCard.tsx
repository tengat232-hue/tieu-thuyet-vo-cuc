import { formatNumber } from "../../lib/format/number";
import { Skeleton } from "../ui/Skeleton";

type Props = { label: string; value: number | null | undefined; previous?: number | null };

function change(value: number, previous: number): string {
  const percent = Math.round(((value - previous) / previous) * 100);
  if (percent === 0) return "không đổi so với kỳ trước";
  return `${percent > 0 ? "tăng" : "giảm"} ${formatNumber(Math.abs(percent))}% so với kỳ trước`;
}

export function StatCard({ label, value, previous }: Props) {
  return (
    <div className="border border-line bg-surface p-4" aria-busy={value === undefined ? true : undefined}>
      <p className="text-text-2">{label}</p>
      {value === undefined ? <Skeleton /> : <p className="text-2xl">{value === null ? "không có dữ liệu" : formatNumber(value)}</p>}
      {typeof value === "number" && typeof previous === "number" ? <p className="text-sm">{change(value, previous)}</p> : null}
    </div>
  );
}
