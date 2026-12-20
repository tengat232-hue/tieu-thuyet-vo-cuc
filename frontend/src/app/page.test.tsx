import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import Home from "./page";
import RootLayout, { metadata } from "./layout";

describe("home", () => {
  it("home.renders_brand", () => {
    render(<Home />);
    expect(screen.getByText("Thư viện truyện Việt")).toBeTruthy();
    expect(screen.getByRole("heading", { level: 1 }).textContent).toContain(
      "Tiểu Thuyết",
    );
    expect(screen.getByText(/Đọc và đăng truyện tiếng Việt, miễn phí/)).toBeTruthy();
    expect(screen.getByText("∞")).toBeTruthy();
    expect(screen.getByRole("heading", { level: 1 }).textContent).toContain("Vô Cực");
  });
  it("layout.lang_vi", () => {
    const element = RootLayout({ children: <p>nội dung</p> });
    expect(element.type).toBe("html");
    expect(element.props.lang).toBe("vi");
    expect(metadata.title).toBe("Tiểu Thuyết Vô Cực");
    expect(metadata.description).toContain("miễn phí");
  });
});
