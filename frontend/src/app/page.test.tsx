import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import Home from "./page";
import RootLayout from "./layout";

describe("home", () => {
  it("home.renders_brand", () => {
    render(<Home />);
    expect(screen.getByText("Thư viện truyện Việt")).toBeTruthy();
    expect(screen.getByRole("heading", { level: 1 }).textContent).toContain(
      "Tiểu Thuyết",
    );
    expect(screen.getByText(/Đọc và đăng truyện tiếng Việt, miễn phí/)).toBeTruthy();
  });
  it("layout.lang_vi", () => {
    const element = RootLayout({ children: <p>nội dung</p> });
    expect(element.type).toBe("html");
    expect(element.props.lang).toBe("vi");
  });
});
