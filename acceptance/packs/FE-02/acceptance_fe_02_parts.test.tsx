/**
 * Acceptance tests for FE-02: numbers, times, chart, ranking, covers and the bell, without a layout.
 * Written by claude-test-author (ADR-048). PROTECTED: a module branch must not change this file.
 */
import { act, cleanup, render, screen, within } from "@testing-library/react";
import { hydrateRoot } from "react-dom/client";
import { renderToString } from "react-dom/server";
import { afterEach, describe, expect, it, vi } from "vitest";
import { Cover } from "../components/domain/Cover";
import { LineChart, niceTicks } from "../components/domain/LineChart";
import { RankingList } from "../components/domain/RankingList";
import { StatCard } from "../components/domain/StatCard";
import { SearchField } from "../features/search/SearchField";
import { StoryComments } from "../features/story-comments/StoryComments";
import { formatDate, formatDateTime } from "../lib/format/date";
import { formatCompact, formatNumber, formatRating } from "../lib/format/number";
import { TimeAgo } from "../lib/format/TimeAgo";

const AUTHOR = { userId: "01940000-0000-7000-8000-000000000002", penName: "Bút <i>danh</i>", handle: null };
const story = (n: number, title = `Truyện ${n}`) => ({
  id: `01940000-0000-7000-8000-${String(n).padStart(12, "0")}`,
  slug: `truyen-${n}`,
  title,
  author: AUTHOR,
  cover: null,
  lastChapterAt: "2027-01-15T10:00:00Z",
  progress: "ongoing",
  publishedChapterCount: 12,
  ratingAvg: null,
  ratingCount: 0,
  totalReads: 0,
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  vi.resetModules();
  for (const name of ["cookie", "visibilityState", "hidden"]) Reflect.deleteProperty(document, name);
  document.body.replaceChildren();
});

describe("format", () => {
  it("numbers", () => {
    for (const [n, want] of [
      [0, "0"], [999, "999"], [1_000, "1K"], [1_099, "1K"], [1_100, "1,1K"], [1_200, "1,2K"], [1_299, "1,2K"],
      [12_400, "12,4K"], [12_499, "12,4K"], [100_000, "100K"], [999_999, "999,9K"],
      [1_000_000, "1M"], [1_200_000, "1,2M"], [1_299_999, "1,2M"], [123_456_789, "123,4M"],
    ] as const) {
      expect(formatCompact(n), String(n)).toBe(want);
    }
    for (const [n, want] of [[0, "0"], [999, "999"], [1_000, "1.000"], [1_234_567, "1.234.567"]] as const) {
      expect(formatNumber(n)).toBe(want);
    }
    for (const [n, want] of [[4, "4,0"], [4.56, "4,6"], [5, "5,0"], [3.94, "3,9"]] as const) {
      expect(formatRating(n)).toBe(want);
    }
  });

  it("times_are_dates_until_the_browser_runs", async () => {
    // 17:00 UTC is midnight in Vietnam.
    expect(formatDate("2027-01-15T16:59:59Z")).toBe("15/01/2027");
    expect(formatDate("2027-01-15T17:00:00Z")).toBe("16/01/2027");
    expect(formatDateTime("2027-01-15T17:05:00Z")).toBe("16/01/2027 00:05");

    const at = "2027-01-15T17:00:00Z";
    const html = renderToString(<TimeAgo at={at} />);
    expect(html).toContain("16/01/2027");
    expect(html).not.toContain("trước");
    const minute = 60_000;
    const hour = 60 * minute;
    const day = 24 * hour;
    const errors = vi.spyOn(console, "error");
    for (const [age, want] of [
      [-5 * minute, "vừa xong"], [0, "vừa xong"], [minute - 1, "vừa xong"], [minute, "1 phút trước"],
      [hour - 1, "59 phút trước"], [hour, "1 giờ trước"], [day - 1, "23 giờ trước"], [day, "1 ngày trước"],
      [7 * day - 1, "6 ngày trước"], [7 * day, "16/01/2027"],
    ] as const) {
      vi.useFakeTimers({ now: Date.parse(at) + age });
      const box = document.body.appendChild(document.createElement("div"));
      box.innerHTML = html;
      const root = await act(async () => hydrateRoot(box, <TimeAgo at={at} />));
      expect(box.textContent, `${age} ms later`).toBe(want);
      expect(box.querySelector("time")?.getAttribute("datetime")).toBe(at);
      await act(async () => root.unmount());
      vi.useRealTimers();
    }
    expect(errors, "the browser draws the same as the server first").not.toHaveBeenCalled();
  });
});

