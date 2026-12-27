"use client";

import Link from "next/link";
import { useEffect, useState, type FormEvent } from "react";
import { accountApi, getMe, type Me } from "../../lib/api/account";
import { Button } from "../ui/Button";
import { Field } from "../ui/Field";
import { TextArea } from "../ui/TextArea";

function nextPath(): string {
  const tiep = new URLSearchParams(window.location.search).get("tiep");
  return tiep && tiep.startsWith("/") && !tiep.startsWith("//") ? tiep : "/tu-sach";
}

export function LoginForm() {
  const [identifier, setIdentifier] = useState("");
  const [password, setPassword] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  async function submit(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    const result = await accountApi("POST", "/auth/login", {
      email: identifier.trim(),
      password,
    });
    if (result.ok) {
      window.location.assign(nextPath());
      return;
    }
    setBusy(false);
    setError(result.error.message);
  }

  return (
    <form className="auth-card" onSubmit={submit}>
      <Field
        label="Email hoặc tên đăng nhập"
        name="email"
        autoComplete="username"
        required
        value={identifier}
        onChange={(e) => setIdentifier(e.target.value)}
        placeholder="docgia@demo.invalid"
      />
      <Field
        label="Mật khẩu"
        name="password"
        type="password"
        autoComplete="current-password"
        required
        value={password}
        onChange={(e) => setPassword(e.target.value)}
      />
      {error && (
        <p className="auth-error" role="alert">
          {error}
        </p>
      )}
      <Button type="submit" size="lg" loading={busy} className="auth-submit">
        Đăng nhập
      </Button>
      <p className="auth-alt">
        Chưa có tài khoản? <Link href="/dang-ky">Đăng ký</Link>
      </p>
    </form>
  );
}

export function RegisterForm() {
  const [email, setEmail] = useState("");
  const [handle, setHandle] = useState("");
  const [password, setPassword] = useState("");
  const [consent, setConsent] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  async function submit(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    const result = await accountApi("POST", "/auth/register", {
      email: email.trim(),
      password,
      handle: handle.trim().toLowerCase(),
      captcha: "",
      consent,
    });
    if (result.ok) {
      window.location.assign("/tai-khoan");
      return;
    }
    setBusy(false);
    setError(result.error.message);
  }

  return (
    <form className="auth-card" onSubmit={submit}>
      <Field
        label="Email"
        name="email"
        type="email"
        autoComplete="email"
        required
        value={email}
        onChange={(e) => setEmail(e.target.value)}
        placeholder="ban@example.com"
      />
      <Field
        label="Tên đăng nhập"
        name="handle"
        autoComplete="username"
        required
        value={handle}
        onChange={(e) => setHandle(e.target.value)}
        hint="3-24 ký tự a-z, 0-9 và dấu gạch dưới."
        placeholder="doc_gia_moi"
      />
      <Field
        label="Mật khẩu"
        name="password"
        type="password"
        autoComplete="new-password"
        required
        minLength={8}
        maxLength={128}
        value={password}
        onChange={(e) => setPassword(e.target.value)}
        hint="8-128 ký tự."
      />
      <label className="auth-consent">
        <input
          type="checkbox"
          checked={consent}
          onChange={(e) => setConsent(e.target.checked)}
          required
        />
        <span>Tôi đồng ý với điều khoản sử dụng của Tiểu Thuyết Vô Cực.</span>
      </label>
      {error && (
        <p className="auth-error" role="alert">
          {error}
        </p>
      )}
      <Button type="submit" size="lg" loading={busy} className="auth-submit">
        Tạo tài khoản
      </Button>
      <p className="auth-alt">
        Đã có tài khoản? <Link href="/dang-nhap">Đăng nhập</Link>
      </p>
    </form>
  );
}

const ROLE_LABELS: Record<string, string> = {
  reader: "Độc giả",
  author: "Tác giả",
  staff: "Nhân viên",
  admin: "Quản trị viên",
  "staff-moderation": "Kiểm duyệt",
  "staff-support": "Hỗ trợ",
};

type AccountState =
  | { kind: "loading" }
  | { kind: "guest"; message: string }
  | { kind: "user"; me: Me };

export function AccountPanel() {
  const [state, setState] = useState<AccountState>({ kind: "loading" });
  const [displayName, setDisplayName] = useState("");
  const [bio, setBio] = useState("");
  const [note, setNote] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let alive = true;
    getMe().then((result) => {
      if (!alive) return;
      if (result.ok) {
        setState({ kind: "user", me: result.data });
        setDisplayName(result.data.displayName);
        setBio(result.data.bio);
      } else {
        setState({
          kind: "guest",
          message:
            result.error.status === 401
              ? "Bạn chưa đăng nhập."
              : "Chưa kết nối được tới máy chủ tài khoản. Hãy thử lại sau.",
        });
      }
    });
    return () => {
      alive = false;
    };
  }, []);

  async function save(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setNote(null);
    const result = await accountApi<Me>("PATCH", "/me", { displayName, bio });
    setBusy(false);
    if (result.ok) {
      setState({ kind: "user", me: result.data });
      setNote("Đã lưu thay đổi.");
    } else {
      setNote(result.error.message);
    }
  }

  async function logout() {
    setBusy(true);
    await accountApi("POST", "/auth/logout");
    window.location.assign("/");
  }

  if (state.kind === "loading") {
    return (
      <div className="auth-card" aria-busy="true">
        <p>Đang tải tài khoản…</p>
      </div>
    );
  }
  if (state.kind === "guest") {
    return (
      <div className="auth-card">
        <p>{state.message}</p>
        <p className="auth-alt">
          <Link href="/dang-nhap?tiep=/tai-khoan">Đăng nhập</Link> hoặc{" "}
          <Link href="/dang-ky">đăng ký tài khoản mới</Link>.
        </p>
      </div>
    );
  }
  const { me } = state;
  return (
    <div className="auth-card">
      <p className="auth-handle">@{me.handle}</p>
      <p className="auth-roles">
        {me.roles.map((role) => ROLE_LABELS[role] ?? role).join(" · ") || "Độc giả"}
        {me.verified ? "" : " · Email chưa xác minh"}
      </p>
      <form onSubmit={save}>
        <Field
          label="Tên hiển thị"
          name="displayName"
          required
          maxLength={40}
          value={displayName}
          onChange={(e) => setDisplayName(e.target.value)}
        />
        <TextArea
          label="Giới thiệu"
          name="bio"
          maxLength={500}
          value={bio}
          onChange={(e) => setBio(e.target.value)}
          hint="Tối đa 500 ký tự."
        />
        {note && (
          <p className="auth-note" role="status">
            {note}
          </p>
        )}
        <div className="auth-actions">
          <Button type="submit" loading={busy}>
            Lưu thay đổi
          </Button>
          <Link className="btn-ghost" href="/tu-sach">
            Tủ sách của tôi
          </Link>
          <Button type="button" variant="ghost" loading={busy} onClick={logout}>
            Đăng xuất
          </Button>
        </div>
      </form>
    </div>
  );
}
