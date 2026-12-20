/**
 * Acceptance tests for M0-13 JS budget script contract (ADR-048).
 * Protected file: do not edit.
 */
import { describe, expect, it } from "vitest";
import { LIMITS, checkBudget, limitFor } from "../scripts/check-budget.mjs";

const CHAPTER_LIMIT = 50 * 1024;
const OTHER_LIMIT = 80 * 1024;

function referenceLimitFor(route: string): number {
  const chapterPattern = /^(?:\/\(reader\))?\/truyen\/[^/]+\/chuong-(?:\[[^\]]+\]|\d+)(?:\/page)?\/?$/;
  return chapterPattern.test(route) ? CHAPTER_LIMIT : OTHER_LIMIT;
}

function nextUint32(state: { value: number }): number {
  state.value = (Math.imul(state.value, 1664525) + 1013904223) >>> 0;
  return state.value;
}

describe("budget", () => {
  it("limits_exact_constants", () => {
    expect(LIMITS.chapter).toBe(CHAPTER_LIMIT);
    expect(LIMITS.other).toBe(OTHER_LIMIT);
  });

  it("chapter_route_limit_50kb", () => {
    const chapterRoutes = [
      "/truyen/[story]/chuong-[n]",
      "/truyen/[story]/chuong-[n]/page",
      "/truyen/[story]/chuong-[n]/",
      "/(reader)/truyen/[story]/chuong-[n]",
      "/(reader)/truyen/[story]/chuong-[n]/page",
      "/(reader)/truyen/[story]/chuong-[n]/page/",
      "/truyen/kiem-ton-vo-cuc/chuong-58",
      "/truyen/kiem-ton-vo-cuc/chuong-1/page",
      "/truyen/kiem-ton/chuong-0",
    ];
    for (const route of chapterRoutes) {
      expect(limitFor(route), `expected 50 KiB limit for chapter route ${route}`).toBe(
        CHAPTER_LIMIT,
      );
    }
  });

  it("non_chapter_route_limit_80kb", () => {
    const otherRoutes = [
      "",
      "/",
      "/page",
      "/(public)/page",
      "/truyen/[story]",
      "/(public)/truyen/[story]/page",
      "/truyen/kiem-ton-vo-cuc",
      "/the-loai/[genre]",
      "/bang-xep-hang",
      "/tim-kiem",
      "/truyen/my-chapter-story",
      "/the-loai/chapter",
      "/truyen/my-story-chuong-1",
      "/the-loai/chuong-1",
      "/truyen/[story]/chuong-[n]/binh-luan",
      "/(reader)/truyen/[story]/chuong-[n]/extra",
      "/truyen/[story]/chuong-abc",
      "/truyen/[story]/chuong-",
      "/truyen/[story]/chuong-[]",
      "/truyen/a/b/chuong-1",
    ];
    for (const route of otherRoutes) {
      expect(limitFor(route), `expected 80 KiB limit for non-chapter route ${route}`).toBe(
        OTHER_LIMIT,
      );
    }
  });

  it("handles_unicode_slug_routes", () => {
    expect(limitFor("/truyen/ki%E1%BA%BFm-t%C3%B4n/chuong-12")).toBe(CHAPTER_LIMIT);
    expect(limitFor("/truyen/kiếm-tôn/chuong-12")).toBe(CHAPTER_LIMIT);
    expect(limitFor("/truyen/tiểu-thuyết-vô-cực")).toBe(OTHER_LIMIT);
  });

  it("fails_over_limit", () => {
    const chapterOver = checkBudget({
      routes: { "/(reader)/truyen/[story]/chuong-[n]/page": CHAPTER_LIMIT + 1 },
    });
    expect(chapterOver.ok).toBe(false);
    expect(chapterOver.violations).toEqual([
      {
        route: "/(reader)/truyen/[story]/chuong-[n]/page",
        bytes: CHAPTER_LIMIT + 1,
        limit: CHAPTER_LIMIT,
      },
    ]);

    const otherOver = checkBudget({
      routes: { "/": OTHER_LIMIT + 1 },
    });
    expect(otherOver.ok).toBe(false);
    expect(otherOver.violations).toEqual([
      {
        route: "/",
        bytes: OTHER_LIMIT + 1,
        limit: OTHER_LIMIT,
      },
    ]);
  });

  it("passes_under_limit", () => {
    const exactBoundary = checkBudget({
      routes: {
        "/": OTHER_LIMIT,
        "/truyen/[story]": 0,
        "/(reader)/truyen/[story]/chuong-[n]/page": CHAPTER_LIMIT,
        "/truyen/kiem-ton-vo-cuc/chuong-58": CHAPTER_LIMIT - 1,
      },
    });
    expect(exactBoundary.ok).toBe(true);
    expect(exactBoundary.violations).toEqual([]);
  });

  it("rejects_empty_manifest", () => {
    const empty = checkBudget({ routes: {} });
    expect(empty.ok).toBe(false);
  });

  it("rejects_invalid_sizes", () => {
    const cases: Array<{ label: string; bytes: number }> = [
      { label: "negative", bytes: -1 },
      { label: "NaN", bytes: Number.NaN },
      { label: "Infinity", bytes: Number.POSITIVE_INFINITY },
      { label: "-Infinity", bytes: Number.NEGATIVE_INFINITY },
    ];
    for (const c of cases) {
      const res = checkBudget({ routes: { "/": c.bytes } });
      expect(res.ok, `expected failure for ${c.label} route byte count`).toBe(false);
    }
  });

  it("reports_all_violations", () => {
    const routes: Record<string, number> = {};
    for (let i = 0; i < 100; i += 1) {
      routes[`/page-${i}`] = OTHER_LIMIT;
    }
    routes["/truyen/s1/chuong-1"] = CHAPTER_LIMIT + 10;
    routes["/truyen/s2"] = OTHER_LIMIT + 20;
    routes["/last-route"] = OTHER_LIMIT + 1;

    const res = checkBudget({ routes });
    expect(res.ok).toBe(false);
    expect(res.violations).toEqual(
      expect.arrayContaining([
        { route: "/truyen/s1/chuong-1", bytes: CHAPTER_LIMIT + 10, limit: CHAPTER_LIMIT },
        { route: "/truyen/s2", bytes: OTHER_LIMIT + 20, limit: OTHER_LIMIT },
        { route: "/last-route", bytes: OTHER_LIMIT + 1, limit: OTHER_LIMIT },
      ]),
    );
    expect(res.violations).toHaveLength(3);
  });

  it("random_routes_match_reference", () => {
    const rng = { value: 0x13c0ffee };
    const slugs = ["kiem-ton", "vo-cuc", "chapter-one", "chuong-1", "a-b-c", "tien-hiep"];
    const prefixes = ["", "/(reader)", "/(public)"];
    const suffixes = ["", "/page", "/", "/page/"];
    for (let i = 0; i < 200; i += 1) {
      const kind = nextUint32(rng) % 4;
      const slug = slugs[nextUint32(rng) % slugs.length];
      let route: string;
      if (kind === 0) {
        const prefix = nextUint32(rng) % 2 === 0 ? "" : "/(reader)";
        const ch = nextUint32(rng) % 2 === 0 ? "[n]" : String(1 + (nextUint32(rng) % 500));
        const suffix = suffixes[nextUint32(rng) % suffixes.length];
        route = `${prefix}/truyen/${slug}/chuong-${ch}${suffix}`;
      } else if (kind === 1) {
        const prefix = prefixes[nextUint32(rng) % prefixes.length];
        const suffix = suffixes[nextUint32(rng) % suffixes.length];
        route = `${prefix}/truyen/${slug}${suffix}`;
      } else if (kind === 2) {
        route = `/the-loai/${slug}`;
      } else {
        route = `/truyen/${slug}/chuong-${1 + (nextUint32(rng) % 99)}/binh-luan`;
      }
      const expected = referenceLimitFor(route);
      expect(limitFor(route), `route=${route}`).toBe(expected);
      const okRes = checkBudget({ routes: { [route]: expected } });
      expect(okRes.ok, `boundary pass route=${route} bytes=${expected}`).toBe(true);
      const failRes = checkBudget({ routes: { [route]: expected + 1 } });
      expect(failRes.ok, `boundary fail route=${route} bytes=${expected + 1}`).toBe(false);
    }
  });
});
