/**
 * Acceptance Playwright smoke tests for M0-13 (ADR-040, ADR-042, ADR-048).
 * Protected file: do not edit.
 */
import { expect, test } from "./acceptance_m0_13.fixtures";

const VIETNAMESE_DIACRITIC =
  /[àáạảãâầấậẩẫăằắặẳẵèéẹẻẽêềếệểễìíịỉĩòóọỏõôồốộổỗơờớợởỡùúụủũưừứựửữỳýỵỷỹđ]/i;

const NETWORK_PROTOCOLS = new Set(["http:", "https:", "ws:", "wss:"]);

function requireOrigin(baseURL: string | undefined): string {
  expect(baseURL, "playwright config must set use.baseURL").toBeTruthy();
  return new URL(baseURL as string).origin;
}

test.describe("smoke", () => {
  test("home_200_all_profiles", async ({ page }) => {
    const pageErrors: string[] = [];
    page.on("pageerror", (err) => {
      pageErrors.push(err.message);
    });

    const response = await page.goto("/", { waitUntil: "networkidle", timeout: 25_000 });
    expect(response, "GET / must return a response").not.toBeNull();
    expect(response?.status(), "GET / must return HTTP 200").toBe(200);
    await expect(page.locator("body")).toContainText("Tiểu Thuyết Vô Cực");
    expect(pageErrors, `unexpected page errors: ${pageErrors.join("; ")}`).toEqual([]);
  });

  test("no_external_requests", async ({ page, baseURL }) => {
    const expectedOrigin = requireOrigin(baseURL);
    const externalRequests: string[] = [];
    const devHmrRequests: string[] = [];

    page.on("request", (req) => {
      const url = new URL(req.url());
      if (url.pathname.includes("webpack-hmr")) {
        devHmrRequests.push(req.url());
      }
      if (NETWORK_PROTOCOLS.has(url.protocol) && url.origin !== expectedOrigin) {
        externalRequests.push(req.url());
      }
    });

    const response = await page.goto("/", { waitUntil: "networkidle", timeout: 25_000 });
    expect(response?.status(), "GET / must return HTTP 200").toBe(200);

    const domExternal = await page.evaluate((origin) => {
      const selectors = [
        "script[src]",
        'link[rel="stylesheet"][href]',
        'link[rel="preload"][href]',
        "img[src]",
      ];
      const bad: string[] = [];
      for (const sel of selectors) {
        for (const el of document.querySelectorAll(sel)) {
          const raw = el.getAttribute("src") ?? el.getAttribute("href");
          if (!raw) continue;
          const resolved = new URL(raw, window.location.href);
          if (
            (resolved.protocol === "http:" || resolved.protocol === "https:") &&
            resolved.origin !== origin
          ) {
            bad.push(`${sel}:${resolved.href}`);
          }
        }
      }
      return bad;
    }, expectedOrigin);

    expect(
      externalRequests,
      `external network requests are forbidden: ${externalRequests.join(", ")}`,
    ).toEqual([]);
    expect(
      domExternal,
      `external resource tags are forbidden: ${domExternal.join(", ")}`,
    ).toEqual([]);
    expect(
      devHmrRequests,
      `acceptance tests must run against the production standalone build, not dev HMR: ${devHmrRequests.join(", ")}`,
    ).toEqual([]);
  });

  test("lang_vi", async ({ page }) => {
    const response = await page.goto("/", { waitUntil: "domcontentloaded", timeout: 25_000 });
    expect(response?.status(), "GET / must return HTTP 200").toBe(200);
    await expect(page.locator("html")).toHaveAttribute("lang", "vi");
  });

  test("not_found_vietnamese", async ({ page }) => {
    const response = await page.goto("/khong-ton-tai-m0-13-acceptance-404", {
      waitUntil: "domcontentloaded",
      timeout: 25_000,
    });
    expect(response?.status(), "unknown path must return HTTP 404").toBe(404);
    await expect(page.locator("html")).toHaveAttribute("lang", "vi");
    const text = (await page.locator("body").innerText()).trim();
    expect(text.length, "404 page must render visible text").toBeGreaterThan(0);
    expect(text, "404 page must contain Vietnamese diacritics").toMatch(VIETNAMESE_DIACRITIC);
    expect(text, "404 page must not use default English text").not.toContain(
      "This page could not be found",
    );
  });
});
