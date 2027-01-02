import type { ReactNode } from "react";
import { Toaster } from "../ui/Toast";
import { AccountSlot } from "./AccountSlot";
import { Announcement } from "./Announcement";

const HOME = { href: "/", label: "Trang chủ" };
const GENRES = { href: "/the-loai", label: "Thể loại" };
const MAIN = [HOME, GENRES, { href: "/bang-xep-hang/hot", label: "Bảng xếp hạng" }];
const BOTTOM = [HOME, GENRES, { href: "/tu-sach", label: "Tủ sách" }, { href: "/tai-khoan", label: "Tôi" }];
const FOOTER = [
  { href: "/dieu-khoan", label: "Điều khoản" },
  { href: "/quyen-rieng-tu", label: "Quyền riêng tư" },
  { href: "/ban-quyen", label: "Bản quyền" },
];

function Links({ links, className }: { links: { href: string; label: string }[]; className: string }) {
  return links.map(({ href, label }) => (
    <a key={href} href={href} className={className}>
      {label}
    </a>
  ));
}

/** The frame of all public pages. Plain links: they work without a script, and cost none. */
export function ReaderShell({ search, children }: { search: ReactNode; children: ReactNode }) {
  return (
    <div className="pb-16 sm:pb-0">
      <a href="#noi-dung" className="absolute -top-24 left-2 z-40 bg-surface p-3 text-link focus:top-2">
        Đến nội dung
      </a>
      <header className="flex flex-wrap items-center gap-x-4 gap-y-2 border-b border-line bg-surface px-4 py-2">
        <a href={HOME.href} className="mr-auto inline-flex min-h-11 items-center font-semibold text-text">
          Tiểu Thuyết Vô Cực
        </a>
        <nav aria-label="Chính" className="hidden gap-4 sm:flex">
          <Links links={MAIN} className="inline-flex min-h-11 items-center text-link" />
        </nav>
        <div className="order-last w-full sm:order-none sm:w-64">{search}</div>
        <a href="/studio" className="hidden min-h-11 items-center text-link sm:inline-flex">
          Viết truyện
        </a>
        <AccountSlot />
      </header>
      <Announcement />
      <div id="noi-dung" tabIndex={-1}>
        {children}
      </div>
      <footer className="flex flex-wrap gap-4 bg-inverse px-4 py-6">
        <Links links={FOOTER} className="inline-flex min-h-11 items-center text-on-inverse" />
      </footer>
      <nav aria-label="Thanh dưới" className="fixed inset-x-0 bottom-0 z-20 flex h-16 border-t border-line bg-surface sm:hidden">
        <Links links={BOTTOM.slice(0, 3)} className="flex flex-1 items-center justify-center text-sm text-link" />
        <button type="button">Tôi</button>
      </nav>
      <Toaster />
    </div>
  );
}
