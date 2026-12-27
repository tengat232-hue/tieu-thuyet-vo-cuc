"use client";

/**
 * Auth + account screens (Release 0.9): the owner-approved preview
 * (auth-account-design-preview.html) adapted to React — two-column "door"
 * with the infinity thread on laptop, stacked on phone; account hero with
 * the gold seal ring and extensible cards. Real API only: anything the
 * backend has not built yet (social login, forgot password, 2FA, delete
 * account, notifications) is shown disabled and marked "sắp có", never
 * faked. Session/CSRF behaviour is unchanged (lib/api/account.ts).
 */
import Image from "next/image";
import Link from "next/link";
import { useEffect, useState, type FormEvent, type ReactNode } from "react";
import { demoBySlug } from "../../demo/data";
import {
  accountApi,
  getBookmarks,
  getLibrary,
  getMe,
  getRecent,
  type LibraryItem,
  type Me,
} from "../../lib/api/account";

function nextPath(): string {
  const tiep = new URLSearchParams(window.location.search).get("tiep");
  return tiep && tiep.startsWith("/") && !tiep.startsWith("//") ? tiep : "/tu-sach";
}

function Door({ title, text, perks }: { title: ReactNode; text: string; perks: [string, string][] }) {
  return (
    <div className="ad-door">
      <Image className="ad-logo" src="/logo.png" alt="Logo Tiểu Thuyết Vô Cực" width={240} height={240} priority />
      <h1 className="ad-serif">{title}</h1>
      <p>{text}</p>
      <svg className="ad-thread" viewBox="0 0 600 140" preserveAspectRatio="none" aria-hidden="true">
        <defs>
          <linearGradient id="ad-tg" x1="0" x2="1">
            <stop offset="0" stopColor="#B98A2E" />
            <stop offset=".55" stopColor="#0B5A68" />
            <stop offset="1" stopColor="#B98A2E" />
          </linearGradient>
        </defs>
        <path d="M0,70 C120,0 240,140 300,70 C360,0 480,140 600,70" />
      </svg>
      <div className="ad-perks">
        {perks.map(([strong, small]) => (
          <div key={small}><strong>{strong}</strong><small>{small}</small></div>
        ))}
      </div>
    </div>
  );
}

function PasswordField(props: {
  label: string; name: string; autoComplete: string; value: string;
  onChange: (value: string) => void; placeholder?: string; bad?: boolean;
  minLength?: number; maxLength?: number; hint?: ReactNode;
}) {
  const [show, setShow] = useState(false);
  const id = `ad-${props.name}`;
  return (
    <>
      <label className="ad-label" htmlFor={id}>{props.label}</label>
      <div className="ad-field">
        <input id={id} name={props.name} type={show ? "text" : "password"}
          autoComplete={props.autoComplete} required minLength={props.minLength}
          maxLength={props.maxLength} placeholder={props.placeholder}
          className={props.bad ? "bad" : undefined} aria-invalid={props.bad || undefined}
          value={props.value} onChange={(e) => props.onChange(e.target.value)} />
        <button type="button" className="ad-eye"
          aria-label={show ? "Ẩn mật khẩu" : "Hiện mật khẩu"}
          onClick={() => setShow((s) => !s)}>{show ? "Ẩn" : "Hiện"}</button>
      </div>
      {props.hint}
    </>
  );
}

function SocialSoon() {
  return (
    <>
      <div className="ad-divider">hoặc</div>
      <div className="ad-social">
        <button type="button" disabled title="Sắp có">Google <span className="ad-soon">sắp có</span></button>
        <button type="button" disabled title="Sắp có">Facebook <span className="ad-soon">sắp có</span></button>
      </div>
    </>
  );
}

