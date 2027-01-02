import type { components } from "../../lib/api/schema";
import { formatCompact } from "../../lib/format/number";
import { EmptyState } from "../ui/EmptyState";
import { ErrorState } from "../ui/ErrorState";
import { Skeleton } from "../ui/Skeleton";
import { Cover } from "./Cover";
import { PenName, StoryTitle, type LoadError } from "./StoryParts";

type Kind = components["schemas"]["RankingKindDto"];
type Props = { kind: Kind; items?: components["schemas"]["RankingItemDto"][]; error?: LoadError };

const READS: Partial<Record<Kind, string>> = {
  weekly: "lượt đọc tuần này",
  monthly: "lượt đọc tháng này",
  all_time: "lượt đọc",
};

function movementText(movement: number | null): string {
  if (movement === null) return "Mới";
  if (movement === 0) return "giữ hạng";
  return movement > 0 ? `tăng ${movement} hạng` : `giảm ${-movement} hạng`;
}

export function RankingList({ kind, items, error }: Props) {
  if (error) return <ErrorState {...error} />;
  if (!items) {
    return (
      <div aria-busy="true">
        <Skeleton lines={5} />
      </div>
    );
  }
  if (items.length === 0) return <EmptyState title="Chưa có truyện nào." />;
  const reads = READS[kind];
  return (
    <ol>
      {items.map(({ rank, movement, value, story }) => (
        <li key={story.id} className="relative flex gap-3 py-2">
          <span className="w-8 shrink-0 text-accent">{rank}</span>
          <div className="w-12 shrink-0">
            <Cover id={story.id} title={story.title} cover={story.cover} sizes="48px" />
          </div>
          <div className="min-w-0 flex-1">
            <StoryTitle story={story} />
            <PenName story={story} />
            <p className="text-sm text-text-2">
              {movementText(movement)}
              {reads ? ` · ${formatCompact(value)} ${reads}` : null}
            </p>
          </div>
        </li>
      ))}
    </ol>
  );
}
