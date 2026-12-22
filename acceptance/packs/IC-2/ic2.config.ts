/** Playwright config of IC-2: the real stack of M0-20. Protected (ADR-048): do not edit. */
import { defineConfig, devices } from "@playwright/test";

export default defineConfig({
  testDir: ".",
  testMatch: "ic2.spec.ts",
  outputDir: "../test-results/ic2",
  globalSetup: "./ic2.setup.ts",
  timeout: 90_000,
  workers: 1,
  retries: 0,
  use: { baseURL: "http://127.0.0.1:3122" },
  projects: [
    { name: "laptop-1440", use: { viewport: { width: 1440, height: 900 } } },
    { name: "pixel7-chromium", use: { ...devices["Pixel 7"] } },
  ],
});