export function LoginForm() {
  const [identifier, setIdentifier] = useState("");
  const [password, setPassword] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [shake, setShake] = useState(0);
  const [busy, setBusy] = useState(false);

  async function submit(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    const result = await accountApi("POST", "/auth/login", { email: identifier.trim(), password });
    if (result.ok) { window.location.assign(nextPath()); return; }
    setBusy(false);
    setError(result.error.message);
    setShake((s) => s + 1);
  }

  return (
    <div className="ad-authwrap">
      <Door
        title={<>Quay lại<br /><em>vòng truyện</em> của bạn</>}
        text="Kệ sách, dấu trang và chương đang đọc dở vẫn nằm nguyên chỗ cũ — chỉ chờ bạn mở tiếp."
        perks={[["Miễn phí", "toàn bộ truyện"], ["5 cuốn", "đọc gần nhất trên kệ"], ["Đọc tiếp", "đúng chỗ đã dừng"]]}
      />
      <form className="ad-card" onSubmit={submit}>
        <h2 className="ad-serif">Đăng nhập</h2>
        <p className="ad-sub">Chào mừng trở lại, độc giả.</p>
        {error && <div key={shake} className="ad-err" role="alert">{error}</div>}
        <label className="ad-label" htmlFor="ad-email">Email hoặc tên đăng nhập</label>
        <div className="ad-field">
          <input id="ad-email" name="email" autoComplete="username" required
            value={identifier} onChange={(e) => setIdentifier(e.target.value)}
            placeholder="docgia@demo.invalid" />
        </div>
        <PasswordField label="Mật khẩu" name="password" autoComplete="current-password"
          placeholder="••••••••" bad={Boolean(error)} value={password}
          onChange={(v) => { setPassword(v); setError(null); }} />
        <div className="ad-row">
          {/* Visual only: the backend session is always persistent
              (30-day idle cookie, ADR-006); there is no remember-me flag. */}
          <label className="ad-check">
            <input type="checkbox" defaultChecked /> Ghi nhớ đăng nhập
          </label>
          <span className="ad-soon-link" aria-disabled="true" title="Sắp có">
            Quên mật khẩu? <span className="ad-soon">sắp có</span>
          </span>
        </div>
        <button className="ad-btn" type="submit" disabled={busy}>
          {busy ? "Đang đăng nhập…" : "Đăng nhập và đọc tiếp"}
        </button>
        <SocialSoon />
        <p className="ad-swap">Chưa có tài khoản? <Link href="/dang-ky">Đăng ký miễn phí</Link></p>
        <p className="ad-foot">Tiếp tục nghĩa là bạn đồng ý với Điều khoản sử dụng và Chính sách riêng tư.</p>
      </form>
    </div>
  );
}

function strength(password: string): { score: number; text: string } {
  let score = 0;
  if (password.length >= 8) score += 1;
  if (password.length >= 12) score += 1;
  if (/[a-z]/i.test(password) && /\d/.test(password)) score += 1;
  if (/[^a-z0-9]/i.test(password)) score += 1;
  const texts = ["Mật khẩu dài và có cả chữ lẫn số sẽ chắc hơn.", "Hơi yếu — thêm vài ký tự nữa nhé.", "Tạm ổn.", "Chắc rồi đó.", "Rất chắc."];
  return { score, text: texts[score] };
}

