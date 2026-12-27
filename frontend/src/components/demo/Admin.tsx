"use client";

import Link from "next/link";
import { useCallback, useEffect, useState, useSyncExternalStore } from "react";
import { loggedInHint } from "../../lib/api/account";
import {
  getAdminOverview,
  hideComment,
  hideStory,
  type AdminOverview,
} from "../../lib/api/community";

function Kpi({ label, value }: { label: string; value: number }) {
  return (
    <div className="kpi in">
      <span className="lab">{label}</span>
      <b>{value.toLocaleString("vi-VN")}</b>
    </div>
  );
}

/** Admin room with real numbers and hide actions (#367). The backend checks
 * the admin capability on every call; this page only shows what it answers.
 * Review queue, alerts and the live feed are left out on purpose. */
export function Admin() {
  const [data, setData] = useState<AdminOverview | null>(null);
  const [note, setNote] = useState("Đang tải số liệu…");
  const guest = useSyncExternalStore(
    () => () => {},
    () => !loggedInHint(),
    () => false,
  );

  const load = useCallback(() => {
    if (!loggedInHint()) return;
    getAdminOverview().then((r) => {
      if (r.ok) {
        setData(r.data);
        setNote("");
      } else {
        setNote(
          r.error.status === 403
            ? "Tài khoản của bạn không có quyền quản trị."
            : r.error.message,
        );
      }
    });
  }, []);

  useEffect(load, [load]);

  async function toggleStory(id: string, hidden: boolean) {
    const r = await hideStory(id, hidden);
    if (r.ok) load();
    else setNote(r.error.message);
  }

  async function toggleComment(id: string, hidden: boolean) {
    const r = await hideComment(id, hidden);
    if (r.ok) load();
    else setNote(r.error.message);
  }

  if (!data) {
    return (
      <div className="panel">
        <p>{guest ? "Hãy đăng nhập bằng tài khoản quản trị để xem số liệu." : note}</p>
        {guest && (
          <Link className="btn-main" href="/dang-nhap?tiep=%2Fquan-tri">
            Đăng nhập
          </Link>
        )}
      </div>
    );
  }

  return (
    <>
      <div className="kpis">
        <Kpi label="NGƯỜI DÙNG" value={data.users} />
        <Kpi label="TRUYỆN" value={data.stories} />
        <Kpi label="CHƯƠNG ĐÃ ĐĂNG" value={data.chapters} />
        <Kpi label="LƯỢT ĐỌC" value={data.reads} />
      </div>
      {note && <p>{note}</p>}
      <div className="ad-grid">
        <div className="panel">
          <h3>Truyện</h3>
          <div className="sub">Ẩn truyện khỏi trang công khai, hoặc hiện lại</div>
          {data.storyList.map((s) => (
            <div key={s.id} className="queue-row">
              <div>
                <b>{s.title}</b>
                <span>
                  {s.author}
                  {s.hidden ? " · đang ẩn" : ""}
                </span>
              </div>
              <div className="acts">
                <button
                  type="button"
                  className="qbtn"
                  onClick={() => void toggleStory(s.id, !s.hidden)}
                >
                  {s.hidden ? "Hiện lại" : "Ẩn truyện"}
                </button>
              </div>
            </div>
          ))}
          {data.storyList.length === 0 && <p>Chưa có truyện nào.</p>}
        </div>
        <aside className="panel" aria-label="Bình luận gần đây">
          <h3>Bình luận gần đây ({data.comments.toLocaleString("vi-VN")})</h3>
          <div className="sub">Ẩn bình luận khỏi trang truyện/chương</div>
          {data.commentList.map((c) => (
            <div key={c.id} className="queue-row">
              <div>
                <b>{c.author}</b>
                <span>
                  {c.storyTitle}: {c.body}
                  {c.hidden ? " · đang ẩn" : ""}
                </span>
              </div>
              <div className="acts">
                <button
                  type="button"
                  className="qbtn"
                  onClick={() => void toggleComment(c.id, !c.hidden)}
                >
                  {c.hidden ? "Hiện lại" : "Ẩn"}
                </button>
              </div>
            </div>
          ))}
          {data.commentList.length === 0 && <p>Chưa có bình luận nào.</p>}
        </aside>
      </div>
    </>
  );
}
