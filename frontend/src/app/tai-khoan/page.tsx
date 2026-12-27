import type { Metadata } from "next";
import { AccountPanel } from "../../components/account/AuthForms";

export const metadata: Metadata = { title: "Tài khoản — Tiểu Thuyết Vô Cực" };

export default function AccountPage() {
  return (
    <main>
      <AccountPanel />
    </main>
  );
}
