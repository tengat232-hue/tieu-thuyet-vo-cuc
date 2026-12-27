import type { Metadata } from "next";
import type { ReactNode } from "react";
import { Shell } from "../components/layout/Shell";
import "./globals.css";

export const metadata: Metadata = {
  title: "Tiểu Thuyết Vô Cực",
  description: "Đọc và đăng truyện tiếng Việt — miễn phí.",
};

/* Self-hosted prototype fonts (public/fonts, Fontsource OFL packages,
   Vietnamese + latin subsets). No external font host: the nginx CSP
   blocks Google Fonts. Playfair Display carries the
   Vietnamese subset for display headings; Noto Serif stays for reading. */
export default function RootLayout({ children }: { children: ReactNode }) {
  return (
    <html lang="vi">
      <head>
        <link href="/fonts/fonts.css" rel="stylesheet" />
      </head>
      <body>
        <Shell>{children}</Shell>
      </body>
    </html>
  );
}
