/**
 * Acceptance test for M0-13 Vietnamese not-found page (ADR-048).
 * Protected file: do not edit.
 */
import { cleanup, render } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import NotFound from "./app/not-found";

const VIETNAMESE_DIACRITIC =
  /[àáạảãâầấậẩẫăằắặẳẵèéẹẻẽêềếệểễìíịỉĩòóọỏõôồốộổỗơờớợởỡùúụủũưừứựửữỳýỵỷỹđ]/i;

afterEach(() => {
  cleanup();
});

describe("not-found", () => {
  it("renders_vietnamese", () => {
    const { container } = render(<NotFound />);
    const text = (container.textContent ?? "").trim();
    expect(text.length, "not-found page must render non-empty text").toBeGreaterThan(0);
    expect(text, "not-found page must contain Vietnamese diacritics").toMatch(
      VIETNAMESE_DIACRITIC,
    );
    expect(text, "not-found page must not fall back to default English text").not.toContain(
      "This page could not be found",
    );
  });
});
