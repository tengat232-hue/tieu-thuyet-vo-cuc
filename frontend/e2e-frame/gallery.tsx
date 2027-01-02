/**
 * The common parts of FE-02 for the browser tests: `/?part=cards`, `/?part=table`, and the
 * protected frame at every address that starts with `/khu-vuc`.
 * Written by claude-test-author (ADR-048). PROTECTED: a module branch must not change this file.
 */
import { useState } from "react";
import { createRoot } from "react-dom/client";
import "../src/app/globals.css";
import { LineChart } from "../src/components/domain/LineChart";
import { DataTable, useAddress, type Column } from "../src/components/domain/DataTable";
import { RankingList } from "../src/components/domain/RankingList";
import { StoryCard } from "../src/components/domain/StoryCard";
import { StoryGrid } from "../src/components/domain/StoryGrid";
import { StoryRow } from "../src/components/domain/StoryRow";
import { AppShell } from "../src/components/layout/AppShell";
import { Toaster } from "../src/components/ui/Toast";
import { browserApi } from "../src/lib/api/browser";

const id = (n: number) => `01940000-0000-7000-8000-${String(n).padStart(12, "0")}`;
/** Long without a space, right to left, and a mark that turns everything after it around. */
const TITLES = [
  "W".repeat(120),
  "قصة السيف العظيم",
  "Kiếm\u202eTôn Vô Cực",
  "<script>window.hacked = true</script>",
  "Kiếm Tôn Vô Cực 🗡️".normalize("NFD"),
];

const story = (n: number) => ({
  id: id(n),
  slug: `truyen-${n}`,
  title: TITLES[n] ?? `Truyện số ${n}`,
  author: { userId: id(900 + n), penName: n === 0 ? "M".repeat(80) : n === 1 ? "كاتب" : `Tác giả ${n}`, handle: null },
  // Every 6th has no picture, every 6th + 1 a file that is missing, every 6th + 2 one that is broken.
  cover:
    n % 6 === 0
      ? null
      : Object.fromEntries([
          ["color", "#336699"],
          ...["s", "m", "l"].map((size) => [size, `/media/v/${["", "missing", "broken"][n % 6] ?? `ok${n}`}/${size}.webp`]),
        ]),
  lastChapterAt: "2020-01-15T10:00:00Z",
  progress: ["ongoing", "completed", "hiatus", "khac"][n % 4],
  publishedChapterCount: 12_400,
  ratingAvg: n === 3 ? null : 4.56,
  ratingCount: 12,
  totalReads: 1_234_567,
}) as unknown as Parameters<typeof StoryCard>[0]["story"];

function Cards() {
  return (
    <main>
      <h1>Thẻ truyện</h1>
      <StoryGrid label="Lưới" stories={Array.from({ length: 24 }, (_, n) => story(n))} />
      <p data-testid="after">Sau lưới</p>
      <section aria-label="Hàng">
        {[0, 1, 2, 3, 4].map((n) => (
          <StoryRow key={n} story={story(n)} />
        ))}
      </section>
      <section aria-label="Gọn">
        <StoryCard story={story(0)} variant="compact" />
      </section>
      <section aria-label="Bảng xếp hạng">
        <RankingList kind="weekly" items={[0, 1, 2].map((n) => ({ rank: n + 1, movement: n - 1, value: 12_400, story: story(n) }))} />
      </section>
      <section aria-label="Biểu đồ">
        <LineChart
          title="Lượt đọc 24 giờ"
          labels={Array.from({ length: 24 }, (_, hour) => `${hour} giờ`)}
          series={[{ name: "Lượt đọc", values: Array.from({ length: 24 }, (_, hour) => (hour === 5 ? null : hour * 51_440)) }]}
        />
      </section>
      <section aria-label="Lưới trống">
        <StoryGrid label="Trống" stories={[]} empty="Tủ sách trống." />
      </section>
      <section aria-label="Lưới đang tải">
        <StoryGrid label="Đang tải" />
      </section>
      <section aria-label="Lưới lỗi">
        <StoryGrid label="Lỗi" error={{ message: "Không tải được danh sách." }} />
      </section>
    </main>
  );
}

