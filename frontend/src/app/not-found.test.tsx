import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import NotFound from "./not-found";

describe("not-found", () => {
  it("not-found.renders_vietnamese", () => {
    render(<NotFound />);
    expect(screen.getByText(/Không tìm thấy trang/)).toBeTruthy();
  });
});
