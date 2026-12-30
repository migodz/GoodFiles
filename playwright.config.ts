import { defineConfig } from "@playwright/test";

// Drives the interface with sample data in Chromium. Tests of the real window run on
// Windows, see playwright.host.config.ts.
// `PORT` lets several checkouts run at the same time.
const port = process.env.PORT ?? "4173";

export default defineConfig({
  testDir: ".",
  testMatch: ["ui/app/e2e/**/*.spec.ts", "tools/perf/**/*.spec.ts"],
  outputDir: "test-results",
  timeout: 10_000,
  expect: { timeout: 3_000 },
  fullyParallel: true,
  reporter: [["list"]],
  use: {
    baseURL: `http://localhost:${port}`,
    launchOptions: process.env.CHROMIUM ? { executablePath: process.env.CHROMIUM } : {},
  },
  webServer: {
    command: `pnpm --filter @goodfiles/app exec vite build --mode mock && pnpm --filter @goodfiles/app exec vite preview --outDir dist-mock --port ${port} --strictPort`,
    url: `http://localhost:${port}`,
    reuseExistingServer: !process.env.CI,
  },
});