describe("chart", () => {
  it("nice_ticks", () => {
    for (const [max, step, top] of [
      [0, 1, 4], [1, 1, 4], [4, 1, 4], [5, 1, 5], [6, 2, 6], [7, 2, 8], [10, 2, 10], [11, 5, 15], [25, 5, 25],
      [26, 10, 30], [1_000, 200, 1_000], [1_001, 500, 1_500], [1_234_567, 500_000, 1_500_000],
    ]) {
      const ticks = niceTicks(max);
      expect(ticks.slice(0, 2), `highest value ${max}`).toEqual([0, step]);
      expect(ticks.at(-1), `highest value ${max}`).toBe(top);
    }

    // Against a slow search over every step there is.
    const slow = (max: number, whole: boolean) => {
      const steps: number[] = [];
      for (let k = whole ? 0 : -6; k <= 12; k++) for (const m of [1, 2, 5]) steps.push(m * 10 ** k);
      const need = (step: number) => Math.ceil(Number((max / step).toPrecision(12)));
      const step = steps.find((each) => need(each) + 1 <= 6) ?? NaN;
      const lines = Math.max(need(step), whole ? Math.ceil(4 / step) : 1);
      return Array.from({ length: lines + 1 }, (_, i) => i * step);
    };
    let n = 7;
    for (let i = 0; i < 2_000; i++) {
      n = (n * 48_271) % 2_147_483_647;
      const max = n % 10 ** (1 + (i % 9));
      expect(niceTicks(max), `whole ${max}`).toEqual(slow(max, true));
    }
    expect(niceTicks(0, false)).toEqual([0, 1]);
    for (const max of [0.05, 0.3, 0.5, 0.6, 0.7, 1, 2.5, 4.9, 12.5]) {
      const ticks = niceTicks(max, false);
      const want = slow(max, false);
      expect(ticks.length, `${max}`).toBe(want.length);
      ticks.forEach((tick, i) => expect(tick, `${max}`).toBeCloseTo(want[i], 9));
    }
  });

  it("a_gap_stays_a_gap", () => {
    const values = [3, null, 11, 7, null, 0, 12, 1_234];
    const { container } = render(
      <LineChart
        title="Lượt đọc"
        labels={values.map((_, i) => `ngày ${i + 1}`)}
        series={[{ name: "<b>Truyện</b>", values }]}
        incomplete={1}
      />,
    );
    const svg = container.querySelector("svg");
    if (!svg) throw new Error("no chart");
    expect(svg.getAttribute("aria-hidden"), "screen readers get the table").toBe("true");

    // The axis.
    const lines = [...svg.querySelectorAll("line[data-tick]")];
    const y = new Map(lines.map((line) => [Number(line.getAttribute("data-tick")), Number(line.getAttribute("y1"))]));
    expect([...y.keys()].sort((a, b) => a - b)).toEqual([0, 500, 1_000, 1_500]);
    const texts = [...svg.querySelectorAll("text")].map((text) => text.textContent);
    for (const text of ["0", "500", "1K", "1,5K"]) expect(texts).toContain(text);

    // One path for each unbroken stretch, straight lines only, a dot where a value stands alone.
    const group = svg.querySelector('[data-series="0"]');
    const paths = [...(group?.querySelectorAll("path") ?? [])];
    const points = paths.map((each) => {
      const d = each.getAttribute("d") ?? "";
      expect(d.replace(/[\s,]+/g, " ").trim()).toMatch(/^M ?-?[\d.]+ -?[\d.]+( ?L ?-?[\d.]+ -?[\d.]+)+$/);
      const numbers = (d.match(/-?\d+(\.\d+)?/g) ?? []).map(Number);
      return Array.from({ length: numbers.length / 2 }, (_, i) => [numbers[2 * i], numbers[2 * i + 1]]);
    });
    expect(points.map((each) => each.length), "11–7, 0–12 and the unfinished 12–1,234").toEqual([2, 2, 2]);
    expect(paths.map((each) => Boolean(each.getAttribute("stroke-dasharray")))).toEqual([false, false, true]);
    const dots = [...(group?.querySelectorAll("circle[data-alone]") ?? [])];
    expect(dots.length).toBe(1);

    // Every point lies where its value and its place say.
    const zero = y.get(0) ?? NaN;
    const perUnit = ((y.get(1_500) ?? NaN) - zero) / 1_500;
    expect(perUnit, "upwards").toBeLessThan(0);
    const x0 = Number(dots[0].getAttribute("cx"));
    const stepX = (points[2][1][0] - x0) / 7;
    expect(stepX).toBeGreaterThan(0);
    const all: [number, number, number][] = [
      [0, x0, Number(dots[0].getAttribute("cy"))],
      ...points[0].map(([px, py], i): [number, number, number] => [2 + i, px, py]),
      ...points[1].map(([px, py], i): [number, number, number] => [5 + i, px, py]),
      ...points[2].map(([px, py], i): [number, number, number] => [6 + i, px, py]),
    ];
    for (const [i, px, py] of all) {
      expect(Math.abs(px - (x0 + i * stepX)), `place of value ${i}`).toBeLessThan(0.1);
      expect(Math.abs(py - (zero + (values[i] ?? NaN) * perUnit)), `height of value ${i}`).toBeLessThan(0.1);
    }

    // The same numbers in words.
    const table = screen.getByRole("table", { name: "Lượt đọc" });
    expect(within(table).getByRole("columnheader", { name: "<b>Truyện</b>" })).toBeTruthy();
    const rows = within(table).getAllByRole("row").slice(1);
    expect(rows.map((row) => [within(row).getByRole("rowheader").textContent, within(row).getByRole("cell").textContent])).toEqual(
      ["3", null, "11", "7", null, "0", "12", "1.234"].map((text, i) => [`ngày ${i + 1}`, text ?? "không có dữ liệu"]),
    );
  });

  it("two_series_share_an_axis_and_empty_states", () => {
    const labels = ["a", "b", "c"];
    const view = render(
      <LineChart
        title="So sánh"
        labels={labels}
        series={[{ name: "Tuần này", values: [1, 2, 3] }, { name: "Tuần trước", values: [4, 40, null] }]}
        format={(n) => `${n} lượt`}
      />,
    );
    const ticks = () => [...view.container.querySelectorAll("line[data-tick]")].map((line) => line.getAttribute("data-tick"));
    expect(ticks().sort((a, b) => Number(a) - Number(b))).toEqual(["0", "10", "20", "30", "40"]);
    expect(view.container.querySelectorAll("[data-series]").length).toBe(2);
    expect(screen.getByRole("cell", { name: "40 lượt" })).toBeTruthy();
    expect(view.container.querySelector("svg")?.textContent).toContain("40 lượt");
    // Two lines are told apart by a name that everybody sees, not only by a colour.
    for (const name of ["Tuần này", "Tuần trước"]) {
      expect(screen.getAllByText(name).some((el) => !el.closest("table")), name).toBe(true);
    }

    for (const values of [[], [null, null, null]]) {
      view.rerender(<LineChart title="So sánh" labels={labels.slice(0, values.length)} series={[{ name: "x", values }]} />);
      expect(screen.getByText("Chưa có dữ liệu")).toBeTruthy();
      expect(view.container.querySelector("svg[aria-hidden] line")).toBeNull();
    }
    view.rerender(<LineChart title="So sánh" labels={labels} />);
    expect(view.container.querySelector('[aria-busy="true"]'), "no series yet: loading").not.toBeNull();
    const again = vi.fn();
    view.rerender(<LineChart title="So sánh" labels={labels} error={{ message: "Hỏng rồi", requestId: "r-1", onRetry: again }} />);
    expect(screen.getByRole("alert").textContent).toContain("Hỏng rồi");
    screen.getByRole("button", { name: "Thử lại" }).click();
    expect(again).toHaveBeenCalledTimes(1);
  });

  it("stat_card", () => {
    const view = render(<StatCard label="Lượt đọc" value={1_234_567} previous={1_000_000} />);
    const text = () => view.container.textContent;
    expect(text()).toContain("Lượt đọc");
    expect(text(), "the whole value from the first moment on, no counting up").toContain("1.234.567");
    expect(text()).toContain("tăng 23% so với kỳ trước");
    for (const [value, previous, want] of [
      [50, 100, "giảm 50% so với kỳ trước"], [100, 100, "không đổi so với kỳ trước"], [1_001, 1_000, "không đổi so với kỳ trước"],
    ] as const) {
      view.rerender(<StatCard label="Lượt đọc" value={value} previous={previous} />);
      expect(text()).toContain(want);
    }
    for (const previous of [0, null, undefined]) {
      view.rerender(<StatCard label="Lượt đọc" value={5} previous={previous} />);
      expect(text(), "nothing to divide by").not.toMatch(/kỳ trước|Infinity|NaN|%/);
    }
    view.rerender(<StatCard label="Lượt đọc" value={null} />);
    expect(text()).toContain("không có dữ liệu");
    view.rerender(<StatCard label="Lượt đọc" value={undefined} />);
    expect(view.container.querySelector('[aria-busy="true"]')).not.toBeNull();
  });
});

