import type { Metadata } from "next";
import Link from "next/link";
import { Studio } from "../../components/demo/Studio";
import { DemoMark } from "../../components/domain/StoryCard";
import { demoStudio } from "../../demo/data";

export const metadata: Metadata = { title: "Studio tác giả — Tiểu Thuyết Vô Cực" };

/** Studio = prototype author-studio.html, sample data marked. */
export default function StudioPage() {
  return (
    <main>
      <div className="wrap">
        <div className="st-hero">
          <div>
            <div className="kicker">STUDIO TÁC GIẢ · {demoStudio.author.toUpperCase()}</div>
            <h1>
              Bàn viết <em>của bạn</em>
            </h1>
            <p>
              Viết chương mới, xem độc giả đang đọc tới đâu, đăng trong một chạm. <DemoMark />
            </p>
          </div>
          <Link className="btn-main" href="/the-loai" style={{ marginLeft: "auto" }}>
            + Truyện mới
          </Link>
        </div>
        <Studio />
      </div>
    </main>
  );
}
