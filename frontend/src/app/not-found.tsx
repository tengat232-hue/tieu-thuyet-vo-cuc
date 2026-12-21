import Link from "next/link";

export default function NotFound() {
  return (
    <main className="mx-auto flex min-h-dvh max-w-3xl flex-col items-center justify-center px-6 text-center">
      <p className="font-mono text-xs tracking-[0.35em] text-sea uppercase">404</p>
      <h1 className="font-display mt-6 text-5xl text-navy">
        Không tìm thấy trang
      </h1>
      <p className="mt-4 text-ink/70">
        Trang bạn tìm không tồn tại hoặc đã được chuyển đi.
      </p>
      <Link href="/" className="mt-8 text-sea underline underline-offset-4">
        Về trang chủ
      </Link>
    </main>
  );
}
