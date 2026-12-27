import type { Metadata } from "next";
import { LoginForm } from "../../components/account/AuthForms";

export const metadata: Metadata = { title: "Đăng nhập — Tiểu Thuyết Vô Cực" };

export default function LoginPage() {
  return (
    <main>
      <div className="wrap auth-wrap">
        <div className="s-hero">
          <div className="kicker">TÀI KHOẢN</div>
          <h1>
            Đăng nhập để <em>đọc tiếp</em>
          </h1>
          <p>Tủ sách, dấu trang và chỗ đang đọc dở sẽ theo bạn trên mọi thiết bị.</p>
        </div>
        <LoginForm />
      </div>
    </main>
  );
}
