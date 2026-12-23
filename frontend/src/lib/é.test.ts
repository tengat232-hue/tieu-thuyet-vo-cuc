import { expect, test } from "vitest";
import { next } from "./é";

test("next is one more", () => {
  expect(next(4)).toBe(5);
});
