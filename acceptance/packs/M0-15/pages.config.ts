/**
 * Playwright config for the page packs (M0-15, M0-16): the production build
 * against a mock API. Protected (ADR-048): do not edit.
 */
import { defineConfig } from "@playwright/test";

const API = 8115;
const WEB = 3115;
const FRONT = 3116;

export default defineConfig({
  testDir: ".",
  outputDir: "../test-results/packs",
  timeout: 45_000,
  workers: 1,
  retries: 0,
  use: { baseURL: `http://127.0.0.1:${FRONT}` },
  webServer: [
    {
      command: "node e2e-packs/mock-api.mjs",
      cwd: "..",
      url: `http://127.0.0.1:${API}/_mock/state`,
      env: { MOCK_API_PORT: String(API), MOCK_FRONT_PORT: String(FRONT), MOCK_WEB_PORT: String(WEB) },
      reuseExistingServer: false,
    },
    {
      command: "node .next/standalone/server.js > .next/pack-web.log 2>&1",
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
});
