import type { Metadata } from "next";
import { RankingsPage } from "../../components/demo/RankingsPage";

export const metadata: Metadata = { title: "Bảng xếp hạng — Tiểu Thuyết Vô Cực" };

export default function RankingsRoute() {
  return (
    <main>
      <RankingsPage />
    </main>
  );
}
