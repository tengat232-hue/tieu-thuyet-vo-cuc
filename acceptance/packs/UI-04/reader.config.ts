/**
 * Playwright config for the reader (UI-04): the production build behind a small front that
 * records every request. Protected (ADR-048): do not edit.
 */
import { defineConfig } from "@playwright/test";

const API = 8131;
const WEB = 3131;
const FRONT = 3132;
const phone = { viewport: { width: 360, height: 740 }, hasTouch: true };

export default defineConfig({
  testDir: ".",
  outputDir: "../test-results/reader",
  timeout: 45_000,
  workers: 1,
  retries: 0,
  use: { baseURL: `http://127.0.0.1:${FRONT}` },
  webServer: [
    {
      command: "node e2e-reader/server.mjs",
      cwd: "..",
      url: `http://127.0.0.1:${API}/_t/log`,
      env: { API_PORT: String(API), FRONT_PORT: String(FRONT), WEB_PORT: String(WEB) },
      reuseExistingServer: false,
    },
    {
      command: "node .next/standalone/server.js",
      cwd: "..",
      url: `http://127.0.0.1:${WEB}`,
      env: {
        PORT: String(WEB),
        HOSTNAME: "127.0.0.1",
        VOCUC_INTERNAL_API_URL: `http://127.0.0.1:${API}/api/v1`,
        REVALIDATE_SECRET: "pack-secret",
      },
      reuseExistingServer: false,
      timeout: 60_000,
    },
  ],
  projects: [
    { name: "phone-360", use: { ...phone, browserName: "chromium" } },
    {
      name: "phone-360-webkit",
      testMatch: "acceptance_ui_04.spec.ts",
      use: { ...phone, browserName: "webkit" },
    },
    {
      name: "laptop-1440",
      testMatch: "acceptance_ui_04.spec.ts",
      use: { browserName: "chromium", viewport: { width: 1440, height: 900 } },
    },
  ],
});