type Person = { id: string; name: string; reads: number | null };
const PEOPLE: Person[] = [
  { id: "p1", name: "Đức", reads: 30 },
  { id: "p2", name: "An", reads: null },
  { id: "p3", name: "<b>Ánh</b>", reads: 4 },
  { id: "p4", name: "Dũng", reads: 30 },
  { id: "p5", name: "Bình", reads: 200 },
  ...Array.from({ length: 40 }, (_, i) => ({ id: `x${i}`, name: `Người ${i}`, reads: 1_000 + i })),
];
const COLUMNS: Column<Person>[] = [
  { key: "ten", label: "Tên", render: (row) => row.name, sortBy: (row) => row.name },
  { key: "luot", label: "Lượt đọc", render: (row) => (row.reads === null ? "–" : String(row.reads)), sortBy: (row) => row.reads, numeric: true },
  { key: "ghi-chu", label: "Ghi chú", render: () => <input aria-label="Ghi chú" defaultValue="một hai" /> },
];

function Table() {
  const [address] = useAddress(["trang-thai"]);
  const [opened, setOpened] = useState("");
  const all = new URLSearchParams(location.search).get("dong") !== "it";
  return (
    <main>
      <h1>Bảng</h1>
      <button>Trước bảng</button>
      <DataTable
        caption="Người dùng"
        columns={COLUMNS}
        rows={all ? PEOPLE : PEOPLE.slice(0, 5)}
        rowKey={(row) => row.id}
        filters={[{ key: "trang-thai", label: "Trạng thái", options: [{ value: "khoa", label: "Bị khóa" }, { value: "mo", label: "Đang mở" }] }]}
        onOpen={(row) => setOpened(row.id)}
      />
      <button>Sau bảng</button>
      <p data-testid="opened">{opened}</p>
      <p data-testid="filter">{address["trang-thai"] ?? "không"}</p>
      <DataTable caption="Trống" columns={COLUMNS} rows={[]} rowKey={(row) => row.id} empty="Không có ai." />
      <DataTable caption="Đang tải" columns={COLUMNS} rows={undefined} rowKey={(row) => row.id} />
      <DataTable caption="Lỗi" columns={COLUMNS} rows={undefined} rowKey={(row) => row.id} error={{ message: "Không tải được bảng." }} />
    </main>
  );
}

/** The draft lives in the page alone: it is empty again when the frame draws its content anew. */
function Inside() {
  return (
    <main>
      <h1>Bên trong</h1>
      <label>
        Bản nháp <input />
      </label>
      <button onClick={() => void browserApi.get("/api/v1/me/library", {})}>Hỏi máy chủ</button>
    </main>
  );
}

function App() {
  if (location.pathname === "/dang-nhap") return <h1>Trang đăng nhập</h1>;
  if (location.pathname.startsWith("/khu-vuc")) {
    return (
      <AppShell
        title="Khu vực thử"
        cap="moderation.queue.view"
        guestPaths={["/khu-vuc/mo"]}
        nav={[
          { href: "/khu-vuc", label: "Tổng quan" },
          { href: "/khu-vuc/truyen", label: "Truyện" },
          { href: "/khu-vuc/nguoi-dung", label: "Người dùng", cap: "user.view" },
          { href: "/khu-vuc/khoa", label: "Khóa", cap: "user.ban" },
        ]}
      >
        <Inside />
      </AppShell>
    );
  }
  return new URLSearchParams(location.search).get("part") === "table" ? <Table /> : <Cards />;
}

createRoot(document.getElementById("root") as HTMLElement).render(
  <>
    <App />
    <Toaster />
  </>,
);
