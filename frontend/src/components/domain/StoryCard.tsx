import { Cover } from "./Cover";
import { PenName, StoryFacts, StoryTitle, type ListedStory } from "./StoryParts";

type Props = { story: ListedStory; variant?: "grid" | "compact"; priority?: boolean };

export function StoryCard({ story, variant = "grid", priority }: Props) {
  return (
    <div className="relative min-w-0">
      <Cover id={story.id} title={story.title} cover={story.cover} sizes="(min-width: 1024px) 16vw, 33vw" priority={priority} />
      <StoryTitle story={story} />
      {variant === "compact" ? null : (
        <>
          <PenName story={story} />
          <StoryFacts story={story} />
        </>
      )}
    </div>
  );
}
