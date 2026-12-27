import type { Metadata } from "next";
import { Bookshelf } from "../../components/demo/Bookshelf";
import { DemoMark } from "../../components/domain/StoryCard";

export const metadata: Metadata = { title: "Tủ sách — Tiểu Thuyết Vô Cực" };

/** Bookshelf = prototype bookshelf.html, only the 5 most recently read. */
export default function BookshelfPage() {
  return (
    <main>
      <div className="wrap">
        <div className="s-hero">
          <div className="kicker">TỦ SÁCH CỦA BẠN · 5 CUỐN ĐỌC GẦN ĐÂY</div>
          <h1>
            Kệ sách <em>của riêng bạn</em>
          </h1>
          <p>
            Gáy sách vàng dần theo tiến độ đọc. Rê chuột để rút một cuốn ra. <DemoMark />
          </p>
        </div>
        <Bookshelf />
      </div>
    </main>
  );
}
