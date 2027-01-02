/**
 * Unit acceptance tests for UI-04: the rules of the reader as plain functions, and its signals.
 * Written by claude-test-author (ADR-048). PROTECTED: a module branch must not change this file.
 */
import { createHash } from "node:crypto";
import { act, cleanup, render } from "@testing-library/react";
import fc from "fast-check";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ReaderComments } from "./features/reader-comments/ReaderComments";
import { moveBars } from "./features/reader-nav/bars";
import { keyTurn, swipeTurn, tapAction } from "./features/reader-nav/gestures";
import { Presence } from "./features/reader-progress/Presence";
import { TrustedRead } from "./features/reader-progress/TrustedRead";
import { findPlace } from "./features/reader-progress/place";
import { applySettings, DEFAULT_SETTINGS, parseSettings, SETTINGS_KEY } from "./features/reader-settings/settings";
import { SETTINGS_SCRIPT, SETTINGS_SCRIPT_HASH } from "./features/reader-settings/settings-script";

const CHAPTER = "0190b5a0-0000-7000-8000-00000000000a";
const OTHER = "0190b5a0-0000-7000-8000-00000000000b";

describe("settings", () => {
  const root = document.documentElement;
  const clean = () => {
    for (const { name } of [...root.attributes]) root.removeAttribute(name);
  };
  const look = () => ({
    attributes: Object.fromEntries(
      [...root.attributes].filter(({ name }) => name !== "style").map(({ name, value }) => [name, value]),
    ),
    style: Object.fromEntries([...root.style].sort().map((name) => [name, root.style.getPropertyValue(name)])),
  });
  const systemIsDark = (dark: boolean) =>
    vi.stubGlobal("matchMedia", (query: string) => ({ matches: dark && query.includes("dark"), media: query }));
  const runScript = () => new Function(SETTINGS_SCRIPT)() as unknown;

  beforeEach(() => {
    clean();
    localStorage.clear();
    systemIsDark(false);
  });
  afterEach(() => {
    clean();
    localStorage.clear();
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
  });

  const FULL = {
    size: 22,
    line: 2,
    width: 560,
    font: "sans",
    theme: "sepia",
    align: "justify",
    edgeTap: true,
    comments: false,
  } as const;
  const DEFAULTS = {
    size: 18,
    line: 1.75,
    width: 680,
    font: "serif",
    theme: "system",
    align: "left",
    edgeTap: false,
    comments: true,
  };

  it("bad_values", () => {
    expect(SETTINGS_KEY).toBe("vc_reader");
    expect(DEFAULT_SETTINGS).toEqual(DEFAULTS);
    expect(parseSettings(JSON.stringify(FULL)), "the good case").toEqual(FULL);
    expect(JSON.stringify(FULL).length).toBeLessThanOrEqual(200);

    for (const raw of [null, "", "{", "null", "[]", "7", '"sepia"', "true", "<img src=x onerror=alert(1)>"]) {
      expect(parseSettings(raw), String(raw)).toEqual(DEFAULTS);
    }
    const padded = (length: number) => JSON.stringify(FULL).padEnd(length, " ");
    expect(parseSettings(padded(200)), "200 characters").toEqual(FULL);
    expect(parseSettings(padded(201)), "201 characters").toEqual(DEFAULTS);

    const wrong: Record<keyof typeof FULL, unknown[]> = {
      size: [15, 27, 999, 18.5, -18, "20", null, [20], {}, true],
      line: [1, 1.6, 2.5, "2", null, [2]],
      width: [559, 561, 1e9, "800", null, "100vw;}"],
      font: ["Serif", "serif ", "url(x)", "constructor", "toString", 0, null, ["sans"]],
      theme: ["<img>", "dark", "Night", "__proto__", "constructor", "hasOwnProperty", 1, null, ["night"]],
      align: ["right", "center", "valueOf", 1, null, ["justify"]],
      edgeTap: ["true", 1, null, {}, "false"],
      comments: ["false", 0, null, {}, ""],
    };
    for (const [field, values] of Object.entries(wrong)) {
      for (const value of values) {
        const raw = JSON.stringify({ ...FULL, [field]: value });
        const want = { ...FULL, [field]: DEFAULTS[field as keyof typeof DEFAULTS] };
        expect(parseSettings(raw), `${field} = ${JSON.stringify(value)}: only this one is the default`).toEqual(want);
      }
    }
    const right: Partial<Record<keyof typeof FULL, unknown[]>> = {
      size: Array.from({ length: 11 }, (_, i) => 16 + i),
      line: [1.5, 1.75, 2],
      width: [560, 680, 800],
      font: ["serif", "sans"],
      theme: ["system", "light", "sepia", "night"],
      align: ["left", "justify"],
      edgeTap: [true, false],
      comments: [true, false],
    };
    for (const [field, values] of Object.entries(right)) {
      for (const value of values) {
        expect(parseSettings(JSON.stringify({ [field]: value }))).toEqual({ ...DEFAULTS, [field]: value });
      }
    }
    const extra = parseSettings('{"__proto__":{"theme":"night"},"size":20,"admin":true}');
    expect(extra, "nothing unknown comes along").toEqual({ ...DEFAULTS, size: 20 });
    expect(Object.keys(extra).sort()).toEqual(Object.keys(DEFAULTS).sort());
    expect(({} as { theme?: string }).theme).toBeUndefined();
  });

  it("script_does_what_the_page_does", () => {
    const values = {
      size: fc.constantFrom<unknown>(15, 16, 18, 22, 26, 27, "20", 999, null),
      line: fc.constantFrom<unknown>(1.5, 1.75, 2, 3, "2"),
      width: fc.constantFrom<unknown>(560, 680, 800, 801, "1px;"),
      font: fc.constantFrom<unknown>("serif", "sans", "toString", '"><img>', ["sans"]),
      theme: fc.constantFrom<unknown>("system", "light", "sepia", "night", "<img>", "constructor", ["night"]),
      align: fc.constantFrom<unknown>("left", "justify", "right", ["justify"]),
      edgeTap: fc.constantFrom<unknown>(true, false, 1),
      comments: fc.constantFrom<unknown>(true, false, 0),
    };
    const some = fc.oneof(
      fc.record(values, { requiredKeys: [] }).map((v) => JSON.stringify(v)),
      fc.record(values).map((v) => JSON.stringify(v).padEnd(201, " ")),
      fc.constantFrom(null, "", "{", "null", "[]", "7", "nonsense"),
    );
    fc.assert(
      fc.property(some, fc.boolean(), (raw, dark) => {
        systemIsDark(dark);
        localStorage.clear();
        if (raw !== null) localStorage.setItem(SETTINGS_KEY, raw);
        clean();
        applySettings(parseSettings(raw));
        const want = look();
        clean();
        runScript();
        expect(look()).toEqual(want);
      }),
      { numRuns: 500 },
    );

    // Both could be wrong in the same way.
    systemIsDark(false);
    localStorage.setItem(SETTINGS_KEY, JSON.stringify(FULL));
    clean();
    runScript();
    expect(look()).toEqual({
      attributes: {
        "data-theme": "sepia",
        "data-reader-font": "sans",
        "data-reader-edge-tap": "on",
        "data-reader-comments": "off",
      },
      style: {
        "--reader-size": "22px",
        "--reader-line": "2",
        "--reader-width": "560px",
        "--reader-align": "justify",
      },
    });
    for (const [theme, dark, want] of [
      ["system", true, "night"],
      ["system", false, null],
      ["light", true, null],
      ["night", false, "night"],
    ] as const) {
      systemIsDark(dark);
      localStorage.setItem(SETTINGS_KEY, JSON.stringify({ theme }));
      root.setAttribute("data-theme", "sepia");
      applySettings(parseSettings(localStorage.getItem(SETTINGS_KEY)));
      expect(root.getAttribute("data-theme"), `change to ${theme}, dark system: ${dark}`).toBe(want);
      clean();
      runScript();
      expect(root.getAttribute("data-theme"), `script: ${theme}, dark system: ${dark}`).toBe(want);
    }
  });

  it("script_is_small_fixed_and_safe", () => {
    expect(new TextEncoder().encode(SETTINGS_SCRIPT).length).toBeLessThan(1024);
    expect(SETTINGS_SCRIPT, "React writes such a text into the page unchanged").not.toMatch(/[<>&"']/);
    expect(SETTINGS_SCRIPT_HASH).toBe(`sha256-${createHash("sha256").update(SETTINGS_SCRIPT, "utf8").digest("base64")}`);
    vi.spyOn(Storage.prototype, "getItem").mockImplementation(() => {
      throw new DOMException("denied", "SecurityError");
    });
    expect(runScript).not.toThrow();
    expect(root.style.getPropertyValue("--reader-size"), "the defaults without storage").toBe("18px");
  });
});

describe("swipe", () => {
  const swipe = { startX: 200, width: 360, dx: -120, dy: 0, ms: 200, touches: 1, selected: false };

  it("table", () => {
    const table: [string, Partial<typeof swipe>, "next" | "prev" | null][] = [
      ["to the left", {}, "next"],
      ["to the right", { dx: 120 }, "prev"],
      ["79 px", { dx: -79 }, null],
      ["80 px", { dx: -80 }, "next"],
      ["79 px to the right", { dx: 79 }, null],
      ["80 px to the right", { dx: 80 }, "prev"],
      ["dy just under dx/2", { dx: -100, dy: 49.9 }, "next"],
      ["dy = dx/2", { dx: -100, dy: 50 }, null],
      ["dy a little more", { dx: -100, dy: 50.1 }, null],
      ["upwards just under", { dx: 100, dy: -49.9 }, "prev"],
      ["upwards = dx/2", { dx: 100, dy: -50 }, null],
      ["599 ms", { ms: 599 }, "next"],
      ["600 ms", { ms: 600 }, null],
      ["601 ms", { ms: 601 }, null],
      ["left edge 23", { startX: 23, dx: 120 }, null],
      ["left edge 24", { startX: 24, dx: 120 }, "prev"],
      ["left edge 25", { startX: 25, dx: 120 }, "prev"],
      ["right edge 337", { startX: 337 }, null],
      ["right edge 336", { startX: 336 }, "next"],
      ["right edge 335", { startX: 335 }, "next"],
      ["two fingers", { touches: 2 }, null],
      ["selected text", { selected: true }, null],
      ["a tap", { dx: 0 }, null],
      ["scrolling", { dx: 10, dy: 400 }, null],
    ];
    for (const [name, change, want] of table) expect(swipeTurn({ ...swipe, ...change }), name).toBe(want);
  });

  it("taps", () => {
    for (const [x, edgeTap, want] of [
      [180, false, "bars"],
      [119, false, null],
      [121, false, "bars"],
      [239, false, "bars"],
      [241, false, null],
      [180, true, "bars"],
      [119, true, "prev"],
      [121, true, "bars"],
      [239, true, "bars"],
      [241, true, "next"],
    ] as const) {
      expect(tapAction({ x, width: 360, edgeTap }), `${x}, edge ${edgeTap}`).toBe(want);
    }
  });

  it("keys", () => {
    document.body.innerHTML =
      '<p id="text">a</p><input id="field"><input id="slider" type="range"><textarea id="area"></textarea>' +
      '<select id="select"></select><div contenteditable="true"><b id="edited">b</b></div>';
    const press = (id: string, init: KeyboardEventInit, before?: (event: KeyboardEvent) => void) => {
      let got: unknown = "not heard";
      const hear = (event: KeyboardEvent) => {
        before?.(event);
        got = keyTurn(event);
      };
      window.addEventListener("keydown", hear);
      document.getElementById(id)!.dispatchEvent(
        new KeyboardEvent("keydown", { bubbles: true, cancelable: true, ...init }),
      );
      window.removeEventListener("keydown", hear);
      return got;
    };
    try {
      expect(press("text", { key: "ArrowRight" })).toBe("next");
      expect(press("text", { key: "ArrowLeft" })).toBe("prev");
      for (const key of ["ArrowUp", "ArrowDown", " ", "Enter", "PageDown", "d"]) expect(press("text", { key }), key).toBeNull();
      for (const id of ["field", "slider", "area", "select", "edited"]) {
        expect(press(id, { key: "ArrowRight" }), id).toBeNull();
        expect(press(id, { key: "ArrowLeft" }), id).toBeNull();
      }
      for (const modifier of ["altKey", "ctrlKey", "metaKey", "shiftKey"]) {
        expect(press("text", { key: "ArrowLeft", [modifier]: true }), modifier).toBeNull();
      }
      expect(press("text", { key: "ArrowRight", repeat: true }), "a key that is held down").toBeNull();
      expect(press("text", { key: "ArrowRight" }, (e) => e.preventDefault()), "somebody else took it").toBeNull();
      document.body.insertAdjacentHTML("beforeend", "<dialog open></dialog>");
      expect(press("text", { key: "ArrowRight" }), "under an open window").toBeNull();
    } finally {
      document.body.innerHTML = "";
    }
  });
});

describe("bars", () => {
  const after = (moves: number[], shown = true) =>
    moves.reduce((state, dy) => moveBars(state, dy), { shown, sum: 0 }).shown;

  it("change_after_24_px_in_one_direction", () => {
    expect(after([23])).toBe(true);
    expect(after([24])).toBe(false);
    expect(after([10, 10, 3])).toBe(true);
    expect(after([10, 10, 4])).toBe(false);
    expect(after([-23], false)).toBe(false);
    expect(after([-24], false)).toBe(true);
    expect(after([23, -1, 23]), "the sum starts again when the direction changes").toBe(true);
    expect(after([23, -1, 24])).toBe(false);
    expect(after([23, 0, 1]), "standing still is no direction").toBe(false);
    expect(after(Array.from({ length: 1000 }, (_, i) => (i % 2 ? -20 : 20))), "a trembling finger").toBe(true);
    expect(after([500, -23]), "a long way down does not make the way up longer").toBe(false);
    expect(after([500, -24])).toBe(true);
  });
});

describe("place", () => {
  /** The simple search: the first paragraph whose lower edge is below the line. */
  const simple = (bottoms: number[], line: number) => {
    for (let i = 0; i < bottoms.length; i += 1) if (bottoms[i] > line) return i;
    return bottoms.length - 1;
  };

  it("binary_equals_linear", () => {
    expect(findPlace([], 0)).toBe(-1);
    expect(findPlace([10], 9)).toBe(0);
    expect(findPlace([10], 10), "after the last one: the last one").toBe(0);
    expect(findPlace([10, 20, 30], 9.9)).toBe(0);
    expect(findPlace([10, 20, 30], 10), "an edge on the line is not below it").toBe(1);
    expect(findPlace([10, 20, 30], 1000)).toBe(2);
    expect(findPlace([10, 20, 30], -5)).toBe(0);

    fc.assert(
      fc.property(
        fc.array(fc.integer({ min: 0, max: 900 }), { minLength: 5000, maxLength: 5000 }),
        fc.array(fc.double({ min: -0.1, max: 1.1, noNaN: true }), { minLength: 500, maxLength: 500 }),
        (heights, parts) => {
          let sum = 0;
          const bottoms = heights.map((height) => (sum += height));
          let most = 0;
          let reads = 0;
          const counted = new Proxy(bottoms, {
            get(target, key) {
              if (typeof key === "string" && /^\d+$/.test(key)) reads += 1;
              return Reflect.get(target, key) as unknown;
            },
          });
          const edges = parts.map((part, i) => (i % 2 ? sum * part : bottoms[Math.abs(Math.trunc(part * 4999)) % 5000]));
          for (const line of edges) {
            reads = 0;
            const got = findPlace(counted, line);
            most = Math.max(most, reads);
            if (got !== simple(bottoms, line)) expect({ line, got }).toEqual({ line, got: simple(bottoms, line) });
          }
          expect(most, "a binary search looks at 14 of 5,000 places at most").toBeLessThanOrEqual(14);
        },
      ),
      { numRuns: 20 },
    );
  });
});

/** What the page sends. jsdom has no `sendBeacon`. */
let sent: { url: string; body: string }[] = [];
const bodies = () => sent.map(({ body }) => JSON.parse(body) as Record<string, number>);

function placeAt(pct: number): void {
  const top = pct * 100 - 1000;
  Object.defineProperty(window, "innerHeight", { value: 1000, configurable: true });
  for (const name of ["scrollY", "pageYOffset"]) Object.defineProperty(window, name, { value: top, configurable: true });
  for (const [name, value] of [["scrollHeight", 10_000], ["clientHeight", 1000], ["scrollTop", top]] as const) {
    Object.defineProperty(document.documentElement, name, { value, configurable: true });
  }
}
const tell = (target: EventTarget, type: string) =>
  act(() => {
    target.dispatchEvent(new Event(type, { bubbles: true }));
  });
function scrollTo(pct: number): void {
  placeAt(pct);
  tell(window, "scroll");
}
function setVisible(visible: boolean): void {
  Object.defineProperty(document, "visibilityState", { value: visible ? "visible" : "hidden", configurable: true });
  Object.defineProperty(document, "hidden", { value: !visible, configurable: true });
  tell(document, "visibilitychange");
}
const pass = (ms: number) =>
  act(() => {
    vi.advanceTimersByTime(ms);
  });
/** Reads on for `ms`: the reader scrolls a little every 30 s. */
function readFor(ms: number, pct: number): void {
  for (let left = ms; left > 0; left -= 30_000) {
    scrollTo(pct);
    pass(Math.min(left, 30_000));
  }
}

function signalsBefore() {
  vi.useFakeTimers();
  vi.setSystemTime(new Date("2027-01-15T10:00:00Z"));
  sent = [];
  // A beacon is a Blob, which cannot be read at once: keep the text it is made of.
  const RealBlob = Blob;
  vi.stubGlobal(
    "Blob",
    class extends RealBlob {
      words: string;
      constructor(parts: BlobPart[], options?: BlobPropertyBag) {
        super(parts, options);
        this.words = parts.join("");
      }
    },
  );
  Object.defineProperty(navigator, "sendBeacon", {
    value: (url: string, body: string | { words: string }) => {
      sent.push({ url, body: typeof body === "string" ? body : body.words });
      return true;
    },
    configurable: true,
  });
  localStorage.clear();
  placeAt(10);
  setVisible(true);
}
function signalsAfter() {
  cleanup();
  Reflect.deleteProperty(navigator, "sendBeacon");
  Reflect.deleteProperty(document, "visibilityState");
  Reflect.deleteProperty(document, "hidden");
  for (const name of ["scrollHeight", "clientHeight", "scrollTop"]) Reflect.deleteProperty(document.documentElement, name);
  localStorage.clear();
  vi.useRealTimers();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
}

describe("signals", () => {
  beforeEach(signalsBefore);
  afterEach(signalsAfter);

  const open = (wordCount = 3000, chapterId = CHAPTER) =>
    render(<TrustedRead chapterId={chapterId} wordCount={wordCount} />);

  it("strict_rule_needs_both", () => {
    // max(20 s, words / 1,500 minutes): 3,000 words are 120 s.
    open();
    readFor(119_000, 90);
    expect(sent, "the time is not there yet").toEqual([]);
    pass(2_000);
    expect(sent.map(({ url }) => url)).toEqual(["/api/v1/reads"]);
    const [read] = bodies();
    expect(Object.keys(read).sort()).toEqual(["chapterId", "ms", "scrollPct"]);
    expect(read).toMatchObject({ chapterId: CHAPTER, scrollPct: 90 });
    expect(Number.isInteger(read.ms) && read.ms >= 120_000 && read.ms <= 121_000, String(read.ms)).toBe(true);
    readFor(600_000, 100);
    expect(sent.length, "once").toBe(1);
    cleanup();

    open(3000, OTHER);
    readFor(300_000, 79.9);
    expect(sent.length, "79.9% is not 80%, however long it takes").toBe(1);
    scrollTo(80);
    pass(1_000);
    expect(sent.length).toBe(2);
    scrollTo(10);
    expect(bodies()[1].scrollPct).toBe(80);
  });

  it("at_least_20_seconds", () => {
    for (const [words, ms] of [[1, 20_000], [500, 20_000], [510, 20_400], [750, 30_000]] as const) {
      sent = [];
      localStorage.clear();
      open(words);
      scrollTo(100);
      pass(ms - 1);
      tell(window, "pagehide");
      expect(sent.length, `${words} words, 1 ms early`).toBe(0);
      pass(1);
      tell(window, "pagehide");
      expect(sent.length, `${words} words`).toBe(1);
      cleanup();
    }
  });

  it("idle_and_hidden_time_do_not_count", () => {
    for (const sign of ["scroll", "touchstart", "keydown"]) {
      sent = [];
      localStorage.clear();
      open();
      scrollTo(90); // the last sign of life: 60 s count from here
      pass(3_600_000);
      expect(sent.length, "an hour with nobody there").toBe(0);
      tell(sign === "scroll" ? window : document.body, sign);
      pass(59_000);
      expect(sent.length, `${sign}: 60 s + 59 s`).toBe(0);
      pass(2_000);
      expect(sent.length, `${sign}: 60 s + 60 s`).toBe(1);
      expect(bodies()[0].ms).toBeLessThanOrEqual(121_000);
      cleanup();
    }

    sent = [];
    localStorage.clear();
    open();
    readFor(90_000, 90);
    setVisible(false);
    readFor(3_600_000, 95);
    expect(sent.length, "a hidden tab is not read, also if something scrolls in it").toBe(0);
    setVisible(true);
    readFor(29_000, 90);
    expect(sent.length, "90 s + 29 s").toBe(0);
    readFor(2_000, 90);
    expect(sent.length, "90 s + 31 s").toBe(1);
  });

  it("leaving_twice_sends_once", () => {
    open(500);
    scrollTo(85);
    pass(19_999);
    expect(sent.length).toBe(0);
    pass(1);
    setVisible(false);
    tell(window, "pagehide");
    tell(window, "pagehide");
    expect(sent.length).toBe(1);
    setVisible(true);
    readFor(120_000, 90);
    expect(sent.length).toBe(1);
  });

  it("once_for_a_chapter_and_day", () => {
    vi.setSystemTime(new Date("2027-01-15T16:58:00Z")); // 23:58 in Vietnam
    localStorage.setItem(`vc_read:${CHAPTER}:2027-01-15`, "1"); // the milder signal was sent before
    open(500);
    readFor(21_000, 90);
    expect(sent.length, "the two signals do not know each other").toBe(1);
    expect(localStorage.getItem(`vc_read_trusted:${CHAPTER}:2027-01-15`)).not.toBeNull();
    cleanup();
    open(500);
    readFor(21_000, 90);
    expect(sent.length, "opened again on the same day").toBe(1);
    cleanup();
    vi.setSystemTime(new Date("2027-01-15T17:00:00Z")); // 00:00 on the 16th
    const view = open(500);
    readFor(21_000, 90);
    expect(sent.length, "the next day in Vietnam").toBe(2);
    view.rerender(<TrustedRead chapterId={OTHER} wordCount={500} />);
    pass(1_000);
    expect(sent.length, "the time of one chapter does not carry over").toBe(2);
    readFor(21_000, 90);
    expect(bodies()[2].chapterId).toBe(OTHER);
    cleanup();
    vi.spyOn(Storage.prototype, "getItem").mockImplementation(() => {
      throw new DOMException("denied", "SecurityError");
    });
    open(500);
    readFor(60_000, 90);
    expect(sent.length, "without storage every reload would count again").toBe(3);
  });

  it("presence_only_while_seen", () => {
    const view = render(<Presence />);
    expect(sent).toEqual([{ url: "/api/v1/presence", body: "{}" }]);
    pass(59_999);
    expect(sent.length).toBe(1);
    pass(1);
    expect(sent.length).toBe(2);
    setVisible(false);
    pass(600_000);
    expect(sent.length, "a hidden tab is silent").toBe(2);
    setVisible(true);
    expect(sent.length, "back after more than 60 s: at once").toBe(3);
    pass(30_000);
    setVisible(false);
    setVisible(true);
    expect(sent.length, "looked away for a moment").toBe(3);
    pass(30_000);
    expect(sent.length).toBe(4);
    expect(view.container.innerHTML).toBe("");
    view.unmount();
    pass(600_000);
    expect(sent.length).toBe(4);
    cleanup();
    setVisible(false);
    render(<Presence />);
    pass(600_000);
    expect(sent.length, "opened in the background").toBe(4);
  });
});

describe("slots", () => {
  it("reader_comments", () => {
    const { container } = render(
      <ReaderComments storyId={OTHER} slug="kiem-dao" chapterId={CHAPTER} chapterNumber={5} />,
    );
    // The same check holds after UI-05: without counts and before its request nothing is drawn.
    expect(container.querySelectorAll("p[data-pid], h1, main").length).toBe(0);
    expect(container.textContent).not.toMatch(/undefined|null|NaN/);
  });
});
