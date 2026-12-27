"use client";

import Link from "next/link";
import { useCallback, useEffect, useState, type FormEvent } from "react";
import {
  createChapter,
  createStory,
  getChapters,
  getGenres,
  getMyStories,
  publishChapter,
  updateChapter,
  updateStory,
  uploadCover,
  type Genre,
  type StudioChapter,
  type StudioStory,
} from "../../lib/api/studio";
import { getComments, getCommunity, type Comment, type Community } from "../../lib/api/community";
import { formatRating, relativeTime } from "../../lib/format";
import { Cover } from "../domain/CoverArt";

/** Author studio (0.9 step 4): real stories/chapters/cover via the API.
 * The side panels show the selected story's real numbers and comments. */
export function Studio() {
  const [stories, setStories] = useState<StudioStory[]>([]);
  const [genres, setGenres] = useState<Genre[]>([]);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [chapters, setChapters] = useState<StudioChapter[]>([]);
  const [chapterId, setChapterId] = useState<string | null>(null);
  const [title, setTitle] = useState("");
  const [synopsis, setSynopsis] = useState("");
  const [genreSlug, setGenreSlug] = useState("");
  const [chapterTitle, setChapterTitle] = useState("");
  const [body, setBody] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [needLogin, setNeedLogin] = useState(false);
  const [community, setCommunity] = useState<Community | null>(null);
  const [comments, setComments] = useState<Comment[]>([]);

  const selected = stories.find((s) => s.id === selectedId) ?? null;
  const words = body.trim() ? body.trim().split(/\s+/).length : 0;

  const loadStories = useCallback(async (keep?: string) => {
    const result = await getMyStories();
    if (!result.ok) {
      if (result.error.status === 401 || result.error.status === 403) setNeedLogin(true);
      else setError(result.error.message);
      return;
    }
    setStories(result.data.items);
    const next = keep ?? result.data.items[0]?.id ?? null;
    setSelectedId(next);
    const story = result.data.items.find((s) => s.id === next);
    if (story) {
      setTitle(story.title);
      setSynopsis(story.synopsis);
      setGenreSlug(story.genreSlug ?? "");
    }
  }, []);

  useEffect(() => {
    let alive = true;
    void getMyStories().then((result) => {
      if (!alive) return;
      if (!result.ok) {
        if (result.error.status === 401 || result.error.status === 403) setNeedLogin(true);
        else setError(result.error.message);
        return;
      }
      setStories(result.data.items);
      const story = result.data.items[0];
      if (story) {
        setSelectedId(story.id);
        setTitle(story.title);
        setSynopsis(story.synopsis);
        setGenreSlug(story.genreSlug ?? "");
      }
    });
    void getGenres().then((r) => {
      if (alive && r.ok) setGenres(r.data.items);
    });
    return () => {
      alive = false;
    };
  }, []);

  useEffect(() => {
    if (!selectedId) return;
    void getChapters(selectedId).then((result) => {
      if (!result.ok) return setError(result.error.message);
      setChapters(result.data.items);
      const draft = result.data.items.find((c) => c.state === "draft");
      if (draft) {
        setChapterId(draft.id);
        setChapterTitle(draft.title);
        setBody(draft.body);
      } else {
        setChapterId(null);
        setChapterTitle("");
        setBody("");
      }
    });
  }, [selectedId]);

  const selectedSlug = stories.find((s) => s.id === selectedId)?.slug;
  useEffect(() => {
    if (!selectedSlug) return;
    let alive = true;
    void getCommunity(selectedSlug).then((r) => {
      if (alive) setCommunity(r.ok ? r.data : null);
    });
    void getComments(selectedSlug).then((r) => {
      if (alive) setComments(r.ok ? r.data.items : []);
    });
    return () => {
      alive = false;
    };
  }, [selectedSlug]);

  async function run(action: () => Promise<string | null>) {
    setBusy(true);
    setError(null);
    setNotice(null);
    const message = await action();
    setBusy(false);
    if (message) setNotice(message);
  }

  function pickStory(story: StudioStory) {
    setSelectedId(story.id);
    setTitle(story.title);
    setSynopsis(story.synopsis);
    setGenreSlug(story.genreSlug ?? "");
  }

  async function submitStory(event: FormEvent) {
    event.preventDefault();
    await run(async () => {
      const input = { title, synopsis, genreSlug: genreSlug || null };
      const result = selected
        ? await updateStory(selected.id, input)
        : await createStory(input);
      if (!result.ok) {
        setError(result.error.message);
        return null;
      }
      await loadStories(result.data.id);
      return selected ? "Đã lưu truyện." : `Đã tạo truyện “${result.data.title}”.`;
    });
  }

  async function onCover(file: File | undefined) {
    if (!file || !selected) return;
    await run(async () => {
      const result = await uploadCover(selected.id, file);
      if (!result.ok) {
        setError(result.error.message);
        return null;
      }
      await loadStories(selected.id);
      return "Đã tải bìa lên.";
    });
  }

  async function saveDraft(): Promise<StudioChapter | null> {
    if (!selected) return null;
    const input = { title: chapterTitle, body };
    const result = chapterId
      ? await updateChapter(chapterId, input)
      : await createChapter(selected.id, input);
    if (!result.ok) {
      setError(result.error.message);
      return null;
    }
    setChapterId(result.data.id);
    const list = await getChapters(selected.id);
    if (list.ok) setChapters(list.data.items);
    return result.data;
  }

  if (needLogin) {
    return (
      <div className="panel" style={{ marginBottom: 80 }}>
        <h3>Cần đăng nhập bằng tài khoản tác giả</h3>
        <p>Đăng nhập rồi quay lại Studio để viết truyện của bạn.</p>
        <Link className="btn-main" href="/dang-nhap?tiep=/studio">
          Đăng nhập
        </Link>
      </div>
    );
  }

  return (
    <>
      {error && (
        <p className="auth-error" role="alert">
          {error}
        </p>
      )}
      {notice && (
        <p role="status" style={{ fontWeight: 700 }}>
          ✓ {notice}
        </p>
      )}
      <div className="st-grid">
        <aside className="panel" aria-label="Truyện của tôi">
          <h3>Truyện của tôi</h3>
          {stories.map((story) => (
            <button
              key={story.id}
              type="button"
              className={`mybook${story.id === selectedId ? " on" : ""}`}
              aria-pressed={story.id === selectedId}
              onClick={() => pickStory(story)}
            >
              <span style={{ width: 54, flex: "none" }}>
                <Cover
                  story={{
                    slug: story.slug,
                    title: story.title,
                    author: "",
                    genre: story.genre,
                    coverUrl: story.coverUrl,
                  }}
                />
              </span>
              <span>
                <b>{story.title}</b>
                <span>
                  {story.publishedChapterCount} chương đã đăng
                  {story.genre ? ` · ${story.genre}` : ""}
                </span>
              </span>
            </button>
          ))}
          {stories.length === 0 && <p>Chưa có truyện nào. Tạo truyện đầu tiên ở khung bên.</p>}
          <button
            type="button"
            className="btn-ghost"
            onClick={() => {
              setSelectedId(null);
              setTitle("");
              setSynopsis("");
              setGenreSlug("");
              setChapters([]);
              setChapterId(null);
              setChapterTitle("");
              setBody("");
            }}
          >
            + Truyện mới
          </button>

          <h3 style={{ marginTop: 26 }}>Chương</h3>
          {chapters.map((chapter) => (
            <button
              key={chapter.id}
              type="button"
              className={`chapter-row${chapter.id === chapterId ? " on" : ""}`}
              onClick={() => {
                if (chapter.state !== "draft") return;
                setChapterId(chapter.id);
                setChapterTitle(chapter.title);
                setBody(chapter.body);
              }}
              disabled={chapter.state !== "draft"}
            >
              <span>
                {chapter.number ? `Chương ${chapter.number}: ` : "Nháp: "}
                {chapter.title}
              </span>
              <small>{chapter.state === "draft" ? "nháp" : "đã đăng"}</small>
            </button>
          ))}
          {selected && chapters.length === 0 && <p>Chưa có chương nào.</p>}
        </aside>

        <section aria-label="Soạn truyện và chương">
          <form className="panel studio-form" onSubmit={submitStory} style={{ marginBottom: 26 }}>
            <h3>{selected ? "Sửa truyện" : "Truyện mới"}</h3>
            <label>
              Tên truyện
              <input value={title} onChange={(e) => setTitle(e.target.value)} required maxLength={120} />
            </label>
            <label>
              Thể loại
              <select value={genreSlug} onChange={(e) => setGenreSlug(e.target.value)}>
                <option value="">— Chọn thể loại —</option>
                {genres.map((g) => (
                  <option key={g.slug} value={g.slug}>
                    {g.name}
                  </option>
                ))}
              </select>
            </label>
            <label>
              Tóm tắt
              <textarea value={synopsis} onChange={(e) => setSynopsis(e.target.value)} rows={4} maxLength={3000} />
            </label>
            <div className="studio-actions">
              <button type="submit" className="btn-main" disabled={busy}>
                {selected ? "Lưu truyện" : "Tạo truyện"}
              </button>
              {selected && (
                <label className="btn-ghost" style={{ cursor: "pointer" }}>
                  Tải bìa lên
                  <input
                    type="file"
                    accept="image/jpeg,image/png,image/webp"
                    hidden
                    onChange={(e) => void onCover(e.target.files?.[0])}
                  />
                </label>
              )}
              {selected && (
                <Link className="btn-ghost" href={`/truyen/${selected.slug}`}>
                  Xem trang truyện
                </Link>
              )}
            </div>
            {selected && (
              <div style={{ width: 140 }}>
                <Cover
                  story={{
                    slug: selected.slug,
                    title: selected.title,
                    author: "",
                    genre: selected.genre,
                    coverUrl: selected.coverUrl,
                  }}
                />
              </div>
            )}
          </form>

          <div className="editor" aria-label="Soạn chương">
            <div className="ed-bar">
              <span className="ch">
                {selected ? `${selected.title} · ${chapterId ? "sửa nháp" : "chương mới"}` : "Tạo truyện trước khi viết chương"}
              </span>
              <span className="saved" role="status">Bản nháp lưu trên máy chủ</span>
            </div>
            <input
              className="ed-title"
              value={chapterTitle}
              onChange={(e) => setChapterTitle(e.target.value)}
              placeholder="Tên chương"
              aria-label="Tên chương"
              disabled={!selected}
            />
            <textarea
              className="ed-body"
              value={body}
              onChange={(e) => setBody(e.target.value)}
              placeholder="Viết nội dung chương ở đây. Mỗi đoạn cách nhau một dòng trống."
              aria-label="Nội dung chương"
              disabled={!selected}
            />
            <div className="ed-foot">
              <span className="wordcount">
                <b>{words.toLocaleString("vi-VN")}</b> chữ
              </span>
              <button
                type="button"
                className="btn-ghost"
                disabled={busy || !selected}
                onClick={() =>
                  void run(async () => ((await saveDraft()) ? "Đã lưu nháp." : null))
                }
              >
                Lưu nháp
              </button>
              <button
                type="button"
                className="btn-main"
                disabled={busy || !selected}
                onClick={() =>
                  void run(async () => {
                    const draft = await saveDraft();
                    if (!draft) return null;
                    const result = await publishChapter(draft.id);
                    if (!result.ok) {
                      setError(result.error.message);
                      return null;
                    }
                    setChapterId(null);
                    setChapterTitle("");
                    setBody("");
                    if (selected) {
                      const list = await getChapters(selected.id);
                      if (list.ok) setChapters(list.data.items);
                      await loadStories(selected.id);
                    }
                    return `Đã đăng chương ${result.data.number}. Độc giả tìm và đọc được ngay.`;
                  })
                }
              >
                Đăng chương ↗
              </button>
            </div>
          </div>
        </section>

        <aside>
          <div className="panel" style={{ marginBottom: 26 }}>
            <h3>Tổng quan{selected ? ` · ${selected.title}` : ""}</h3>
            {community ? (
              <>
                <div className="stat-row">
                  <span>Lượt đọc</span>
                  <b>{community.reads.toLocaleString("vi-VN")}</b>
                </div>
                <div className="stat-row">
                  <span>Người theo dõi</span>
                  <b>{community.followers.toLocaleString("vi-VN")}</b>
                </div>
                <div className="stat-row">
                  <span>Bình luận</span>
                  <b>{community.comments.toLocaleString("vi-VN")}</b>
                </div>
                <div className="stat-row">
                  <span>Đánh giá</span>
                  <b>
                    ★ {formatRating(community.ratingAverage)} ({community.ratingCount})
                  </b>
                </div>
              </>
            ) : (
              <p>Chưa có số liệu cho truyện này.</p>
            )}
          </div>
          <div className="panel" style={{ marginBottom: 26 }}>
            <h3>Bình luận mới</h3>
            {comments.slice(0, 3).map((c) => (
              <div key={c.id} className="cmt-row">
                <b>{c.author}</b> {c.body}
                <span>{relativeTime(c.createdAt)}</span>
              </div>
            ))}
            {comments.length === 0 && <p>Chưa có bình luận nào.</p>}
          </div>
        </aside>
      </div>
      <div style={{ height: 80 }} />
    </>
  );
}
