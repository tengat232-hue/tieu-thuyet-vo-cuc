import Link from "next/link";
import type { StoryNumber } from "../../lib/api/community";
import type { CatalogStory } from "../../lib/api/studio";
import { formatRating, formatReads } from "../../lib/format";
import { Cover } from "./CoverArt";

/** Card for a real catalog row (genres, search): same drawn cover art as
 * Home when no cover was uploaded, same API rating/reads everywhere. */
export function RealStoryCard({ story, numbers }: { story: CatalogStory; numbers?: StoryNumber }) {
  return (
    <Link className="card" href={`/truyen/${story.slug}`}>
      <Cover story={story} />
      <h3 className="t">{story.title}</h3>
      <div className="meta">{story.author}</div>
      <div className="rate">
        ★ {formatRating(numbers?.ratingAverage)} · {formatReads(numbers?.reads ?? 0)} lượt đọc ·{" "}
        {story.publishedChapterCount} chương
      </div>
    </Link>
  );
}
