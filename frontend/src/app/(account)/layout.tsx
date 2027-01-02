import type { ReactNode } from "react";
import { AppShell } from "../../components/layout/AppShell";

const NAV = [
  { href: "/tu-sach", label: "Tủ sách" },
  { href: "/thong-bao", label: "Thông báo" },
  { href: "/tai-khoan", label: "Tài khoản" },
];

export default function AccountLayout({ children }: { children: ReactNode }) {
  return (
    <AppShell title="Tài khoản" nav={NAV} guestPaths={["/tu-sach"]}>
      {children}
    </AppShell>
  );
}
