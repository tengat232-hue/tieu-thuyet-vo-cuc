import type { Metadata } from "next";
import Link from "next/link";

export const metadata: Metadata = { title: "Không tìm thấy truyện — Tiểu Thuyết Vô Cực" };

export default function StoryNotFound() {
  return (
    <main>
      <h1>Không tìm thấy truyện</h1>
      <p>Truyện này không tồn tại hoặc chưa được đăng.</p>
      <Link href="/">Về trang chủ</Link>
    </main>
  );
}
