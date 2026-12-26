import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { useState } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { Badge } from "./Badge";
import { Button, buttonClass } from "./Button";
import { Chip } from "./Chip";
import { Dialog } from "./Dialog";
import { EmptyState } from "./EmptyState";
import { ErrorState } from "./ErrorState";
import { Field } from "./Field";
import { LoadMore } from "./LoadMore";
import { Select } from "./Select";
import { Sheet } from "./Sheet";
import { Skeleton } from "./Skeleton";
import { Tabs } from "./Tabs";
import { TextArea } from "./TextArea";
import { showToast, Toaster } from "./Toast";

afterEach(cleanup);

describe("Button", () => {
  it("loading is busy and ignores clicks; classes name variant and size", () => {
    const onClick = vi.fn();
    render(
      <Button variant="danger" size="lg" loading onClick={onClick}>
        Xóa
      </Button>,
    );
    const button = screen.getByRole("button", { name: "Xóa" });
    expect(button.getAttribute("aria-busy")).toBe("true");
    fireEvent.click(button);
    expect(onClick).not.toHaveBeenCalled();
    expect(buttonClass({ variant: "ghost" })).toContain("ui-btn-ghost");
    expect(buttonClass()).toContain("ui-btn-primary");
    expect(buttonClass({ size: "lg" })).toContain("ui-btn-lg");
  });

  it("a normal button clicks and shows its icon", () => {
    const onClick = vi.fn();
    render(
      <Button icon={<span data-testid="icon" />} onClick={onClick}>
        Lưu
      </Button>,
    );
    fireEvent.click(screen.getByRole("button", { name: "Lưu" }));
    expect(onClick).toHaveBeenCalledTimes(1);
    expect(screen.getByTestId("icon")).toBeTruthy();
  });
});

describe("Chip", () => {
  it("toggles with aria-pressed, plain chip is a label", () => {
    const onToggle = vi.fn();
    render(
      <>
        <Chip selected onToggle={onToggle}>
          Tiên hiệp
        </Chip>
        <Chip tone="success">Đang ra</Chip>
      </>,
    );
    const chip = screen.getByRole("button", { name: /Tiên hiệp/ });
    expect(chip.getAttribute("aria-pressed")).toBe("true");
    fireEvent.click(chip);
    expect(onToggle).toHaveBeenCalledWith(false);
    expect(screen.getByText("Đang ra").tagName).toBe("SPAN");
  });
});

describe("fields", () => {
  it("Field: hint, error wins, password shows and hides", () => {
    render(
      <>
        <Field label="Tên truyện" name="title" hint="Tối đa 120 ký tự" />
        <Field label="Email" name="email" hint="gợi ý" error="Email không hợp lệ." />
        <Field label="Mật khẩu" name="password" type="password" />
      </>,
    );
    expect(screen.getByLabelText("Tên truyện").getAttribute("aria-describedby")).toBe("field-title-hint");
    const email = screen.getByLabelText("Email");
    expect(email.getAttribute("aria-invalid")).toBe("true");
    expect(email.getAttribute("aria-describedby")).toBe("field-email-error");
    const password = screen.getByLabelText("Mật khẩu");
    fireEvent.click(screen.getByRole("button", { name: "Hiện mật khẩu" }));
    expect(password.getAttribute("type")).toBe("text");
    fireEvent.click(screen.getByRole("button", { name: "Ẩn mật khẩu" }));
    expect(password.getAttribute("type")).toBe("password");
  });

  it("TextArea counter appears from 80% and Select lists options", () => {
    render(
      <>
        <TextArea label="Tóm tắt" name="synopsis" maxLength={20} defaultValue="123456789012345" />
        <Select
          label="Tình trạng"
          name="progress"
          error="Hãy chọn."
          options={[
            { value: "ongoing", label: "Đang ra" },
            { value: "completed", label: "Hoàn thành" },
          ]}
        />
      </>,
    );
    expect(screen.queryByText("15/20")).toBeNull();
    fireEvent.change(screen.getByLabelText("Tóm tắt"), { target: { value: "1234567890123456" } });
    expect(screen.getByText("16/20")).toBeTruthy();
    const select = screen.getByLabelText("Tình trạng");
    expect(select.getAttribute("aria-invalid")).toBe("true");
    expect(screen.getByRole("option", { name: "Hoàn thành" })).toBeTruthy();
  });
});

