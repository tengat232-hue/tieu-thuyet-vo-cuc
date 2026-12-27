import Link from "next/link";
import { formatRating, formatReads } from "../../lib/format";
import { Cover, type StoryView } from "./CoverArt";

/** Story card shared by home, genres, story and bookshelf (FE-02 frame).
 * Rating/reads are the API's numbers, the same on every screen. */
export function StoryCard({ story, chapters }: { story: StoryView; chapters?: number }) {
  return (
    <Link className="card" href={`/truyen/${story.slug}`}>
      <Cover story={story} />
      <h3 className="t">{story.title}</h3>
      <div className="meta">{story.author}</div>
      <div className="rate">
        ★ {formatRating(story.ratingAverage)} · {formatReads(story.reads ?? 0)} lượt đọc
        {chapters !== undefined ? ` · ${chapters} chương` : ""}
      </div>
    </Link>
  );
}

export function DemoMark() {
  return <span className="demo-mark">Dữ liệu mẫu</span>;
}
