export type ReaderSettings = {
  size: number;
  line: 1.5 | 1.75 | 2;
  width: 560 | 680 | 800;
  font: "serif" | "sans";
  theme: "system" | "light" | "sepia" | "night";
  align: "left" | "justify";
  edgeTap: boolean;
  comments: boolean;
};

export const SETTINGS_KEY = "vc_reader";

/** What each field may be; the first value is the default. */
const ALLOWED: { [K in keyof ReaderSettings]: readonly ReaderSettings[K][] } = {
  size: [18, 16, 17, 19, 20, 21, 22, 23, 24, 25, 26],
  line: [1.75, 1.5, 2],
  width: [680, 560, 800],
  font: ["serif", "sans"],
  theme: ["system", "light", "sepia", "night"],
  align: ["left", "justify"],
  edgeTap: [false, true],
  comments: [true, false],
};

function build(given: Record<string, unknown>): ReaderSettings {
  const entries = Object.entries(ALLOWED).map(([field, allowed]) => {
    const value = given[field];
    return [field, (allowed as readonly unknown[]).includes(value) ? value : allowed[0]];
  });
  return Object.fromEntries(entries) as ReaderSettings;
}

export const DEFAULT_SETTINGS: ReaderSettings = build({});

export function parseSettings(raw: string | null): ReaderSettings {
  let stored: unknown = null;
  try {
    if (raw !== null && raw.length <= 200) stored = JSON.parse(raw);
  } catch {
    // Not JSON: the defaults.
  }
  return build(typeof stored === "object" && stored !== null ? (stored as Record<string, unknown>) : {});
}

export function loadSettings(): ReaderSettings {
  try {
    return parseSettings(localStorage.getItem(SETTINGS_KEY));
  } catch {
    return DEFAULT_SETTINGS;
  }
}

/** The same as `SETTINGS_SCRIPT`, for a page that is open. */
export function applySettings(settings: ReaderSettings): void {
  const root = document.documentElement;
  const mark = (name: string, value: string | false) => {
    if (value) root.setAttribute(name, value);
    else root.removeAttribute(name);
  };
  const { theme } = settings;
  const dark = theme === "system" ? matchMedia("(prefers-color-scheme: dark)").matches : theme === "night";
  mark("data-theme", dark ? "night" : theme === "sepia" && theme);
  mark("data-reader-font", settings.font === "sans" && "sans");
  mark("data-reader-edge-tap", settings.edgeTap && "on");
  mark("data-reader-comments", !settings.comments && "off");
  root.style.setProperty("--reader-size", `${settings.size}px`);
  root.style.setProperty("--reader-line", String(settings.line));
  root.style.setProperty("--reader-width", `${settings.width}px`);
  root.style.setProperty("--reader-align", settings.align);
}

/** Applies, stores and tells the rest of the page, all before the next picture. */
export function changeSettings(settings: ReaderSettings): void {
  applySettings(settings);
  try {
    localStorage.setItem(SETTINGS_KEY, JSON.stringify(settings));
  } catch {
    // Without storage the choice holds for this page.
  }
  window.dispatchEvent(new Event("vc:reader-settings"));
}
