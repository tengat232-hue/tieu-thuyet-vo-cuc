import { TimeAgo } from "../../lib/format/TimeAgo";
import { Cover } from "./Cover";
import { PenName, StoryFacts, StoryTitle, type ListedStory } from "./StoryParts";

export function StoryRow({ story }: { story: ListedStory }) {
  return (
    <div className="relative flex gap-3 py-3">
      <div className="w-18 shrink-0">
        <Cover id={story.id} title={story.title} cover={story.cover} sizes="72px" />
      </div>
      <div className="min-w-0 flex-1">
        <StoryTitle story={story} />
        <PenName story={story} />
        <StoryFacts story={story} />
        <p className="text-sm text-text-2">
          <TimeAgo at={story.lastChapterAt} />
        </p>
      </div>
    </div>
  );
}
