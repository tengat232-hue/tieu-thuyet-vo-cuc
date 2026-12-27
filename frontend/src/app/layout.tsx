import type { Metadata } from "next";
import type { ReactNode } from "react";
import { Shell } from "../components/layout/Shell";
import "./globals.css";

export const metadata: Metadata = {
  title: "Tiểu Thuyết Vô Cực",
  description: "Đọc và đăng truyện tiếng Việt — miễn phí.",
};

/* Prototype fonts, same Google Fonts link as prototypes/*.html.
   Be Vietnam Pro / Noto Serif / IBM Plex Mono carry the Vietnamese subset;
   Instrument Serif (display) falls back to Noto Serif for diacritics. */
const FONT_HREF =
  "https://fonts.googleapis.com/css2?family=Instrument+Serif:ital@0;1&family=IBM+Plex+Mono:wght@400;500;600&family=Be+Vietnam+Pro:wght@400;500;600;700&family=Noto+Serif:ital,wght@0,500;0,600;1,500&display=swap";

export default function RootLayout({ children }: { children: ReactNode }) {
  return (
    <html lang="vi">
      <head>
        <link rel="preconnect" href="https://fonts.googleapis.com" />
        <link rel="preconnect" href="https://fonts.gstatic.com" crossOrigin="anonymous" />
        <link href={FONT_HREF} rel="stylesheet" />
      </head>
      <body>
        <Shell>{children}</Shell>
      </body>
    </html>
  );
}
