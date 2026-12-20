import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import NotFound from "./not-found";

describe("not-found", () => {
  it("not-found.renders_vietnamese", () => {
    render(<NotFound />);
    expect(screen.getByText(/Không tìm thấy trang/)).toBeTruthy();
    expect(screen.getByText("404")).toBeTruthy();
    expect(screen.getByText(/không tồn tại hoặc đã được chuyển đi/)).toBeTruthy();
    const link = screen.getByText("Về trang chủ");
    expect(link.getAttribute("href")).toBe("/");
  });
});