describe("Tabs", () => {
  it("arrows wrap, Home and End jump, one tab stop", () => {
    function Harness() {
      const [active, setActive] = useState("hot");
      return (
        <Tabs
          label="Bảng xếp hạng"
          active={active}
          onChange={setActive}
          tabs={[
            { id: "hot", label: "Hot", content: <p>hot</p> },
            { id: "week", label: "Tuần", content: <p>tuần</p> },
          ]}
        />
      );
    }
    render(<Harness />);
    const hot = screen.getByRole("tab", { name: "Hot" });
    const week = screen.getByRole("tab", { name: "Tuần" });
    expect(hot.getAttribute("tabindex")).toBe("0");
    expect(week.getAttribute("tabindex")).toBe("-1");
    fireEvent.keyDown(hot, { key: "ArrowLeft" });
    expect(week.getAttribute("aria-selected")).toBe("true");
    expect(screen.getByRole("tabpanel").textContent).toBe("tuần");
    fireEvent.keyDown(week, { key: "Home" });
    expect(hot.getAttribute("aria-selected")).toBe("true");
    fireEvent.keyDown(hot, { key: "End" });
    expect(week.getAttribute("aria-selected")).toBe("true");
    fireEvent.click(hot);
    expect(hot.getAttribute("aria-selected")).toBe("true");
  });
});

