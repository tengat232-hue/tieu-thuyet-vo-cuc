import { expect, it } from "vitest";
import { big, WORDS } from "./verify-only";

it("verify.words", () => {
  expect(WORDS.join("")).toBe("abcdefghij");
  expect(big(11)).toBe(true);
  expect(big(5)).toBe(false);
});