describe("ranking", () => {
  it("movement_and_reads_in_words", () => {
    const items = [
      { rank: 1, movement: 3, value: 12_400, story: story(1, "<b>Kiếm</b> Tôn") },
      { rank: 2, movement: -2, value: 999, story: story(2) },
      { rank: 3, movement: 0, value: 5, story: story(3) },
      { rank: 4, movement: null, value: 1, story: story(4) },
    ];
    const view = render(<RankingList kind="weekly" items={items} />);
    const rows = () => within(screen.getByRole("list")).getAllByRole("listitem").map((row) => row.textContent ?? "");
    expect(screen.getByRole("list").tagName, "the order means something").toBe("OL");
    ["tăng 3 hạng", "giảm 2 hạng", "giữ hạng", "Mới"].forEach((want, i) => {
      expect(rows()[i]).toContain(want);
      expect(rows()[i]).toContain(String(i + 1));
    });
    expect(screen.getByRole("link", { name: "<b>Kiếm</b> Tôn" }).getAttribute("href")).toBe("/truyen/truyen-1");
    expect(rows()[0]).toContain("Bút <i>danh</i>");
    expect(rows()[0]).toContain("12,4K lượt đọc tuần này");
    for (const [kind, want] of [["monthly", "12,4K lượt đọc tháng này"], ["all_time", "12,4K lượt đọc"]] as const) {
      view.rerender(<RankingList kind={kind} items={items} />);
      expect(rows()[0]).toContain(want);
    }
    for (const kind of ["hot", "new"] as const) {
      view.rerender(<RankingList kind={kind} items={items} />);
      expect(rows()[0], `${kind}: the value is no number of reads`).not.toMatch(/lượt đọc|12,4K/);
    }
    view.rerender(<RankingList kind="hot" items={[]} />);
    expect(screen.getByText("Chưa có truyện nào.")).toBeTruthy();
    expect(screen.queryByRole("list")).toBeNull();
    view.rerender(<RankingList kind="hot" />);
    expect(view.container.querySelector('[aria-busy="true"]')).not.toBeNull();
    view.rerender(<RankingList kind="hot" error={{ message: "Hỏng rồi" }} />);
    expect(screen.getByRole("alert").textContent).toContain("Hỏng rồi");
  });
});

