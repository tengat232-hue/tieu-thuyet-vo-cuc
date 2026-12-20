import { describe, expect, it } from "vitest";
import { checkBudget } from "./check-budget.mjs";

describe("budget", () => {
  it("budget.fails_over_limit", () => {
    const manifest = { routes: { "/truyen/[story]/chuong-[n]": 60 * 1024, "/": 10 * 1024 } };
    const result = checkBudget(manifest);
    expect(result.ok).toBe(false);
    expect(result.violations[0].route).toBe("/truyen/[story]/chuong-[n]");
  });
  it("budget.passes_under_limit", () => {
    const manifest = { routes: { "/truyen/[story]/chuong-[n]": 40 * 1024, "/": 70 * 1024 } };
    expect(checkBudget(manifest).ok).toBe(true);
  });
});