describe("Dialog and Sheet", () => {
  it("open locks scroll, close returns focus and calls onClose", () => {
    // jsdom lacks showModal/close on <dialog>; put a stand-in there.
    const proto = HTMLDialogElement.prototype as unknown as Record<string, unknown>;
    proto.showModal = function (this: HTMLDialogElement) {
      this.setAttribute("open", "");
    };
    proto.close = function (this: HTMLDialogElement) {
      this.removeAttribute("open");
      this.dispatchEvent(new Event("close"));
    };
    function Harness() {
      const [open, setOpen] = useState<"dialog" | "sheet" | null>(null);
      return (
        <>
          <button onClick={() => setOpen("dialog")}>Mở hộp thoại</button>
          <button onClick={() => setOpen("sheet")}>Mở bảng</button>
          <Dialog open={open === "dialog"} onClose={() => setOpen(null)} title="Xóa chương">
            <p>Nội dung</p>
          </Dialog>
          <Sheet open={open === "sheet"} onClose={() => setOpen(null)} title="Bình luận">
            <p>Nội dung</p>
          </Sheet>
        </>
      );
    }
    render(<Harness />);
    const opener = screen.getByRole("button", { name: "Mở hộp thoại" });
    opener.focus();
    fireEvent.click(opener);
    expect(document.documentElement.style.overflow).toBe("hidden");
    expect(screen.getByText("Xóa chương")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Đóng" }));
    expect(document.documentElement.style.overflow).toBe("");
    expect(document.activeElement).toBe(opener);
    fireEvent.click(screen.getByRole("button", { name: "Mở bảng" }));
    expect(document.documentElement.style.overflow).toBe("hidden");
    fireEvent.click(screen.getByRole("button", { name: "Đóng" }));
    expect(document.documentElement.style.overflow).toBe("");
  });
});

describe("Toast", () => {
  it("status, alert replaces, action runs", () => {
    const run = vi.fn();
    render(<Toaster />);
    act(() => showToast({ text: "Đã lưu", action: { label: "Hoàn tác", run } }));
    expect(screen.getByRole("status").textContent).toContain("Đã lưu");
    fireEvent.click(screen.getByRole("button", { name: "Hoàn tác" }));
    expect(run).toHaveBeenCalledTimes(1);
    act(() => showToast({ text: "Đã lưu" }));
    act(() => showToast({ text: "Không lưu được", tone: "danger" }));
    expect(screen.getByRole("alert").textContent).toContain("Không lưu được");
    expect(screen.queryByText("Đã lưu")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Đóng thông báo" }));
    expect(screen.queryByRole("alert")).toBeNull();
  });
});

describe("states and counts", () => {
  it("Badge caps at 99+, Skeleton lines, Empty and Error states", () => {
    const onRetry = vi.fn();
    const { container } = render(
      <>
        <Badge count={120} label="bình luận mới" />
        <Badge count={3} label="thông báo mới" />
        <Skeleton lines={3} />
        <EmptyState title="Tủ sách trống" text="Hãy lưu truyện." action={<button>Tìm truyện</button>} />
        <ErrorState message="Không tải được." requestId="0194-abcd" onRetry={onRetry} />
      </>,
    );
    expect(screen.getByText("99+")).toBeTruthy();
    expect(screen.getByText(/120 bình luận mới/)).toBeTruthy();
    expect(container.querySelectorAll(".ui-skeleton-line")).toHaveLength(3);
    expect(screen.getByText("Tủ sách trống")).toBeTruthy();
    expect(screen.getByText(/0194-abcd/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Thử lại" }));
    expect(onRetry).toHaveBeenCalledTimes(1);
  });

  it("LoadMore: double click loads once, gone at the end", async () => {
    let finish: () => void = () => {};
    const onLoad = vi.fn(() => new Promise<void>((resolve) => (finish = resolve)));
    const { rerender } = render(<LoadMore hasMore onLoad={onLoad} />);
    const button = screen.getByRole("button", { name: "Xem thêm" });
    fireEvent.click(button);
    fireEvent.click(button);
    expect(onLoad).toHaveBeenCalledTimes(1);
    finish();
    await Promise.resolve();
    rerender(<LoadMore hasMore={false} onLoad={onLoad} />);
    expect(screen.queryByRole("button", { name: "Xem thêm" })).toBeNull();
  });
});

describe("more behaviour", () => {
  it("Dialog backdrop click closes only when allowed; Escape close syncs", () => {
    const onClose = vi.fn();
    const { rerender, container } = render(
      <Dialog open onClose={onClose} title="Xóa chương">
        <p>Nội dung</p>
      </Dialog>,
    );
    const dialog = container.querySelector("dialog") as HTMLDialogElement;
    fireEvent.click(dialog);
    expect(onClose).toHaveBeenCalledTimes(1);
    rerender(
      <Dialog open onClose={onClose} title="Xóa chương" closeOnBackdrop={false}>
        <p>Nội dung</p>
      </Dialog>,
    );
    fireEvent.click(dialog);
    expect(onClose).toHaveBeenCalledTimes(1);
    fireEvent(dialog, new Event("close"));
    expect(onClose).toHaveBeenCalledTimes(2);
  });

  it("Toast auto-dismisses, action toast waits longer, hover pauses", () => {
    vi.useFakeTimers();
    try {
      render(<Toaster />);
      act(() => showToast({ text: "Đã lưu" }));
      act(() => vi.advanceTimersByTime(3999));
      expect(screen.getByRole("status")).toBeTruthy();
      act(() => vi.advanceTimersByTime(1));
      expect(screen.queryByRole("status")).toBeNull();
      act(() => showToast({ text: "Đã lưu", action: { label: "Hoàn tác", run: () => {} } }));
      act(() => vi.advanceTimersByTime(4000));
      expect(screen.getByRole("status")).toBeTruthy();
      fireEvent.mouseEnter(screen.getByRole("status"));
      act(() => vi.advanceTimersByTime(10000));
      expect(screen.getByRole("status")).toBeTruthy();
      fireEvent.mouseLeave(screen.getByRole("status"));
      act(() => vi.advanceTimersByTime(8000));
      expect(screen.queryByRole("status")).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });

  it("fields without hint or error have no description; controlled textarea counts", () => {
    render(
      <>
        <Field label="Bút danh" name="pen" />
        <TextArea label="Ghi chú" name="note" hint="Ngắn thôi" maxLength={10} value="12345678" readOnly />
        <Select label="Thể loại" name="genre" hint="Chọn một" options={[{ value: "a", label: "Tiên hiệp" }]} />
      </>,
    );
    expect(screen.getByLabelText("Bút danh").getAttribute("aria-describedby")).toBeNull();
    expect(screen.getByLabelText("Bút danh").getAttribute("aria-invalid")).toBeNull();
    expect(screen.getByText("8/10")).toBeTruthy();
    expect(screen.getByLabelText("Ghi chú").getAttribute("aria-describedby")).toBe("field-note-hint");
    expect(screen.getByLabelText("Thể loại").getAttribute("aria-describedby")).toBe("field-genre-hint");
  });

  it("small badge, default skeleton, bare states, chip tones", () => {
    const { container } = render(
      <>
        <Badge count={99} label="thông báo mới" />
        <Skeleton />
        <EmptyState title="Trống" />
        <ErrorState message="Hỏng rồi." />
        <Chip tone="danger">Bị ẩn</Chip>
        <Chip>Thường</Chip>
      </>,
    );
    expect(screen.getByText("99")).toBeTruthy();
    expect(container.querySelectorAll(".ui-skeleton-line")).toHaveLength(1);
    expect(screen.getByText("Trống")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Thử lại" })).toBeNull();
    expect(screen.getByText("Bị ẩn").className).toContain("ui-chip-danger");
    expect(screen.getByText("Thường").className).toBe("ui-chip");
  });

  it("LoadMore recovers after a failed load", async () => {
    const onLoad = vi.fn(() => Promise.reject(new Error("mạng")));
    render(<LoadMore hasMore onLoad={onLoad} />);
    const button = screen.getByRole("button", { name: "Xem thêm" });
    await act(async () => {
      fireEvent.click(button);
    });
    expect(button.getAttribute("aria-busy")).toBeNull();
    await act(async () => {
      fireEvent.click(button);
    });
    expect(onLoad).toHaveBeenCalledTimes(2);
  });
});

describe("rendered contract", () => {
  it("Button variants, sizes, type, disabled and extra class", () => {
    render(
      <>
        <Button variant="secondary">Phụ</Button>
        <Button variant="ghost" size="lg" type="submit" className="extra">
          Gửi
        </Button>
        <Button variant="accent" disabled>
          Viết truyện
        </Button>
      </>,
    );
    expect(screen.getByRole("button", { name: "Phụ" }).className).toBe("ui-btn ui-btn-secondary");
    const submit = screen.getByRole("button", { name: "Gửi" });
    expect(submit.className).toBe("ui-btn ui-btn-ghost ui-btn-lg extra");
    expect(submit.getAttribute("type")).toBe("submit");
    expect(submit.getAttribute("aria-busy")).toBeNull();
    const accent = screen.getByRole("button", { name: "Viết truyện" }) as HTMLButtonElement;
    expect(accent.className).toContain("ui-btn-accent");
    expect(accent.disabled).toBe(true);
    expect(buttonClass({ variant: "danger", size: "lg" })).toBe("ui-btn ui-btn-danger ui-btn-lg");
  });

  it("Chip selected shows a check; unselected toggle reports true", () => {
    const onToggle = vi.fn();
    render(
      <Chip selected={false} onToggle={onToggle}>
        Hoàn thành
      </Chip>,
    );
    const chip = screen.getByRole("button", { name: "Hoàn thành" });
    expect(chip.textContent).toBe("Hoàn thành");
    fireEvent.click(chip);
    expect(onToggle).toHaveBeenCalledWith(true);
  });

  it("Field custom id, disabled and placeholder pass through", () => {
    render(<Field label="Bút danh" name="pen" id="pen-id" disabled placeholder="Chưa có" />);
    const input = screen.getByLabelText("Bút danh") as HTMLInputElement;
    expect(input.id).toBe("pen-id");
    expect(input.disabled).toBe(true);
    expect(input.placeholder).toBe("Chưa có");
    expect(input.className).toBe("ui-input");
  });

  it("Tabs with an unknown active id fall back to the first tab", () => {
    render(
      <Tabs
        label="Xếp hạng"
        active="missing"
        onChange={() => {}}
        tabs={[
          { id: "a", label: "A", content: <p>nội dung a</p> },
          { id: "b", label: "B", content: <p>nội dung b</p> },
        ]}
      />,
    );
    expect(screen.getByRole("tab", { name: "A" }).getAttribute("aria-selected")).toBe("true");
    expect(screen.getByRole("tabpanel").textContent).toBe("nội dung a");
    fireEvent.keyDown(screen.getByRole("tab", { name: "A" }), { key: "x" });
    expect(screen.getByRole("tab", { name: "A" }).getAttribute("aria-selected")).toBe("true");
  });

  it("Dialog closed by prop returns focus and does not call onClose again", () => {
    const onClose = vi.fn();
    function Harness({ open }: { open: boolean }) {
      return (
        <>
          <button>Người mở</button>
          <Dialog open={open} onClose={onClose} title="Xóa chương">
            <p>Nội dung</p>
          </Dialog>
        </>
      );
    }
    const { rerender, container } = render(<Harness open={false} />);
    const opener = screen.getByRole("button", { name: "Người mở" });
    opener.focus();
    rerender(<Harness open />);
    const dialog = container.querySelector("dialog") as HTMLDialogElement;
    expect(dialog.hasAttribute("open")).toBe(true);
    expect(dialog.className).toBe("ui-dialog");
    rerender(<Harness open={false} />);
    expect(dialog.hasAttribute("open")).toBe(false);
    expect(onClose).not.toHaveBeenCalled();
    expect(document.activeElement).toBe(opener);
    expect(document.documentElement.style.overflow).toBe("");
  });

  it("Sheet carries the sheet class; inner click does not close", () => {
    const onClose = vi.fn();
    const { container } = render(
      <Sheet open onClose={onClose} title="Bình luận">
        <p>Bên trong</p>
      </Sheet>,
    );
    const dialog = container.querySelector("dialog") as HTMLDialogElement;
    expect(dialog.className).toBe("ui-dialog ui-sheet");
    fireEvent.click(screen.getByText("Bên trong"));
    expect(onClose).not.toHaveBeenCalled();
  });

  it("Toast danger class, focus pauses, blur re-arms", () => {
    vi.useFakeTimers();
    try {
      render(<Toaster />);
      act(() => showToast({ text: "Lỗi", tone: "danger", action: { label: "Thử lại", run: () => {} } }));
      const toast = screen.getByRole("alert");
      expect(toast.className).toContain("ui-toast-danger");
      fireEvent.focus(screen.getByRole("button", { name: "Thử lại" }));
      act(() => vi.advanceTimersByTime(10000));
      expect(screen.getByRole("alert")).toBeTruthy();
      fireEvent.blur(screen.getByRole("button", { name: "Thử lại" }));
      act(() => vi.advanceTimersByTime(8000));
      expect(screen.queryByRole("alert")).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });

  it("Skeleton class merge, EmptyState action, ErrorState without request id", () => {
    const { container } = render(
      <>
        <Skeleton lines={2} className="wide" />
        <EmptyState title="Trống" action={<button>Tìm</button>} />
        <ErrorState message="Hỏng." onRetry={() => {}} />
      </>,
    );
    expect(container.querySelector(".ui-skeleton")?.className).toBe("ui-skeleton wide");
    expect(screen.getByRole("button", { name: "Tìm" })).toBeTruthy();
    expect(screen.queryByText(/Mã yêu cầu/)).toBeNull();
    expect(screen.getByRole("alert").className).toContain("ui-state-error");
  });
});

describe("focus and exact rendering", () => {
  it("Tabs move focus with selection and wire ids", () => {
    function Harness() {
      const [active, setActive] = useState("hot");
      return (
        <Tabs
          label="Bảng xếp hạng"
          active={active}
          onChange={setActive}
          tabs={[
            { id: "hot", label: "Hot", content: <p>hot</p> },
            { id: "week", label: "Tuần", content: <p>tuần</p> },
            { id: "month", label: "Tháng", content: <p>tháng</p> },
          ]}
        />
      );
    }
    render(<Harness />);
    const hot = screen.getByRole("tab", { name: "Hot" });
    const week = screen.getByRole("tab", { name: "Tuần" });
    const month = screen.getByRole("tab", { name: "Tháng" });
    expect(hot.id).toBe("tab-hot");
    expect(hot.getAttribute("aria-controls")).toBe("tabpanel-hot");
    expect(screen.getByRole("tabpanel").id).toBe("tabpanel-hot");
    expect(screen.getByRole("tabpanel").getAttribute("aria-labelledby")).toBe("tab-hot");
    expect(screen.getByRole("tablist").getAttribute("aria-label")).toBe("Bảng xếp hạng");
    expect(hot.className).toBe("ui-tab");
    hot.focus();
    fireEvent.keyDown(hot, { key: "ArrowRight" });
    expect(document.activeElement).toBe(week);
    fireEvent.keyDown(week, { key: "ArrowRight" });
    expect(document.activeElement).toBe(month);
    fireEvent.keyDown(month, { key: "ArrowRight" });
    expect(document.activeElement).toBe(hot);
    fireEvent.keyDown(hot, { key: "ArrowLeft" });
    expect(document.activeElement).toBe(month);
    fireEvent.keyDown(month, { key: "Home" });
    expect(document.activeElement).toBe(hot);
    fireEvent.keyDown(hot, { key: "End" });
    expect(document.activeElement).toBe(month);
  });

  it("exact classes and ids of fields, chip, skeleton, loadmore busy", async () => {
    let finish: () => void = () => {};
    render(
      <>
        <Field label="Email" name="email" error="Sai." />
        <TextArea label="Tóm tắt" name="synopsis" hint="Ngắn" maxLength={10} defaultValue="1234567" />
        <Select label="Loại" name="kind" options={[{ value: "a", label: "A" }]} />
        <Chip onToggle={() => {}}>Lọc</Chip>
        <Skeleton lines={2} />
        <LoadMore hasMore onLoad={() => new Promise<void>((resolve) => (finish = resolve))} />
      </>,
    );
    expect(screen.getByLabelText("Email").className).toBe("ui-input");
    expect(screen.getByText("Sai.").id).toBe("field-email-error");
    expect(screen.getByText("Sai.").className).toBe("ui-error");
    const area = screen.getByLabelText("Tóm tắt");
    expect(area.className).toBe("ui-input");
    expect(screen.queryByText("7/10")).toBeNull();
    fireEvent.change(area, { target: { value: "12345678" } });
    expect(screen.getByText("8/10").className).toBe("ui-counter");
    expect(screen.getByText("Ngắn").id).toBe("field-synopsis-hint");
    expect(screen.getByText("Ngắn").className).toBe("ui-hint");
    expect(screen.getByLabelText("Loại").className).toBe("ui-input");
    const chip = screen.getByRole("button", { name: "Lọc" });
    expect(chip.getAttribute("aria-pressed")).toBe("false");
    expect(chip.className).toBe("ui-chip");
    const more = screen.getByRole("button", { name: "Xem thêm" });
    fireEvent.click(more);
    expect(more.getAttribute("aria-busy")).toBe("true");
    expect(more.className).toContain("ui-btn-secondary");
    await act(async () => finish());
    expect(more.getAttribute("aria-busy")).toBeNull();
  });

  it("Button defaults and Dialog title wiring", () => {
    render(
      <>
        <Button>Lưu</Button>
        <Dialog open onClose={() => {}} title="Xóa chương">
          <p>Nội dung</p>
        </Dialog>
      </>,
    );
    const button = screen.getByRole("button", { name: "Lưu" });
    expect(button.className).toBe("ui-btn ui-btn-primary");
    expect(button.getAttribute("type")).toBe("button");
    expect(buttonClass({})).toBe("ui-btn ui-btn-primary");
    const title = screen.getByText("Xóa chương");
    expect(title.className).toBe("ui-dialog-title");
    const dialog = title.closest("dialog") as HTMLDialogElement;
    expect(dialog.getAttribute("aria-labelledby")).toBe(title.id);
    expect(title.id).not.toBe("");
  });

  it("Toast without a Toaster is a no-op; unmount detaches", () => {
    expect(() => showToast({ text: "Không ai nghe" })).not.toThrow();
    const { unmount } = render(<Toaster />);
    act(() => showToast({ text: "Một" }));
    expect(screen.getByRole("status").className).toBe("ui-toast");
    unmount();
    expect(() => showToast({ text: "Hai" })).not.toThrow();
  });
});

describe("defaults", () => {
  it("button without handler, field types, select and textarea wiring", () => {
    const { container } = render(
      <>
        <Button>Không handler</Button>
        <Field label="Tên" name="name" />
        <Field label="Mật khẩu" name="pw" type="password" />
        <Select label="Loại" name="kind" hint="Chọn" error="Sai" options={[{ value: "a", label: "A" }]} />
        <TextArea label="Ghi chú" name="note" error="Thiếu" maxLength={5} value="1234" readOnly />
        <Skeleton />
        <Tabs label="Trống" active="x" onChange={() => {}} tabs={[]} />
      </>,
    );
    fireEvent.click(screen.getByRole("button", { name: "Không handler" }));
    expect((screen.getByLabelText("Tên") as HTMLInputElement).type).toBe("text");
    expect(screen.getByLabelText("Mật khẩu").className).toBe("ui-input ui-input-password");
    const select = screen.getByLabelText("Loại");
    expect(select.id).toBe("field-kind");
    expect(select.getAttribute("aria-describedby")).toBe("field-kind-error");
    expect(screen.getByText("Sai").id).toBe("field-kind-error");
    const area = screen.getByLabelText("Ghi chú");
    expect(area.getAttribute("aria-invalid")).toBe("true");
    expect(area.getAttribute("aria-describedby")).toBe("field-note-error");
    expect(screen.getByText("4/5")).toBeTruthy();
    expect(container.querySelector(".ui-skeleton")?.className).toBe("ui-skeleton");
    expect(screen.queryByRole("tabpanel")).toBeNull();
    expect(screen.getByRole("tablist").className).toBe("ui-tabs");
  });

  it("second Toaster takes over; unmounting the first keeps the second", () => {
    const first = render(<Toaster />);
    render(<Toaster />);
    first.unmount();
    act(() => showToast({ text: "Vẫn hiện" }));
    expect(screen.getByRole("status").textContent).toContain("Vẫn hiện");
  });
});
