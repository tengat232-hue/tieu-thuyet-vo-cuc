import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { StrictMode, useState } from "react";
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { Dialog } from "./Dialog";
import { Sheet } from "./Sheet";
import { showToast, Toaster } from "./Toast";

const root = document.documentElement;
const overflow = () => root.style.overflow;

/**
 * jsdom lacks showModal and close. These stand-ins do what matters here: like in a browser,
 * `close` arrives later, as a task of its own (`closeEvents`).
 */
const proto = HTMLDialogElement.prototype as unknown as Record<string, unknown>;
const before = { showModal: proto.showModal, close: proto.close };
let late: HTMLDialogElement[] = [];

function closeEvents() {
  const due = late;
  late = [];
  for (const dialog of due) act(() => void dialog.dispatchEvent(new Event("close")));
}

/** The browser closes the window by itself, without asking the page. */
function closedByBrowser(dialog: HTMLDialogElement) {
  dialog.close();
  closeEvents();
}

beforeAll(() => {
  proto.showModal = function (this: HTMLDialogElement) {
    this.setAttribute("open", "");
  };
  proto.close = function (this: HTMLDialogElement) {
    if (!this.hasAttribute("open")) return;
    this.removeAttribute("open");
    late.push(this);
  };
});
afterAll(() => {
  Object.assign(proto, before);
});
beforeEach(() => {
  late = [];
  root.style.overflow = "";
});
afterEach(cleanup);

const windowOf = (title: string) => screen.getByText(title).closest("dialog") as HTMLDialogElement;

function Two({ first, second, onClose = () => {} }: { first: boolean; second: boolean; onClose?: () => void }) {
  return (
    <>
      <button>Người mở</button>
      <Dialog open={first} onClose={onClose} title="Một">
        <p>Nội dung một</p>
      </Dialog>
      <Sheet open={second} onClose={onClose} title="Hai">
        <p>Nội dung hai</p>
      </Sheet>
    </>
  );
}

describe("window: the page behind", () => {
  it("a late close event of the first window leaves the lock of the second", () => {
    const onClose = vi.fn();
    const { rerender } = render(<Two first second={false} onClose={onClose} />);
    rerender(<Two first={false} second={false} onClose={onClose} />);
    rerender(<Two first={false} second onClose={onClose} />);
    expect(late).toHaveLength(1);
    closeEvents();
    expect(overflow()).toBe("hidden");
    expect(onClose).not.toHaveBeenCalled();
    rerender(<Two first={false} second={false} onClose={onClose} />);
    closeEvents();
    expect(overflow()).toBe("");
    expect(onClose).not.toHaveBeenCalled();
  });

  it("two windows: closing one keeps the lock, closing both gives it back", () => {
    const { rerender } = render(<Two first second />);
    expect(overflow()).toBe("hidden");
    rerender(<Two first second={false} />);
    closeEvents();
    expect(overflow()).toBe("hidden");
    rerender(<Two first={false} second={false} />);
    closeEvents();
    expect(overflow()).toBe("");
  });

  it("removed while open: the page scrolls again and focus returns", () => {
    render(<button>Người mở</button>);
    const opener = screen.getByRole("button", { name: "Người mở" });
    opener.focus();
    function Page({ shown }: { shown: boolean }) {
      return shown ? (
        <Dialog open onClose={() => {}} title="Ba">
          <button>Bên trong</button>
        </Dialog>
      ) : null;
    }
    const { rerender } = render(<Page shown />);
    screen.getByRole("button", { name: "Bên trong" }).focus();
    expect(overflow()).toBe("hidden");
    rerender(<Page shown={false} />);
    expect(overflow()).toBe("");
    expect(document.activeElement).toBe(opener);
  });

  it("one of two windows removed while open keeps the lock; it is given back once", () => {
    const first = render(<Two first second={false} />);
    const second = render(
      <Dialog open onClose={() => {}} title="Ba">
        <p>Nội dung ba</p>
      </Dialog>,
    );
    first.unmount();
    closeEvents();
    expect(overflow()).toBe("hidden");
    second.unmount();
    expect(overflow()).toBe("");
    const third = render(<Two first second={false} />);
    expect(overflow()).toBe("hidden");
    third.unmount();
    expect(overflow()).toBe("");
  });

  it("the overflow that the page had before comes back", () => {
    root.style.overflow = "clip";
    const { rerender } = render(<Two first={false} second={false} />);
    expect(overflow()).toBe("clip");
    rerender(<Two first second={false} />);
    rerender(<Two first second />);
    expect(overflow()).toBe("hidden");
    rerender(<Two first={false} second />);
    rerender(<Two first={false} second={false} />);
    closeEvents();
    expect(overflow()).toBe("clip");
  });

  it("effects that run twice (StrictMode) lock once and call nobody", () => {
    const onClose = vi.fn();
    const { unmount } = render(
      <StrictMode>
        <Two first second={false} onClose={onClose} />
      </StrictMode>,
    );
    closeEvents();
    expect(windowOf("Một").hasAttribute("open")).toBe(true);
    expect(overflow()).toBe("hidden");
    expect(onClose).not.toHaveBeenCalled();
    unmount();
    expect(overflow()).toBe("");
  });

  it("opener gone: closing works and focus is not forced anywhere", () => {
    function Page({ open, opener }: { open: boolean; opener: boolean }) {
      return (
        <>
          {opener ? <button>Người mở</button> : null}
          <Dialog open={open} onClose={() => {}} title="Một">
            <p>Nội dung</p>
          </Dialog>
        </>
      );
    }
    const { rerender } = render(<Page open={false} opener />);
    screen.getByRole("button", { name: "Người mở" }).focus();
    rerender(<Page open opener />);
    rerender(<Page open opener={false} />);
    rerender(<Page open={false} opener={false} />);
    closeEvents();
    expect(document.activeElement).toBe(document.body);
    expect(overflow()).toBe("");
  });
});

