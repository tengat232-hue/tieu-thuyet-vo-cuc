import type { Metadata } from "next";
import { Admin } from "../../components/demo/Admin";

export const metadata: Metadata = { title: "Quản trị — Tiểu Thuyết Vô Cực" };

/** Admin = prototype admin.html with real numbers (#367). */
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
            Số liệu thật từ hệ thống; hàng chờ kiểm duyệt và cảnh báo để sau.
          </p>
        </div>
        <Admin />
      </div>
    </main>
  );
}
