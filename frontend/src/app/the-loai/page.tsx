import type { Metadata } from "next";
import { GenreSky } from "../../components/demo/GenreSky";

export const metadata: Metadata = { title: "Thể loại — Tiểu Thuyết Vô Cực" };

/** Genres and lists = prototype genre.html, real API data (0.9 step 4). */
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
      </div>
      <GenreSky initial={initial} />
    </main>
  );
}
