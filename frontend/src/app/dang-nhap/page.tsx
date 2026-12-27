import type { Metadata } from "next";
import { LoginForm } from "../../components/account/AuthForms";

export const metadata: Metadata = { title: "Đăng nhập — Tiểu Thuyết Vô Cực" };

export default function LoginPage() {
  return (
    <main>
      <LoginForm />
    </main>
  );
}
