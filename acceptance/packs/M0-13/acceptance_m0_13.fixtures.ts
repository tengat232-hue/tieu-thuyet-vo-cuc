/**
 * Protected Playwright fixtures for M0-13 (ADR-040, ADR-048).
 *
 * Enforces the ADR-040 device profiles and applies 4x CPU throttling + Fast 3G
 * network emulation via CDP on `pixel7-chromium` so coders cannot drop them.
 * Do not edit.
 */
import { expect, test as base } from "@playwright/test";

export const FAST_3G = {
  offline: false,
  // Chrome DevTools Fast 3G: 1.6 Mbps down / 750 Kbps up with ~10% protocol overhead, 150 ms RTT.
  downloadThroughput: 180_000,
  uploadThroughput: 84_375,
  latency: 150,
} as const;

export const CPU_THROTTLE_RATE = 4;

type M013Fixtures = {
  profileGuard: void;
};

export const test = base.extend<M013Fixtures>({
  profileGuard: [
    async ({ page }, provide, testInfo) => {
      const browserName = page.context().browser()?.browserType().name() ?? "";
      const viewport = page.viewportSize();

      if (testInfo.project.name === "iphone13-webkit") {
        expect(browserName, "iphone13-webkit must run on WebKit").toBe("webkit");
        expect(viewport, "iphone13-webkit must define a viewport").not.toBeNull();
        expect(
          viewport?.width ?? 0,
          "iphone13-webkit must use a mobile width (<= 430 px)",
        ).toBeLessThanOrEqual(430);
      } else if (testInfo.project.name === "pixel7-chromium") {
        expect(browserName, "pixel7-chromium must run on Chromium").toBe("chromium");
        expect(viewport, "pixel7-chromium must define a viewport").not.toBeNull();
        expect(
          viewport?.width ?? 0,
          "pixel7-chromium must use a mobile width (<= 430 px)",
        ).toBeLessThanOrEqual(430);
      } else if (testInfo.project.name === "laptop-1440") {
        expect(viewport?.width, "laptop-1440 must use a 1440 px viewport width").toBe(1440);
      }

      if (testInfo.project.name === "pixel7-chromium") {
        const cdp = await page.context().newCDPSession(page);
        await cdp.send("Emulation.setCPUThrottlingRate", { rate: CPU_THROTTLE_RATE });
        await cdp.send("Network.enable");
        await cdp.send("Network.emulateNetworkConditions", { ...FAST_3G });
        try {
          await provide();
        } finally {
          await cdp.detach().catch(() => {});
        }
        return;
      }

      await provide();
    },
    { auto: true },
  ],
});

export { expect };
