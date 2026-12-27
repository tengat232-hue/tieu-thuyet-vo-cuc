import Link from "next/link";
import type { DemoStory } from "../../demo/data";
import { Cover } from "./CoverArt";

/** Story card shared by home, genres, story and bookshelf (FE-02 frame). */
export function StoryCard({ story, chapters }: { story: DemoStory; chapters?: number }) {
  return (
    <Link className="card" href={`/truyen/${story.slug}`}>
      <Cover story={story} />
      <h3 className="t">{story.title}</h3>
      <div className="meta">{story.author}</div>
      <div className="rate">
        ★ {story.rating} · {story.reads} lượt đọc
        {chapters !== undefined ? ` · ${chapters} chương` : ""}
      </div>
    </Link>
  );
}

export function DemoMark() {
  return <span className="demo-mark">Dữ liệu mẫu</span>;
}
