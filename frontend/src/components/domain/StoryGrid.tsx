import { EmptyState } from "../ui/EmptyState";
import { ErrorState } from "../ui/ErrorState";
import { Skeleton } from "../ui/Skeleton";
import { StoryCard } from "./StoryCard";
import type { ListedStory, LoadError } from "./StoryParts";

type Props = { label: string; stories?: ListedStory[]; error?: LoadError; empty?: string };

export function StoryGrid({ label, stories, error, empty = "Chưa có truyện nào." }: Props) {
  if (error) return <ErrorState {...error} />;
  if (!stories) {
    return (
      <div aria-busy="true">
        <Skeleton lines={4} />
      </div>
    );
  }
  if (stories.length === 0) return <EmptyState title={empty} />;
  return (
    <ul aria-label={label} className="grid grid-cols-3 gap-4 sm:grid-cols-4 lg:grid-cols-6">
      {stories.map((story) => (
        <li key={story.id} className="min-w-0">
          <StoryCard story={story} />
        </li>
      ))}
    </ul>
  );
}