export function RegisterForm() {
  const [email, setEmail] = useState("");
  const [handle, setHandle] = useState("");
  const [password, setPassword] = useState("");
  const [consent, setConsent] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [shake, setShake] = useState(0);
  const [busy, setBusy] = useState(false);
  const meter = strength(password);

  async function submit(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    const result = await accountApi("POST", "/auth/register", {
      email: email.trim(), password, handle: handle.trim().toLowerCase(), captcha: "", consent,
    });
    if (result.ok) { window.location.assign("/tai-khoan"); return; }
    setBusy(false);
    setError(result.error.message);
    setShake((s) => s + 1);
  }

  return (
    <div className="ad-authwrap">
      <Door
        title={<>Mở một<br /><em>kệ sách</em> của riêng bạn</>}
        text="Theo dõi truyện, lưu dấu trang, bình luận cùng độc giả khác và đăng truyện của chính bạn — miễn phí."
        perks={[["1 phút", "là xong tài khoản"], ["0 đồng", "không cần thẻ"], ["Đọc tiếp", "đúng chỗ đã dừng"]]}
      />
      <form className="ad-card" onSubmit={submit}>
        <h2 className="ad-serif">Tạo tài khoản</h2>
        <p className="ad-sub">Chỉ cần tên đăng nhập, email và mật khẩu.</p>
        {error && <div key={shake} className="ad-err" role="alert">{error}</div>}
        <label className="ad-label" htmlFor="ad-handle">Tên đăng nhập</label>
        <div className="ad-field">
          <input id="ad-handle" name="handle" autoComplete="username" required
            value={handle} onChange={(e) => setHandle(e.target.value)} placeholder="doc_gia_moi" />
        </div>
        <p className="ad-hint">3-24 ký tự a-z, 0-9 và dấu gạch dưới.</p>
        <label className="ad-label" htmlFor="ad-email">Email</label>
        <div className="ad-field">
          <input id="ad-email" name="email" type="email" autoComplete="email" required
            value={email} onChange={(e) => setEmail(e.target.value)} placeholder="ban@example.com" />
        </div>
        <PasswordField label="Mật khẩu" name="password" autoComplete="new-password"
          placeholder="Ít nhất 8 ký tự" minLength={8} maxLength={128} bad={Boolean(error)}
          value={password} onChange={(v) => { setPassword(v); setError(null); }}
          hint={<>
            <div className="ad-meter" aria-hidden="true"><i style={{ width: `${meter.score * 25}%` }} /></div>
            <p className="ad-hint" aria-live="polite">{meter.text}</p>
          </>} />
        <label className="ad-consent">
          <input type="checkbox" checked={consent}
            onChange={(e) => setConsent(e.target.checked)} required />
          <span>Tôi đồng ý với điều khoản sử dụng của Tiểu Thuyết Vô Cực.</span>
        </label>
        <button className="ad-btn" type="submit" disabled={busy}>
          {busy ? "Đang tạo tài khoản…" : "Tạo tài khoản miễn phí"}
        </button>
        <SocialSoon />
        <p className="ad-swap">Đã có tài khoản? <Link href="/dang-nhap">Đăng nhập</Link></p>
        <p className="ad-foot">Tiếp tục nghĩa là bạn đồng ý với Điều khoản sử dụng và Chính sách riêng tư.</p>
      </form>
    </div>
  );
}

const ROLE_LABELS: Record<string, string> = {
  reader: "Độc giả", author: "Tác giả", staff: "Nhân viên", admin: "Quản trị viên",
  "staff-moderation": "Kiểm duyệt", "staff-support": "Hỗ trợ",
};

type AccountState =
  | { kind: "loading" }
  | { kind: "guest"; message: string }
  | { kind: "user"; me: Me; recent: LibraryItem[]; library: LibraryItem[]; bookmarkCount: number };

function percent(item: LibraryItem): number {
  if (!item.chapterNumber || item.publishedChapterCount === 0) return 0;
  return Math.min(100, Math.round((item.chapterNumber / item.publishedChapterCount) * 100));
}

const READING_BGS = [
  { value: "giay", label: "Giấy", bg: "#F3EFE6", fg: "#14181B", theme: "" },
  { value: "vang", label: "Vàng", bg: "#E9D9AE", fg: "#14181B", theme: "sepia" },
  { value: "trang", label: "Trắng", bg: "#FFFFFF", fg: "#14181B", theme: "" },
  { value: "dem", label: "Đêm", bg: "#14181B", fg: "#E8E2D0", theme: "night" },
] as const;

