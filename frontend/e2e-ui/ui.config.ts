/** Playwright config for the basic components (FE-01). Protected (ADR-048): do not edit. */
import { defineConfig } from "@playwright/test";

export default defineConfig({
  testDir: ".",
  outputDir: "../test-results/ui",
  timeout: 60_000,
  workers: 1,
  retries: 0,
  use: { baseURL: "http://127.0.0.1:3117", browserName: "chromium" },
  webServer: {
    command: "pnpm exec vite --config e2e-ui/vite.config.ts",
    cwd: "..",
    url: "http://127.0.0.1:3117",
    reuseExistingServer: false,
    timeout: 60_000,
  },
  projects: [
    { name: "phone-360", use: { viewport: { width: 360, height: 740 }, hasTouch: true } },
    { name: "laptop-1440", use: { viewport: { width: 1440, height: 900 } } },
  ],
});
