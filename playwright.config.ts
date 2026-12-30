import { defineConfig } from "@playwright/test";

// Drives the interface with sample data in Chromium. Tests of the real window run on
// Windows, see tools/README.md.
export default defineConfig({
  testDir: "ui/app/e2e",
  outputDir: "test-results",
  timeout: 10_000,
  expect: { timeout: 3_000 },
  fullyParallel: true,
  reporter: [["list"]],
  use: {
    baseURL: "http://localhost:4173",
    launchOptions: process.env.CHROMIUM ? { executablePath: process.env.CHROMIUM } : {},
  },
  webServer: {
    command:
      "pnpm --filter @goodfiles/app exec vite build --mode mock && pnpm --filter @goodfiles/app exec vite preview --outDir dist-mock",
    url: "http://localhost:4173",
    reuseExistingServer: !process.env.CI,
  },
});
