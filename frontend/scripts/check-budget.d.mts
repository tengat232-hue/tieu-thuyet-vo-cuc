/**
 * Contract for `frontend/scripts/check-budget.mjs` (M0-13, ADR-048).
 *
 * Protected file owned by the M0-13 acceptance pack. Do not edit.
 *
 * CLI contract:
 *   node scripts/check-budget.mjs [--json]
 * Reads build output from `<cwd>/.next`.
 * With `--json`, prints a single JSON object matching `BudgetCliReport` to stdout:
 *   { "ok": boolean, "routes": Record<string, number>, "violations": BudgetViolation[], "error"?: string }
 * Exits 0 only when `ok === true`; exits non-zero when any route exceeds its limit,
 * when no routes are measured, or when any route size is invalid.
 */

export interface BudgetManifest {
  routes: Record<string, number>;
}

export interface BudgetViolation {
  route: string;
  bytes: number;
  limit: number;
}

export interface BudgetResult {
  ok: boolean;
  violations: BudgetViolation[];
  error?: string;
}

export interface BudgetCliReport extends BudgetResult {
  routes: Record<string, number>;
}

export declare const LIMITS: {
  /** 50 * 1024 = 51,200 bytes gzipped for chapter routes. */
  readonly chapter: number;
  /** 80 * 1024 = 81,920 bytes gzipped for all other routes. */
  readonly other: number;
};

/**
 * Returns `LIMITS.chapter` for `/truyen/[story]/chuong-[n]` (or concrete digits
 * like `/truyen/kiem-ton-vo-cuc/chuong-58`), with or without the `(reader)`
 * route group prefix, trailing `/page`, or trailing `/`; otherwise `LIMITS.other`.
 */
export declare function limitFor(route: string): number;

/**
 * Validates every route byte count against `limitFor(route)`.
 * Fails (`ok: false`) when `routes` is empty or contains negative / non-finite /
 * non-number values, or when any route strictly exceeds its limit (`bytes > limit`).
 */
export declare function checkBudget(manifest: BudgetManifest): BudgetResult;