function ReadingSettings() {
  const [font, setFont] = useState<"serif" | "sans">("serif");
  const [size, setSize] = useState(18);
  const [bg, setBg] = useState<(typeof READING_BGS)[number]>(READING_BGS[0]);

  useEffect(() => {
    const raf = requestAnimationFrame(() => {
      if (localStorage.getItem("vc-reader-font") === "sans") setFont("sans");
      const storedSize = Number(localStorage.getItem("vc-reader-size"));
      if (storedSize >= 15 && storedSize <= 24) setSize(storedSize);
      const storedBg = READING_BGS.find((b) => b.value === localStorage.getItem("vc-reader-bg"));
      if (storedBg) setBg(storedBg);
    });
    return () => cancelAnimationFrame(raf);
  }, []);

  function pickFont(value: "serif" | "sans") { setFont(value); localStorage.setItem("vc-reader-font", value); }
  function pickSize(value: number) { setSize(value); localStorage.setItem("vc-reader-size", String(value)); }
  function pickBg(value: (typeof READING_BGS)[number]) {
    setBg(value);
    localStorage.setItem("vc-reader-bg", value.value);
    // Giấy/Vàng/Đêm share the reader toolbar's theme key; Trắng is stored
    // locally until the reader learns it.
    if (value.theme) localStorage.setItem("vc-reader-theme", value.theme);
    else localStorage.removeItem("vc-reader-theme");
  }

  return (
    <section className="ad-panel">
      <h2 className="ad-serif">Cài đặt đọc</h2>
      <p className="ad-desc">Lưu trên thiết bị này — thử luôn ở đoạn mẫu dưới.</p>
      <div className="ad-setrow">
        <div>Phông chữ</div>
        <div className="ad-seg" role="group" aria-label="Phông chữ">
          <button type="button" className={font === "serif" ? "on" : ""} onClick={() => pickFont("serif")}>Serif</button>
          <button type="button" className={font === "sans" ? "on" : ""} onClick={() => pickFont("sans")}>Sans</button>
        </div>
      </div>
      <div className="ad-setrow">
        <div>Cỡ chữ</div>
        <input type="range" min={15} max={24} value={size} aria-label="Cỡ chữ"
          onChange={(e) => pickSize(Number(e.target.value))} />
      </div>
      <div className="ad-setrow">
        <div>Nền đọc</div>
        <div className="ad-swatches">
          {READING_BGS.map((option) => (
            <button key={option.value} type="button"
              className={bg.value === option.value ? "ad-sw on" : "ad-sw"}
              style={{ background: option.bg }} aria-label={option.label}
              aria-pressed={bg.value === option.value} onClick={() => pickBg(option)} />
          ))}
        </div>
      </div>
      <div className="ad-preview" style={{
        background: bg.bg, color: bg.fg, fontSize: size,
        fontFamily: font === "serif" ? "var(--f-serif)" : "var(--f-ui)",
      }}>
        Đêm ấy, trên đỉnh Vô Cực Phong, gió thổi qua những tán tùng già như tiếng ai gảy một dây đàn đã đứt từ nghìn năm trước.
      </div>
    </section>
  );
}

function SoonRow({ title, desc }: { title: string; desc: string }) {
  return (
    <div className="ad-setrow">
      <div>{title}<small>{desc}</small></div>
      <span className="ad-soon">sắp có</span>
    </div>
  );
}

