import type { components } from "../../lib/api/schema";
import { formatNumber, formatRating } from "../../lib/format/number";
import { AppLink } from "../layout/AppLink";

export type ListedStory = components["schemas"]["ListedStoryDto"];
export type LoadError = { message: string; requestId?: string; onRetry?: () => void };

const PROGRESS = new Map([
  ["ongoing", "Đang ra"],
  ["completed", "Hoàn thành"],
  ["hiatus", "Tạm ngưng"],
]);

/** The link covers the whole card, but its name is only the title. The card is `relative`. */
export function StoryTitle({ story }: { story: ListedStory }) {
  return (
    <AppLink
      href={`/truyen/${story.slug}`}
      dir="auto"
      className="block font-semibold wrap-anywhere text-text after:absolute after:inset-0"
    >
      {story.title}
    </AppLink>
  );
}

export function PenName({ story }: { story: ListedStory }) {
  return (
    <p className="text-sm text-text-2">
      <span className="wrap-anywhere">{story.author.penName}</span>
    </p>
  );
}

export function StoryFacts({ story }: { story: ListedStory }) {
  const progress = PROGRESS.get(story.progress);
  return (
    <p className="text-sm text-text-2">
      {story.ratingAvg === null ? null : (
        <>
          <span aria-hidden="true">★</span> {formatRating(story.ratingAvg)}{" · "}
        </>
      )}
      {formatNumber(story.publishedChapterCount)} chương{progress ? ` · ${progress}` : null}
    </p>
  );
}
