export default {
  packageManager: "pnpm",
  testRunner: "vitest",
  mutate: ["src/**/*.{ts,tsx}", "!src/**/*.test.{ts,tsx}"],
  thresholds: { high: 90, low: 85, break: 85 },
  reporters: ["html", "clear-text"],
};
