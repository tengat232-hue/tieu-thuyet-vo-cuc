import { expect, it, vi } from "vitest";

const stored = vi.hoisted(() => [] as Array<{ key: string[]; value: unknown }>);
vi.mock("next/cache", () => ({
  unstable_cache: (fn: () => Promise<unknown>, key: string[]) => async () => {
    stored.push({ key, value: await fn() });
  },
}));

import { cachePage } from "./cache-page";

it("stores a value that survives JSON, under a key of its own", async () => {
  await cachePage({ tags: ["story:1", "latest"], revalidate: 300 });
  // Next.js stores the value as JSON; undefined could not be read back.
  expect(stored).toEqual([{ key: ["cache-page", "300", "story:1", "latest"], value: 1 }]);
});
