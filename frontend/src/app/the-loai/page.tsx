import type { Metadata } from "next";
import { GenreSky } from "../../components/demo/GenreSky";
import { DemoMark } from "../../components/domain/StoryCard";

export const metadata: Metadata = { title: "Thể loại — Tiểu Thuyết Vô Cực" };

/** Genres and lists = prototype genre.html (constellation). Sample data only:
 * the API has no genre endpoint yet, hence the "Dữ liệu mẫu" mark. */
export default async function GenresPage({
  searchParams,
}: {
  searchParams: Promise<{ "the-loai"?: string }>;
}) {
  const { "the-loai": initial } = await searchParams;
  return (
    <main>
      <div className="g-hero">
        <div className="kicker">BẢN ĐỒ THƯ VIỆN</div>
        <h1>
          Chòm sao <em>thể loại</em>
        </h1>
        <p>Mỗi ngôi sao là một thể loại — sao càng lớn, truyện càng nhiều. Bấm vào sao để lọc.</p>
        <p style={{ marginTop: 14 }}>
          <DemoMark />
        </p>
      </div>
      <GenreSky initial={initial} />
    </main>
  );
}
