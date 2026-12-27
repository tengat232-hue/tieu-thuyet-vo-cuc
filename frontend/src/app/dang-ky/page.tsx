import type { Metadata } from "next";
import { RegisterForm } from "../../components/account/AuthForms";

export const metadata: Metadata = { title: "Đăng ký — Tiểu Thuyết Vô Cực" };

export default function RegisterPage() {
  return (
    <main>
      <div className="wrap auth-wrap">
        <div className="s-hero">
          <div className="kicker">TÀI KHOẢN MỚI</div>
          <h1>
            Mở một <em>kệ sách</em> của riêng bạn
          </h1>
          <p>Theo dõi truyện, lưu dấu trang và đọc tiếp đúng chỗ đã dừng.</p>
        </div>
        <RegisterForm />
      </div>
    </main>
  );
}
