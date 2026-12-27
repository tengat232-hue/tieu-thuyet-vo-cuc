import Link from "next/link";
import { demoBySlug } from "../../demo/data";
import type { CatalogStory } from "../../lib/api/studio";
import { Cover } from "./CoverArt";

/** Card for a real catalog row; generated art only when no cover exists. */
export function RealStoryCard({ story }: { story: CatalogStory }) {
  const demo = demoBySlug.get(story.slug);
  return (
    <Link className="card" href={`/truyen/${story.slug}`}>
      {story.coverUrl ? (
        // Cover bytes come from our own API; plain img keeps SVG covers simple.
        // eslint-disable-next-line @next/next/no-img-element
        <img className="cover-img" src={story.coverUrl} alt={`Bìa ${story.title}`} loading="lazy" />
      ) : demo ? (
        <Cover story={demo} />
      ) : (
        <div className="cover cover-fallback">
          <div className="ct">
            <small>{story.genre ?? "Truyện"}</small>
            <h3>{story.title}</h3>
            <span>{story.author}</span>
          </div>
        </div>
      )}
      <h3 className="t">{story.title}</h3>
      <div className="meta">{story.author}</div>
      <div className="rate">
        {story.genre ? `${story.genre} · ` : ""}
        {story.publishedChapterCount} chương
      </div>
    </Link>
  );
}
