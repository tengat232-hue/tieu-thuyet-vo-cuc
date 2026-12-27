import type { Metadata } from "next";
import { Studio } from "../../components/demo/Studio";

export const metadata: Metadata = { title: "Studio tác giả — Tiểu Thuyết Vô Cực" };

/** Studio = prototype author-studio.html, wired to the real API (0.9 step 4).
 * Only the stats/comments panels still show sample data, marked there. */
export default function StudioPage() {
  return (
    <main>
      <div className="wrap">
        <div className="st-hero">
          <div>
            <div className="kicker">STUDIO TÁC GIẢ</div>
            <h1>
              Bàn viết <em>của bạn</em>
            </h1>
            <p>Tạo truyện, tải bìa, viết chương, lưu nháp và đăng thật.</p>
          </div>
        </div>
        <Studio />
      </div>
    </main>
  );
}
