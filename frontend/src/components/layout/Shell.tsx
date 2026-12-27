"use client";

import Image from "next/image";
import Link from "next/link";
import { usePathname } from "next/navigation";
import { useEffect, useRef, useState, useSyncExternalStore, type ReactNode } from "react";

const NAV = [
  { href: "/", label: "Trang chủ", icon: "⌂" },
  { href: "/the-loai", label: "Thể loại", icon: "✦" },
  { href: "/tim-kiem", label: "Tìm kiếm", icon: "⌕" },
  { href: "/bang-xep-hang", label: "Xếp hạng", icon: "∞" },
  { href: "/tu-sach", label: "Tủ sách", icon: "▤" },
  { href: "/studio", label: "Studio", icon: "✎" },
  { href: "/quan-tri", label: "Quản trị", icon: "◉" },
] as const;

function isOn(pathname: string, href: string) {
  return href === "/" ? pathname === "/" : pathname.startsWith(href);
}

/**
 * Common frame of every 0.9 screen (FE-02): header, menu, footer, bottom nav,
 * scroll progress, grain and the intro curtain from the prototypes.
 */
export function Shell({ children }: { children: ReactNode }) {
  const pathname = usePathname() ?? "/";
  const [gone, setGone] = useState(false);
  // vc_li is only a hint (ADR-006); the API decides who is really in.
  // Re-read on every navigation (pathname change re-renders the shell).
  void pathname;
  const loggedIn = useSyncExternalStore(
    () => () => {},
    () => document.cookie.split(";").some((pair) => pair.trim() === "vc_li=1"),
    () => false,
  );
  const progressRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const t = setTimeout(() => setGone(true), 900);
    return () => clearTimeout(t);
  }, []);

  useEffect(() => {
    let ticking = false;
    const onScroll = () => {
      if (ticking) return;
      ticking = true;
      requestAnimationFrame(() => {
        const h = document.documentElement.scrollHeight - innerHeight;
        if (progressRef.current) {
          progressRef.current.style.width = `${h > 0 ? (scrollY / h) * 100 : 0}%`;
        }
        ticking = false;
      });
    };
    addEventListener("scroll", onScroll, { passive: true });
    onScroll();
    return () => removeEventListener("scroll", onScroll);
  }, [pathname]);

  useEffect(() => {
    const selector = ".vc .reveal, .vc .card, .vc .rrow, .vc .urow, .vc .chrow, .vc .kpi";
    const io = new IntersectionObserver(
      (entries) =>
        entries.forEach((e) => {
          if (e.isIntersecting) {
            e.target.classList.add("in");
            io.unobserve(e.target);
          }
        }),
      { threshold: 0.1 },
    );
    let seen = 0;
    const watch = (root: ParentNode) =>
      root.querySelectorAll(selector).forEach((el) => {
        if (el.classList.contains("in")) return;
        (el as HTMLElement).style.transitionDelay = `${(seen++ % 8) * 0.07}s`;
        io.observe(el);
      });
    watch(document);
    // Cards rendered after a client fetch (genres, search, rankings) must
    // be observed too, or they stay at opacity 0 forever.
    const mo = new MutationObserver(() => watch(document));
    mo.observe(document.body, { childList: true, subtree: true });
    return () => {
      io.disconnect();
      mo.disconnect();
    };
  }, [pathname]);

  return (
    <div className="vc">
      <div className="progress" ref={progressRef} aria-hidden="true" />
      <div className="grain" aria-hidden="true" />
      <div className={`curtain${gone ? " gone" : ""}`} aria-hidden="true">
        <div className="c-in">
          <Image src="/logo.png" alt="" width={110} height={110} priority />
          <div className="c-logo">Tiểu Thuyết Vô Cực</div>
          <div className="c-line" />
          <div className="c-sub">THƯ VIỆN TRUYỆN · 2026</div>
        </div>
      </div>
      <header className="site">
        <div className="wrap hbar">
          <Link className="logo" href="/" aria-label="Tiểu Thuyết Vô Cực — trang chủ">
            <Image src="/logo.png" alt="Logo Tiểu Thuyết Vô Cực" width={46} height={46} priority />
            <b>
              Tiểu Thuyết <span>Vô Cực</span>
            </b>
          </Link>
          <nav className="main" aria-label="Menu chính">
            {NAV.slice(1).map((n) => (
              <Link key={n.href} href={n.href} className={isOn(pathname, n.href) ? "on" : undefined}>
                {n.label}
              </Link>
            ))}
            <Link
              href={loggedIn ? "/tai-khoan" : "/dang-nhap"}
              className={isOn(pathname, "/tai-khoan") || isOn(pathname, "/dang-nhap") ? "on" : undefined}
            >
              {loggedIn ? "Tài khoản" : "Đăng nhập"}
            </Link>
            <Link className="cta" href="/truyen/vong-xoay-tren-co-tay">
              Đọc ngay <i aria-hidden="true">↗</i>
            </Link>
          </nav>
        </div>
      </header>
      {children}
      <footer className="site">
        <div className="wrap">
          <span>© 2026 Tiểu Thuyết Vô Cực — Đọc truyện miễn phí, mọi lúc mọi nơi.</span>
          <nav aria-label="Menu cuối trang">
            {NAV.map((n) => (
              <Link key={n.href} href={n.href}>
                {n.label}
              </Link>
            ))}
          </nav>
        </div>
      </footer>
      <nav className="bottomnav" aria-label="Menu điện thoại">
        {NAV.map((n) => (
          <Link key={n.href} href={n.href} className={isOn(pathname, n.href) ? "on" : undefined}>
            <span className="bn-ic" aria-hidden="true">{n.icon}</span>
            {n.label}
          </Link>
        ))}
      </nav>
    </div>
  );
}
