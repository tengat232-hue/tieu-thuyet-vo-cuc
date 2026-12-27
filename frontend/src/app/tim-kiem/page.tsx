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
      <SearchStories initial={q ?? ""} />
    </main>
  );
}
