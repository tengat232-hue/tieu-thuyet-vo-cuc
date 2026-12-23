import type { Metadata } from "next";
import Link from "next/link";

export const metadata: Metadata = { title: "Không tìm thấy chương — Tiểu Thuyết Vô Cực" };

export default function ChapterNotFound() {
  return (
    <main>
      <h1>Không tìm thấy chương</h1>
      <p>Chương này không tồn tại hoặc chưa được đăng.</p>
      <Link href="/">Về trang chủ</Link>
    </main>
  );
}
