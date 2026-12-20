// M0-13 skeleton home. Owner asked to see the brand language early so
// aesthetics can be iterated: paper, sea-teal, gold, serif display.
// Real screens arrive in M0-15/16 and Release 1 (E13/E14).
export default function Home() {
  return (
    <main className="mx-auto flex min-h-dvh max-w-3xl flex-col items-center justify-center px-6 text-center">
      <p className="font-mono text-xs tracking-[0.35em] text-sea uppercase">
        Thư viện truyện Việt
      </p>
      <h1 className="font-display mt-6 text-6xl leading-none text-navy sm:text-7xl">
        Tiểu Thuyết <em className="text-gold-deep italic">Vô Cực</em>
      </h1>
      <div className="mt-8 flex items-center gap-3" aria-hidden>
        <span className="h-px w-16 bg-gold" />
        <span className="text-gold">∞</span>
        <span className="h-px w-16 bg-gold" />
      </div>
      <p className="mt-8 max-w-md text-base leading-relaxed text-ink/70">
        Đọc và đăng truyện tiếng Việt, miễn phí. Nền tảng đang được dựng
        từng module một — trang này là khung đầu tiên.
      </p>
    </main>
  );
}
