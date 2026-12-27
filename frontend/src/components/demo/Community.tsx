"use client";

import { useCallback, useEffect, useState } from "react";
import { loggedInHint } from "../../lib/api/account";
import { formatRating } from "../../lib/format";
import {
  getComments,
  getCommunity,
  postComment,
  putRating,
  type Comment,
  type Community,
} from "../../lib/api/community";

/** Rating stars + follower/read/comment counts from the real API (#367). */
export function RatingPanel({ slug }: { slug: string }) {
  const [data, setData] = useState<Community | null>(null);
  const [note, setNote] = useState("");

  useEffect(() => {
    let alive = true;
    getCommunity(slug).then((r) => {
      if (alive && r.ok) setData(r.data);
    });
    return () => {
      alive = false;
    };
  }, [slug]);

  async function rate(score: number) {
    if (!loggedInHint()) {
      window.location.assign(`/dang-nhap?tiep=${encodeURIComponent(`/truyen/${slug}`)}`);
      return;
    }
    const r = await putRating(slug, score);
    if (r.ok) {
      setData(r.data);
      setNote("Đã ghi đánh giá của bạn.");
    } else {
      setNote(r.error.message);
    }
  }

  if (!data) return null;
  return (
    <div className="community-panel" aria-label="Đánh giá và người theo dõi">
      <div className="stars" role="radiogroup" aria-label="Đánh giá truyện từ 1 đến 5 sao">
        {[1, 2, 3, 4, 5].map((score) => (
          <button
            key={score}
            type="button"
            role="radio"
            aria-checked={data.myRating === score}
            aria-label={`${score} sao`}
            className={data.myRating && score <= data.myRating ? "rate-star on" : "rate-star"}
            onClick={() => void rate(score)}
          >
            ★
          </button>
        ))}
        <span>
          {data.ratingAverage
            ? `${formatRating(data.ratingAverage)} · ${data.ratingCount} đánh giá`
            : "Chưa có đánh giá"}
        </span>
      </div>
      <div className="community-nums">
        <span>{data.followers.toLocaleString("vi-VN")} người theo dõi</span>
        <span>{data.reads.toLocaleString("vi-VN")} lượt đọc</span>
        <span>{data.comments.toLocaleString("vi-VN")} bình luận</span>
      </div>
      {note && <p className="community-note">{note}</p>}
    </div>
  );
}

function CommentForm({
  slug,
  chapter,
  parentId,
  placeholder,
  onDone,
}: {
  slug: string;
  chapter?: number;
  parentId?: string;
  placeholder: string;
  onDone: () => void;
}) {
  const [body, setBody] = useState("");
  const [note, setNote] = useState("");
  const [busy, setBusy] = useState(false);

  async function submit() {
    if (!loggedInHint()) {
      window.location.assign(
        `/dang-nhap?tiep=${encodeURIComponent(window.location.pathname)}`,
      );
      return;
    }
    setBusy(true);
    const r = await postComment(slug, body, chapter, parentId);
    setBusy(false);
    if (r.ok) {
      setBody("");
      setNote("");
      onDone();
    } else {
      setNote(r.error.message);
    }
  }

  return (
    <div className="comment-form">
      <textarea
        value={body}
        maxLength={2000}
        rows={parentId ? 2 : 3}
        placeholder={placeholder}
        aria-label={placeholder}
        onChange={(e) => setBody(e.target.value)}
      />
      <div className="comment-form-row">
        <span>{note || `${body.length}/2000`}</span>
        <button
          type="button"
          className="btn-main"
          disabled={busy || body.trim() === ""}
          onClick={() => void submit()}
        >
          {parentId ? "Trả lời" : "Gửi bình luận"}
        </button>
      </div>
    </div>
  );
}

/** Comments on a story or one chapter, one reply level, plain text (#367).
 * React escapes the text; nothing is ever rendered as HTML. */
export function Comments({ slug, chapter }: { slug: string; chapter?: number }) {
  const [items, setItems] = useState<Comment[] | null>(null);
  const [replyTo, setReplyTo] = useState<string | null>(null);

  const load = useCallback(() => {
    getComments(slug, chapter).then((r) => {
      if (r.ok) setItems(r.data.items);
    });
  }, [slug, chapter]);

  useEffect(load, [load]);

  return (
    <section className="block comments" aria-labelledby="comments-h">
      <div className="shead">
        <h2 id="comments-h">
          Bình <em>luận</em>
        </h2>
        <span className="sub">{chapter ? `Chương ${chapter}` : "Về truyện này"}</span>
      </div>
      <CommentForm
        slug={slug}
        chapter={chapter}
        placeholder="Viết bình luận của bạn…"
        onDone={load}
      />
      {items === null ? (
        <p>Đang tải bình luận…</p>
      ) : items.length === 0 ? (
        <p>Chưa có bình luận nào. Hãy là người đầu tiên.</p>
      ) : (
        items.map((c) => (
          <article key={c.id} className="comment">
            <header>
              <b>{c.author}</b>
              <time dateTime={c.createdAt}>
                {new Date(c.createdAt).toLocaleString("vi-VN")}
              </time>
            </header>
            <p>{c.body}</p>
            <button
              type="button"
              className="comment-reply-btn"
              onClick={() => setReplyTo(replyTo === c.id ? null : c.id)}
            >
              Trả lời
            </button>
            {c.replies.map((r) => (
              <article key={r.id} className="comment reply">
                <header>
                  <b>{r.author}</b>
                  <time dateTime={r.createdAt}>
                    {new Date(r.createdAt).toLocaleString("vi-VN")}
                  </time>
                </header>
                <p>{r.body}</p>
              </article>
            ))}
            {replyTo === c.id && (
              <CommentForm
                slug={slug}
                chapter={chapter}
                parentId={c.id}
                placeholder={`Trả lời ${c.author}…`}
                onDone={() => {
                  setReplyTo(null);
                  load();
                }}
              />
            )}
          </article>
        ))
      )}
    </section>
  );
}
