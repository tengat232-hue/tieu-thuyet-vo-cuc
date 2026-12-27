import type { Metadata } from "next";
import { Admin } from "../../components/demo/Admin";
import { DemoMark } from "../../components/domain/StoryCard";

export const metadata: Metadata = { title: "Quản trị — Tiểu Thuyết Vô Cực" };

/** Admin = prototype admin.html, sample data marked. */
export default function AdminPage() {
  return (
    <main>
      <div className="wrap">
        <div className="ad-hero">
          <div className="kicker">QUẢN TRỊ · PHÒNG ĐIỀU HÀNH</div>
          <h1>
            Phòng <em>điều hành</em>
          </h1>
          <p>
            <DemoMark />
          </p>
        </div>
        <Admin />
      </div>
    </main>
  );
}
