// Cases of the read rule that the acceptance pack of M0-16 does not cover.
import { cleanup, render } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { ReadBeacon } from "./ReadBeacon";

const fetchMock = vi.fn(async () => new Response(null, { status: 204 }));

/** The window shows 1,000 px of the page, starting at `top`. */
function layout(top: number, height: number) {
  Object.defineProperty(window, "innerHeight", { value: 1000, configurable: true });
  Object.defineProperty(window, "scrollY", { value: top, configurable: true });
  Object.defineProperty(document.documentElement, "scrollHeight", { value: height, configurable: true });
}

function setVisible(visible: boolean) {
  Object.defineProperty(document, "visibilityState", { value: visible ? "visible" : "hidden", configurable: true });
  document.dispatchEvent(new Event("visibilitychange"));
}

const reads = () =>
  fetchMock.mock.calls.map((call) => JSON.parse(String((call as unknown as [string, RequestInit])[1].body)));

beforeEach(() => {
  vi.useFakeTimers();
  // No sendBeacon: the body of the fetch is a plain string.
  Object.defineProperty(navigator, "sendBeacon", { value: undefined, configurable: true });
  vi.stubGlobal("fetch", fetchMock);
  localStorage.clear();
  layout(0, 10_000);
  setVisible(true);
});

afterEach(() => {
  cleanup();
  fetchMock.mockClear();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

it("uses fetch when sendBeacon does not exist", () => {
  render(<ReadBeacon chapterId="c1" wordCount={1000} />);
  vi.advanceTimersByTime(30_000);
  expect(fetchMock).toHaveBeenCalledExactlyOnceWith("/api/v1/reads", {
    method: "POST",
    keepalive: true,
    headers: { "content-type": "application/json" },
    body: '{"chapterId":"c1","ms":30000,"scrollPct":10}',
  });
});

it("rounds down and never reports more than 100%", () => {
  render(<ReadBeacon chapterId="c1" wordCount={1000} />);
  layout(7_099, 10_000);
  vi.advanceTimersByTime(1_000);
  layout(9_050, 10_000); // the page bounces past its end
  window.dispatchEvent(new Event("scroll"));
  render(<ReadBeacon chapterId="c2" wordCount={1000} />);
  window.dispatchEvent(new Event("scroll"));
  expect(reads()).toEqual([
    { chapterId: "c1", ms: 1000, scrollPct: 80 },
    { chapterId: "c2", ms: 0, scrollPct: 100 },
  ]);
});

it("does not count a short chapter that was opened in the background", () => {
  setVisible(false);
  layout(0, 1_000); // the whole page fits into the window
  render(<ReadBeacon chapterId="c1" wordCount={0} />);
  vi.advanceTimersByTime(60_000);
  window.dispatchEvent(new Event("pagehide"));
  expect(reads()).toEqual([]);
  setVisible(true);
  expect(reads()).toEqual([]);
  vi.advanceTimersByTime(1_000);
  expect(reads()).toHaveLength(1);
});

it("sends when the tab is hidden after the rule was met: a phone may never send pagehide", () => {
  render(<ReadBeacon chapterId="c1" wordCount={50} />);
  vi.advanceTimersByTime(1_499);
  setVisible(false);
  vi.advanceTimersByTime(60_000);
  setVisible(true);
  vi.advanceTimersByTime(1);
  expect(reads()).toEqual([]);
  setVisible(false);
  expect(reads()).toEqual([{ chapterId: "c1", ms: 1500, scrollPct: 10 }]);
});

it("sends on pagehide when the time rule was met since the last tick", () => {
  render(<ReadBeacon chapterId="c1" wordCount={50} />);
  vi.advanceTimersByTime(1_499);
  window.dispatchEvent(new Event("pagehide"));
  expect(reads()).toEqual([]);
  vi.advanceTimersByTime(1);
  window.dispatchEvent(new Event("pagehide"));
  expect(reads()).toEqual([{ chapterId: "c1", ms: 1500, scrollPct: 10 }]);
});

it("stops its timer and listeners once the chapter was read", () => {
  render(<ReadBeacon chapterId="c1" wordCount={10} />);
  vi.advanceTimersByTime(1_000);
  expect(reads()).toHaveLength(1);
  const measured = vi.fn(() => 10_000);
  Object.defineProperty(document.documentElement, "scrollHeight", { get: measured, configurable: true });
  for (const event of ["scroll", "pagehide"]) window.dispatchEvent(new Event(event));
  document.dispatchEvent(new Event("visibilitychange"));
  vi.advanceTimersByTime(5_000);
  expect(measured).not.toHaveBeenCalled();
});
