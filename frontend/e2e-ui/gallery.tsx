/**
 * Every basic component of FE-01 in every state, for the browser tests.
 * Written by the chief engineer (ADR-048). PROTECTED: a module branch must not change this file.
 */
import { useState } from "react";
import { createRoot } from "react-dom/client";
import "../src/app/globals.css";
import { Badge } from "../src/components/ui/Badge";
import { Button, buttonClass } from "../src/components/ui/Button";
import { Chip } from "../src/components/ui/Chip";
import { Dialog } from "../src/components/ui/Dialog";
import { EmptyState } from "../src/components/ui/EmptyState";
import { ErrorState } from "../src/components/ui/ErrorState";
import { Field } from "../src/components/ui/Field";
import { LoadMore } from "../src/components/ui/LoadMore";
import { Select } from "../src/components/ui/Select";
import { Sheet } from "../src/components/ui/Sheet";
import { Skeleton } from "../src/components/ui/Skeleton";
import { Tabs } from "../src/components/ui/Tabs";
import { TextArea } from "../src/components/ui/TextArea";
import { showToast, Toaster } from "../src/components/ui/Toast";

const LONG = "Tên truyện rất dài để xem chữ có xuống dòng đúng hay không trên màn hình hẹp".repeat(2);

function Overlays() {
  const [open, setOpen] = useState<"dialog" | "sheet" | null>(null);
  const content = (
    <>
      <Field label="Lý do" name="reason" />
      <Button onClick={() => setOpen(null)}>Đồng ý</Button>
    </>
  );
  return (
    <section aria-label="Cửa sổ">
      <Button onClick={() => setOpen("dialog")}>Mở hộp thoại</Button>
      <Button onClick={() => setOpen("sheet")}>Mở bảng</Button>
      <Button onClick={() => showToast({ text: "Đã lưu", action: { label: "Hoàn tác", run: () => {} } })}>
        Báo tin
      </Button>
      <Button onClick={() => showToast({ text: "Không lưu được", tone: "danger" })}>Báo lỗi</Button>
      <Dialog open={open === "dialog"} onClose={() => setOpen(null)} title="Xóa chương">
        {content}
      </Dialog>
      <Sheet open={open === "sheet"} onClose={() => setOpen(null)} title="Bình luận">
        {content}
      </Sheet>
    </section>
  );
}

function Interactive() {
  const [tab, setTab] = useState("hot");
  const [on, setOn] = useState(false);
  const [pages, setPages] = useState(1);
  return (
    <section aria-label="Tương tác">
      <Tabs
        label="Bảng xếp hạng"
        active={tab}
        onChange={setTab}
        tabs={[
          { id: "hot", label: "Hot", content: <p>Danh sách hot</p> },
          { id: "week", label: "Tuần", content: <p>Danh sách tuần</p> },
          { id: "month", label: "Tháng", content: <p>Danh sách tháng</p> },
        ]}
      />
      <Chip selected={on} onToggle={setOn}>
        Hoàn thành
      </Chip>
      <p data-testid="pages">Trang {pages}</p>
      <LoadMore
        hasMore={pages < 3}
        onLoad={async () => {
          await new Promise((done) => setTimeout(done, 50));
          setPages((n) => n + 1);
        }}
      />
    </section>
  );
}

function Gallery() {
  return (
    <main>
      <h1>Thành phần cơ bản</h1>
      <section aria-label="Nút">
        {(["primary", "secondary", "ghost", "accent", "danger"] as const).map((variant) => (
          <p key={variant}>
            <Button variant={variant}>Lưu {variant}</Button>
            <Button variant={variant} disabled>
              Tắt {variant}
            </Button>
            <Button variant={variant} loading>
              Đang lưu {variant}
            </Button>
          </p>
        ))}
        <Button size="lg">Lớn</Button>
        <Button aria-label="Yêu thích" icon={<svg viewBox="0 0 20 20" width="20" height="20" />} />
        <a href="#x" className={buttonClass({ variant: "secondary" })}>
          Liên kết
        </a>
      </section>
      <section aria-label="Nhãn">
        <Chip>Tạm ngưng</Chip>
        <Chip tone="success">Đang ra</Chip>
        <Chip tone="danger">Bị ẩn</Chip>
        <Chip selected onToggle={() => {}}>
          Tiên hiệp
        </Chip>
        <Badge count={3} label="thông báo mới" />
        <Badge count={120} label="bình luận mới" />
      </section>
      <section aria-label="Ô nhập">
        <Field label="Tên truyện" name="title" hint="Tối đa 120 ký tự" defaultValue={LONG} />
        <Field label="Email" name="email" type="email" error="Địa chỉ email không hợp lệ." />
        <Field label="Mật khẩu" name="password" type="password" defaultValue="bi-mat-123" />
        <Field label="Bút danh" name="pen" disabled placeholder="Chưa có" />
        <TextArea label="Tóm tắt" name="synopsis" maxLength={20} defaultValue="Mười tám ký tự ở đây" />
        <TextArea label="Ghi chú" name="note" error="Hãy nhập ghi chú." />
        <Select
          label="Tình trạng"
          name="progress"
          options={[
            { value: "ongoing", label: "Đang ra" },
            { value: "completed", label: "Hoàn thành" },
          ]}
        />
      </section>
      <section aria-label="Trạng thái">
        <Skeleton lines={3} />
        <EmptyState title="Tủ sách trống" text="Hãy lưu truyện bạn thích." action={<Button>Tìm truyện</Button>} />
        <ErrorState message="Không tải được danh sách." requestId="0194-abcd" onRetry={() => {}} />
      </section>
      <Interactive />
      <Overlays />
      <Toaster />
    </main>
  );
}

const theme = new URLSearchParams(location.search).get("theme");
if (theme) document.documentElement.dataset.theme = theme;
createRoot(document.getElementById("root") as HTMLElement).render(<Gallery />);
