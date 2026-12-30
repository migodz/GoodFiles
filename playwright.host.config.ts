import { defineConfig } from "@playwright/test";

// Drives the built application on Windows: `pnpm test:host`.
export default defineConfig({
  testDir: "tools/host",
  // The unit tests next to them run with Vitest.
  testMatch: "*.spec.ts",
  outputDir: "test-results/host-runs",
  workers: 1,
  timeout: 60_000,
  expect: { timeout: 5_000 },
  reporter: [["list"]],
});
