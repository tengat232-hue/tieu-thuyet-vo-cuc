import { render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

vi.mock("next/cache", () => ({ unstable_cache: (fn: () => Promise<unknown>) => fn }));

import Home from "./page";
import RootLayout, { metadata } from "./layout";

afterEach(() => {
  vi.unstubAllGlobals();
  vi.unstubAllEnvs();
});

describe("home", () => {
  it("home.renders_brand", async () => {
    vi.stubEnv("VOCUC_INTERNAL_API_URL", "http://api.test");
    vi.stubGlobal("fetch", async () => new Response(JSON.stringify({ items: [] })));
    // `await`: the page may be async (M0-35).
    render(await Home());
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
