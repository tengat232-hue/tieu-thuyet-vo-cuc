import type { Metadata } from "next";
import { AccountPanel } from "../../components/account/AuthForms";

export const metadata: Metadata = { title: "Tài khoản — Tiểu Thuyết Vô Cực" };

export default function AccountPage() {
  return (
    <main>
      <div className="wrap auth-wrap">
        <div className="s-hero">
          <div className="kicker">TÀI KHOẢN CỦA BẠN</div>
          <h1>
            Hồ sơ <em>của bạn</em>
          </h1>
          <p>Tên hiển thị và giới thiệu này hiện cạnh bình luận, đánh giá của bạn.</p>
        </div>
        <AccountPanel />
      </div>
    </main>
  );
}
