"use client";

/** Shows nothing of the error itself: its text is for the server log. */
export default function ChapterError() {
  return (
    <main>
      <h1>Đã có lỗi xảy ra</h1>
      <p>Hiện chưa tải được chương này. Vui lòng thử lại sau ít phút.</p>
      <button type="button" onClick={() => window.location.reload()}>
        Thử lại
      </button>
    </main>
  );
}
