/** Playwright config for the common parts of FE-02. Protected (ADR-048): do not edit. */
import { defineConfig } from "@playwright/test";

const phone = { viewport: { width: 360, height: 740 }, hasTouch: true };

export default defineConfig({
  testDir: ".",
  outputDir: "../test-results/frame",
  timeout: 60_000,
  workers: 1,
  retries: 0,
  use: { baseURL: "http://127.0.0.1:3118" },
  webServer: {
    command: "pnpm exec vite --config e2e-frame/vite.config.ts",
    cwd: "..",
    url: "http://127.0.0.1:3118",
    reuseExistingServer: false,
    timeout: 60_000,
  },
  projects: [
    // Three device pixels for one CSS pixel: the phone that would like the largest picture.
    { name: "phone-360", use: { ...phone, browserName: "chromium", deviceScaleFactor: 3 } },
    { name: "phone-360-webkit", use: { ...phone, browserName: "webkit", deviceScaleFactor: 3 } },
    { name: "laptop-1440", use: { browserName: "chromium", viewport: { width: 1440, height: 900 } } },
  ],
});
