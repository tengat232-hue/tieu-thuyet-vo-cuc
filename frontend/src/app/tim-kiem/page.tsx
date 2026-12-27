import type { Metadata } from "next";
import { SearchStories } from "../../components/demo/SearchStories";

export const metadata: Metadata = { title: "Tìm kiếm — Tiểu Thuyết Vô Cực" };

export default async function SearchPage({
  searchParams,
}: {
  searchParams: Promise<{ q?: string }>;
}) {
  const { q } = await searchParams;
  return (
    <main>
      <div className="g-hero">
        <div className="kicker">TÌM TRUYỆN</div>
        <h1>
          Tìm <em>truyện</em>
        </h1>
        <p>Gõ tên truyện hoặc tác giả, có dấu hay không dấu đều được.</p>
      </div>
      <SearchStories initial={q ?? ""} />
    </main>
  );
}