describe("window: nothing had the focus", () => {
  it("opens and closes", () => {
    const active = vi.spyOn(document, "activeElement", "get").mockReturnValue(null);
    try {
      const { rerender } = render(<Two first second={false} />);
      rerender(<Two first={false} second={false} />);
      closeEvents();
      expect(windowOf("Một").hasAttribute("open")).toBe(false);
      expect(overflow()).toBe("");
    } finally {
      active.mockRestore();
    }
  });
});

describe("window: who closes it", () => {
  it("pointer down inside and up on the backdrop keeps it open", () => {
    const onClose = vi.fn();
    render(<Two first second={false} onClose={onClose} />);
    const dialog = windowOf("Một");
    fireEvent.pointerDown(screen.getByText("Nội dung một"));
    fireEvent.pointerUp(dialog);
    fireEvent.click(dialog); // the browser sends the click to the common parent
    expect(onClose).not.toHaveBeenCalled();
    fireEvent.pointerDown(dialog);
    fireEvent.pointerUp(dialog);
    fireEvent.click(dialog);
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("Escape asks the page; a page that keeps `open` keeps its window", () => {
    const onClose = vi.fn();
    render(<Two first second={false} onClose={onClose} />);
    const dialog = windowOf("Một");
    const escape = new Event("cancel", { cancelable: true });
    fireEvent(dialog, escape);
    expect(escape.defaultPrevented).toBe(true);
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(dialog.hasAttribute("open")).toBe(true);
    expect(overflow()).toBe("hidden");
  });

  it("Escape closes when the page agrees, with one call", () => {
    const onClose = vi.fn();
    function Page() {
      const [open, setOpen] = useState(true);
      return (
        <Dialog
          open={open}
          onClose={() => {
            onClose();
            setOpen(false);
          }}
          title="Một"
        >
          <p>Nội dung</p>
        </Dialog>
      );
    }
    render(<Page />);
    fireEvent(windowOf("Một"), new Event("cancel", { cancelable: true }));
    closeEvents();
    expect(windowOf("Một").hasAttribute("open")).toBe(false);
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(overflow()).toBe("");
  });

  it("a `cancel` that cannot be stopped asks once, and the window comes back", () => {
    const onClose = vi.fn();
    render(<Two first second={false} onClose={onClose} />);
    const dialog = windowOf("Một");
    fireEvent(dialog, new Event("cancel", { cancelable: false }));
    expect(onClose).not.toHaveBeenCalled();
    closedByBrowser(dialog);
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(dialog.hasAttribute("open")).toBe(true);
    expect(overflow()).toBe("hidden");
    closedByBrowser(dialog);
    expect(onClose).toHaveBeenCalledTimes(2);
    expect(dialog.hasAttribute("open")).toBe(true);
  });

  it("the `cancel` of a file field inside is not the Escape of the window", () => {
    const onClose = vi.fn();
    render(
      <Dialog open onClose={onClose} title="Một">
        <input type="file" aria-label="Ảnh bìa" />
      </Dialog>,
    );
    fireEvent(screen.getByLabelText("Ảnh bìa"), new Event("cancel", { bubbles: true, cancelable: true }));
    expect(onClose).not.toHaveBeenCalled();
  });

  it("closed and opened again twice before the events arrive: nobody is called", () => {
    const onClose = vi.fn();
    const { rerender } = render(<Two first second={false} onClose={onClose} />);
    for (const open of [false, true, false, true]) rerender(<Two first={open} second={false} onClose={onClose} />);
    expect(late).toHaveLength(2);
    closeEvents();
    expect(onClose).not.toHaveBeenCalled();
    expect(windowOf("Một").hasAttribute("open")).toBe(true);
    expect(overflow()).toBe("hidden");
    closedByBrowser(windowOf("Một"));
    expect(onClose).toHaveBeenCalledTimes(1);
  });
});

describe("message", () => {
  beforeEach(() => void vi.useFakeTimers());
  afterEach(() => {
    cleanup();
    vi.useRealTimers();
  });
  const wait = (ms: number) => act(() => void vi.advanceTimersByTime(ms));
  const undo = { label: "Hoàn tác", run: () => {} };

  it("a message shown by the action of another message stays its full time", () => {
    render(<Toaster />);
    act(() => showToast({ text: "Đã xóa", action: { label: "Hoàn tác", run: () => showToast({ text: "Đã khôi phục" }) } }));
    wait(3000);
    fireEvent.click(screen.getByRole("button", { name: "Hoàn tác" }));
    expect(screen.getByRole("status").textContent).toContain("Đã khôi phục");
    expect(screen.queryByText("Đã xóa")).toBeNull();
    wait(3999);
    expect(screen.getByRole("status")).toBeTruthy();
    wait(1);
    expect(screen.queryByRole("status")).toBeNull();
  });

  it("the button closes its message", () => {
    render(<Toaster />);
    act(() => showToast({ text: "Đã xóa", action: undo }));
    fireEvent.click(screen.getByRole("button", { name: "Hoàn tác" }));
    expect(screen.queryByRole("status")).toBeNull();
  });

  it("with an action it is visible for 10 s, also after a short visit of the pointer", () => {
    render(<Toaster />);
    act(() => showToast({ text: "Đã xóa", action: undo }));
    wait(9999);
    expect(screen.getByRole("status")).toBeTruthy();
    wait(1);
    expect(screen.queryByRole("status")).toBeNull();

    act(() => showToast({ text: "Đã xóa", action: undo }));
    fireEvent.mouseEnter(screen.getByRole("status"));
    wait(500);
    fireEvent.mouseLeave(screen.getByRole("status"));
    wait(9499);
    expect(screen.getByRole("status")).toBeTruthy();
    wait(1);
    expect(screen.queryByRole("status")).toBeNull();
  });

  it("pointer leaves while focus is still inside: it waits for both", () => {
    render(<Toaster />);
    act(() => showToast({ text: "Đã xóa", action: undo }));
    const message = screen.getByRole("status");
    const button = screen.getByRole("button", { name: "Hoàn tác" });
    fireEvent.mouseEnter(message);
    act(() => button.focus());
    fireEvent.mouseLeave(message);
    wait(60_000);
    expect(screen.getByRole("status")).toBeTruthy();
    fireEvent.mouseEnter(message);
    act(() => button.blur());
    wait(60_000);
    expect(screen.getByRole("status")).toBeTruthy();
    fireEvent.mouseLeave(message);
    wait(3999);
    expect(screen.getByRole("status")).toBeTruthy();
    wait(1);
    expect(screen.queryByRole("status")).toBeNull();
  });

  it("focus that moves from button to button has not left", () => {
    render(<Toaster />);
    act(() => showToast({ text: "Đã xóa", action: undo }));
    act(() => screen.getByRole("button", { name: "Hoàn tác" }).focus());
    act(() => screen.getByRole("button", { name: "Đóng thông báo" }).focus());
    wait(60_000);
    expect(screen.getByRole("status")).toBeTruthy();
  });

  it("a new message has its own time, also when the pointer was on the old one", () => {
    render(<Toaster />);
    act(() => showToast({ text: "Một" }));
    fireEvent.mouseEnter(screen.getByRole("status"));
    act(() => showToast({ text: "Hai" }));
    wait(3999);
    expect(screen.getByRole("status").textContent).toContain("Hai");
    wait(1);
    expect(screen.queryByRole("status")).toBeNull();
  });

  it("without a Toaster nobody takes the message", () => {
    const { unmount } = render(<Toaster />);
    unmount();
    const text = vi.fn(() => "Không ai nghe");
    showToast({
      get text() {
        return text();
      },
    });
    expect(text).not.toHaveBeenCalled();
  });
});
