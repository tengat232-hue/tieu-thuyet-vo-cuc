import { defineConfig, devices } from "@playwright/test";

export default defineConfig({
  testDir: "./e2e",
  timeout: 30_000,
  use: { baseURL: "http://127.0.0.1:3100" },
  webServer: {
    command: "node .next/standalone/server.js",
    url: "http://127.0.0.1:3100",
    env: { PORT: "3100", HOSTNAME: "127.0.0.1" },
    reuseExistingServer: false,
    timeout: 60_000,
  },
  projects: [
    { name: "iphone13-webkit", use: { ...devices["iPhone 13"] } },
    {
      name: "pixel7-chromium",
      use: {
        ...devices["Pixel 7"],
        launchOptions: { args: ["--force-device-scale-factor=1"] },
      },
    },
    {
      name: "laptop-1440",
      use: { viewport: { width: 1440, height: 900 } },
    },
  ],
});
