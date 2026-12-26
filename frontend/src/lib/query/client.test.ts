import { describe, expect, it } from "vitest";
import { makeQueryClient } from "./client";

describe("makeQueryClient", () => {
  it("defaults: 30s stale, one retry, no focus refetch, mutations never retry", () => {
    const options = makeQueryClient().getDefaultOptions();
    expect(options.queries?.staleTime).toBe(30_000);
    expect(options.queries?.retry).toBe(1);
    expect(options.queries?.refetchOnWindowFocus).toBe(false);
    expect(options.mutations?.retry).toBe(0);
  });
});
