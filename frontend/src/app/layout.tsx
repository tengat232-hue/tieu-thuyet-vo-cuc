import type { Metadata } from "next";
import { Be_Vietnam_Pro, IBM_Plex_Mono, Instrument_Serif, Noto_Serif } from "next/font/google";
import type { ReactNode } from "react";
import { Shell } from "../components/layout/Shell";
import "./globals.css";

/* Prototype fonts. Be Vietnam Pro / Noto Serif / IBM Plex Mono carry the
   Vietnamese subset; Instrument Serif (display) falls back to Noto Serif
   for Vietnamese diacritics it does not have. */
const beVietnam = Be_Vietnam_Pro({
  subsets: ["vietnamese", "latin"],
  weight: ["400", "500", "600", "700"],
  variable: "--font-be-vietnam",
});
const notoSerif = Noto_Serif({
  subsets: ["vietnamese", "latin"],
  weight: ["500", "600"],
  style: ["normal", "italic"],
  variable: "--font-noto-serif",
});
const plexMono = IBM_Plex_Mono({
  subsets: ["vietnamese", "latin"],
  weight: ["400", "500", "600"],
  variable: "--font-plex-mono",
});
const instrument = Instrument_Serif({
  subsets: ["latin", "latin-ext"],
  weight: ["400"],
  style: ["normal", "italic"],
  variable: "--font-instrument",
});

export const metadata: Metadata = {
  title: "Tiểu Thuyết Vô Cực",
  description: "Đọc và đăng truyện tiếng Việt — miễn phí.",
};

export default function RootLayout({ children }: { children: ReactNode }) {
  return (
    <html
      lang="vi"
      className={`${beVietnam.variable} ${notoSerif.variable} ${plexMono.variable} ${instrument.variable}`}
    >
      <body>
        <Shell>{children}</Shell>
      </body>
    </html>
  );
}
