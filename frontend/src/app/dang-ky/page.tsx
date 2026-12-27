import type { Metadata } from "next";
import { RegisterForm } from "../../components/account/AuthForms";

export const metadata: Metadata = { title: "Đăng ký — Tiểu Thuyết Vô Cực" };

export default function RegisterPage() {
  return (
    <main>
      <RegisterForm />
    </main>
  );
}