export function AccountPanel() {
  const [state, setState] = useState<AccountState>({ kind: "loading" });
  const [displayName, setDisplayName] = useState("");
  const [bio, setBio] = useState("");
  const [note, setNote] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let alive = true;
    Promise.all([getMe(), getRecent(), getLibrary(), getBookmarks()]).then(
      ([me, recent, library, bookmarks]) => {
        if (!alive) return;
        if (me.ok) {
          setState({
            kind: "user", me: me.data,
            recent: recent.ok ? recent.data.items.slice(0, 5) : [],
            library: library.ok ? library.data.items : [],
            bookmarkCount: bookmarks.ok ? bookmarks.data.items.length : 0,
          });
          setDisplayName(me.data.displayName);
          setBio(me.data.bio);
        } else {
          setState({
            kind: "guest",
            message: me.error.status === 401
              ? "Bạn chưa đăng nhập."
              : "Chưa kết nối được tới máy chủ tài khoản. Hãy thử lại sau.",
          });
        }
      },
    );
    return () => { alive = false; };
  }, []);

  async function save(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setNote(null);
    const result = await accountApi<Me>("PATCH", "/me", { displayName, bio });
    setBusy(false);
    if (result.ok && state.kind === "user") {
      setState({ ...state, me: result.data });
      setNote("Đã lưu thay đổi.");
    } else if (!result.ok) {
      setNote(result.error.message);
    }
  }

  async function logout() {
    setBusy(true);
    await accountApi("POST", "/auth/logout");
    window.location.assign("/");
  }

  if (state.kind === "loading") {
    return <div className="ad-acct"><div className="ad-panel" aria-busy="true"><p>Đang tải tài khoản…</p></div></div>;
  }
  if (state.kind === "guest") {
    return (
      <div className="ad-acct"><div className="ad-panel">
        <p>{state.message}</p>
        <p className="ad-swap">
          <Link href="/dang-nhap?tiep=/tai-khoan">Đăng nhập</Link> hoặc{" "}
          <Link href="/dang-ky">đăng ký tài khoản mới</Link>.
        </p>
      </div></div>
    );
  }

  const { me, recent, library, bookmarkCount } = state;
  const roleLabel = me.roles.map((role) => ROLE_LABELS[role] ?? role).join(" · ") || "Độc giả";
  const chaptersRead = library.reduce((sum, item) => sum + (item.chapterNumber ?? 0), 0);
  const following = library.filter((item) => item.following).length;
  // No weekly-reading data exists yet: the seal ring honestly shows the
  // average progress of the 5 most recently read stories instead.
  const ringPct = recent.length
    ? Math.round(recent.reduce((sum, item) => sum + percent(item), 0) / recent.length)
    : 0;
  const circumference = 289;

  return (
    <div className="ad-acct">
      <div className="ad-hero">
        <div className="ad-seal" title="Vòng vàng: tiến độ trung bình của 5 cuốn đọc gần nhất">
          <svg viewBox="0 0 100 100" aria-hidden="true">
            <circle className="ad-ring" cx="50" cy="50" r="46" />
            <circle className="ad-arc" cx="50" cy="50" r="46"
              strokeDasharray={circumference}
              strokeDashoffset={circumference - (circumference * ringPct) / 100} />
          </svg>
          <div className="ad-avatar" aria-hidden="true">
            {(me.displayName || me.handle).charAt(0).toUpperCase()}
          </div>
        </div>
        <div className="ad-hero-main">
          <h1 className="ad-serif">{me.displayName || me.handle}<span className="ad-badge">{roleLabel}</span></h1>
          <p>
            @{me.handle}
            {me.verified ? "" : " · Email chưa xác minh"}
            {recent.length ? ` · Đọc dở ${recent.length} cuốn gần nhất (${ringPct}%)` : ""}
          </p>
          <div className="ad-stats">
            <div><strong>{chaptersRead}</strong><small>chương đã đọc</small></div>
            <div><strong>{library.length}</strong><small>truyện trên kệ</small></div>
            <div><strong>{following}</strong><small>truyện theo dõi</small></div>
            <div><strong>{bookmarkCount}</strong><small>dấu trang</small></div>
          </div>
        </div>
      </div>

      <section className="ad-panel">
        <h2 className="ad-serif">Đọc tiếp</h2>
        <p className="ad-desc">5 cuốn đọc gần nhất trên kệ của bạn.</p>
        {recent.length ? (
          <div className="ad-shelf">
            {recent.map((item) => {
              const demo = demoBySlug.get(item.slug);
              const href = item.chapterNumber
                ? `/truyen/${item.slug}/chuong-${item.chapterNumber}`
                : `/truyen/${item.slug}`;
              return (
                <Link key={item.storyId} className="ad-book" href={href}>
                  <div className="ad-cover" style={{
                    background: demo
                      ? `linear-gradient(160deg, ${demo.c1}, ${demo.c2})`
                      : "linear-gradient(160deg, #0B5A68, #0B2230)",
                  }}>{item.title}</div>
                  <small>{item.chapterNumber ? `Chương ${item.chapterNumber} · ${percent(item)}%` : "Chưa bắt đầu"}</small>
                  <div className="ad-bar"><i style={{ width: `${percent(item)}%` }} /></div>
                </Link>
              );
            })}
          </div>
        ) : (
          <p className="ad-desc">
            Chưa có truyện nào đang đọc dở. <Link className="ad-link" href="/">Tìm truyện để bắt đầu</Link>
          </p>
        )}
      </section>

      <section className="ad-panel">
        <h2 className="ad-serif">Hồ sơ</h2>
        <p className="ad-desc">Thông tin người khác nhìn thấy khi bạn bình luận.</p>
        <form onSubmit={save}>
          <label className="ad-label" htmlFor="ad-display-name">Tên hiển thị</label>
          <div className="ad-field">
            <input id="ad-display-name" name="displayName" required maxLength={40}
              value={displayName} onChange={(e) => setDisplayName(e.target.value)} />
          </div>
          <label className="ad-label" htmlFor="ad-bio">Giới thiệu ngắn</label>
          <div className="ad-field">
            <textarea id="ad-bio" name="bio" maxLength={500} rows={3} value={bio}
              onChange={(e) => setBio(e.target.value)} placeholder="Một câu về gu đọc của bạn" />
          </div>
          <p className="ad-hint">Tối đa 500 ký tự.</p>
          {note && <p className="ad-note" role="status">{note}</p>}
          <button className="ad-btn ad-btn-auto" type="submit" disabled={busy}>
            {busy ? "Đang lưu…" : "Lưu thay đổi"}
          </button>
        </form>
        <div className="ad-setrow">
          <div>Ảnh đại diện<small>Hiện là chữ cái đầu tên của bạn</small></div>
          <span className="ad-soon">sắp có</span>
        </div>
        <div className="ad-setrow">
          <div>Vai trò<small>Đăng truyện để trở thành tác giả</small></div>
          <span className="ad-val">{roleLabel} · <Link className="ad-link" href="/studio">Viết truyện</Link></span>
        </div>
      </section>

      <ReadingSettings />

      <section className="ad-panel">
        <h2 className="ad-serif">Bảo mật</h2>
        <p className="ad-desc">Giữ tài khoản an toàn.</p>
        <div className="ad-setrow">
          <div>Tên đăng nhập</div>
          <span className="ad-val">@{me.handle}</span>
        </div>
        <SoonRow title="Đổi mật khẩu" desc="Nhập mật khẩu cũ rồi mật khẩu mới" />
        <SoonRow title="Xác thực hai lớp" desc="Thêm một lớp khoá khi đăng nhập" />
        <div className="ad-setrow">
          <div>Phiên đăng nhập<small>Đang đăng nhập trên thiết bị này</small></div>
          <button type="button" className="ad-linkbtn" disabled={busy} onClick={logout}>Đăng xuất</button>
        </div>
      </section>

      <section className="ad-panel">
        <h2 className="ad-serif">Thông báo</h2>
        <p className="ad-desc">Chỉ báo điều bạn quan tâm.</p>
        <SoonRow title="Chương mới của truyện theo dõi" desc="Báo khi truyện bạn theo dõi có chương mới" />
        <SoonRow title="Có người trả lời bình luận" desc="Báo khi bình luận của bạn có phản hồi" />
      </section>

      <section className="ad-panel">
        <h2 className="ad-serif">Tài khoản</h2>
        <div className="ad-setrow">
          <div>Đăng xuất<small>Đăng nhập lại bất cứ lúc nào, kệ sách vẫn nguyên</small></div>
          <button type="button" className="ad-danger" disabled={busy} onClick={logout}>Đăng xuất</button>
        </div>
        <SoonRow title="Xoá tài khoản" desc="Xoá vĩnh viễn kệ sách, bình luận và tiến độ đọc" />
      </section>
    </div>
  );
}