describe("cover", () => {
  /** FNV-1a, 32 bits, over the characters of the id. */
  const pattern = (id: string) => {
    let hash = 0x811c9dc5;
    for (const char of id) hash = Math.imul(hash ^ char.charCodeAt(0), 0x01000193) >>> 0;
    return String(hash % 6);
  };
  const files = { color: "#336699", s: "/media/v/ab/s.webp", m: "/media/v/ab/m.webp", l: "/media/v/ab/l.webp" };

  it("paper_is_always_the_same", () => {
    const used = new Set<string>();
    for (let n = 0; n < 200; n++) {
      const id = story(n).id;
      const html = renderToString(<Cover id={id} title="Kiếm <b>Tôn</b>" cover={null} sizes="100px" />);
      const found = /data-pattern="(\d)"/.exec(html)?.[1] ?? "none";
      expect(found, id).toBe(pattern(id));
      used.add(found);
      expect(html).toContain("Kiếm &lt;b&gt;Tôn&lt;/b&gt;");
      expect(html).not.toContain("<img");
    }
    expect(used.size, "all six patterns are in use").toBe(6);
  });

  it("colour_and_files", () => {
    const html = (color: string) =>
      renderToString(<Cover id={story(1).id} title="T" cover={{ ...files, color }} sizes="100px" />);
    const box = document.createElement("div");
    box.innerHTML = html("#336699");
    const img = box.querySelector("img");
    expect(img?.getAttribute("alt"), "the title stands beside it").toBe("");
    expect(img?.getAttribute("loading")).toBe("lazy");
    expect(box.innerHTML).toContain("#336699");
    expect(box.querySelector("[data-pattern]")).toBeNull();
    for (const bad of ["red;background-image:url(https://evil.test/x)", "url(//evil.test)", "#12345", "red", ""]) {
      const text = html(bad);
      expect(text, bad).not.toContain("evil");
      expect(text, bad).not.toMatch(/background[^"]*:\s*(red|#12345)/);
      expect(text, bad).toContain("<img");
    }
    const first = renderToString(<Cover id={story(1).id} title="T" cover={files} sizes="100px" priority />);
    expect(first).not.toContain('loading="lazy"');
  });

  it("picture_that_failed_before_the_script_ran", async () => {
    const id = story(5).id;
    const element = <Cover id={id} title="Kiếm Tôn" cover={files} sizes="100px" />;
    const box = document.body.appendChild(document.createElement("div"));
    box.innerHTML = renderToString(element);
    // The browser finished with an error before React listened: no `error` event comes any more.
    vi.spyOn(HTMLImageElement.prototype, "complete", "get").mockReturnValue(true);
    vi.spyOn(HTMLImageElement.prototype, "naturalWidth", "get").mockReturnValue(0);
    const root = await act(async () => hydrateRoot(box, element));
    expect(box.querySelector("[data-pattern]")?.getAttribute("data-pattern")).toBe(pattern(id));
    expect(box.querySelector("img")).toBeNull();
    await act(async () => root.unmount());
  });
});

describe("slots", () => {
  it("search_and_story_comments", () => {
    render(<SearchField />);
    const form = screen.getByRole("search") as HTMLFormElement;
    expect([form.getAttribute("action"), form.method]).toEqual(["/tim-kiem", "get"]);
    const field = within(form).getByRole("searchbox", { name: "Tìm truyện" });
    expect(field.getAttribute("name")).toBe("q");
    const empty = render(<StoryComments storyId={story(1).id} slug="truyen-1" />);
    expect(empty.container.innerHTML).toBe("");
  });
});

describe("bell", () => {
  it("asks_only_members_in_a_tab_that_is_seen", async () => {
    vi.useFakeTimers({ now: Date.parse("2027-01-15T10:00:00Z") });
    let cookie = "";
    let visible: DocumentVisibilityState = "visible";
    Object.defineProperties(document, {
      cookie: {
        configurable: true,
        get: () => cookie,
        set: (line: string) => {
          if (/^vc_li=;|max-age=0/i.test(line)) cookie = "";
        },
      },
      visibilityState: { configurable: true, get: () => visible },
      hidden: { configurable: true, get: () => visible === "hidden" },
    });
    const asked: string[] = [];
    let unread = () => Response.json({ count: 120 });
    vi.stubGlobal("fetch", async (input: RequestInfo | URL) => {
      asked.push(String(input));
      if (String(input) === "/api/v1/me/notifications/unread-count") return unread();
      return Response.json({
        id: story(1).id, handle: "binh", displayName: "Bình", bio: "", capabilities: [], roles: ["reader"],
        mfaEnabled: false, verified: true,
      });
    });
    const counts = () => asked.filter((url) => url.endsWith("/unread-count")).length;
    const pass = (ms: number) => act(async () => void (await vi.advanceTimersByTimeAsync(ms)));
    const show = async (next: DocumentVisibilityState) => {
      visible = next;
      await act(async () => void document.dispatchEvent(new Event("visibilitychange")));
      await pass(0);
    };
    const { BellBadge } = await import("../components/layout/BellBadge");
    const { refreshMe } = await import("../lib/auth/me");
    render(<BellBadge />);
    await pass(300_000);
    expect(asked, "a guest").toEqual([]);
    expect(screen.queryByRole("link")).toBeNull();

    cookie = "vc_li=1";
    act(() => refreshMe());
    await pass(0);
    expect(counts()).toBe(1);
    const bell = screen.getByRole("link", { name: /Thông báo.*120 thông báo mới/ });
    expect(bell.getAttribute("href")).toBe("/thong-bao");
    expect(screen.getByText("99+")).toBeTruthy();

    await pass(59_999);
    expect(counts()).toBe(1);
    unread = () => Response.json({ error: { code: "server.busy", message: "", requestId: "r" } }, { status: 503 });
    await pass(1);
    expect(counts()).toBe(2);
    expect(screen.getByText("99+"), "an error keeps the last number").toBeTruthy();

    unread = () => Response.json({ count: 0 });
    await show("hidden");
    await pass(600_000);
    expect(counts(), "nobody looks").toBe(2);
    await show("visible");
    expect(counts(), "at once on coming back").toBe(3);
    expect(screen.getByRole("link", { name: "Thông báo" })).toBeTruthy();
    await show("hidden");
    await show("visible");
    expect(counts(), "but not twice within a minute").toBe(3);

    unread = () => Response.json({ error: { code: "auth.required", message: "", requestId: "r" } }, { status: 401 });
    await pass(60_000);
    expect(counts()).toBe(4);
    expect(screen.queryByRole("link")).toBeNull();
    await pass(600_000);
    expect(counts(), "the session is over").toBe(4);
  });
});
