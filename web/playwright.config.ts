// End-to-end tests against a real `permo serve` with a seeded database:
// run them with scripts/e2e.sh (it creates the database, seeds it, starts
// the server and sets PERMO_E2E_BASE_URL). Uses the installed Google Chrome
// (no browser download).

import { defineConfig } from "@playwright/test";

const baseURL = process.env.PERMO_E2E_BASE_URL ?? "http://127.0.0.1:8080";

export default defineConfig({
  testDir: "e2e",
  // The tests share one seeded site and run in order, one at a time.
  fullyParallel: false,
  workers: 1,
  retries: 0,
  timeout: 90_000,
  expect: { timeout: 10_000 },
  reporter: [["list"]],
  outputDir: "test-results",
  use: {
    baseURL,
    channel: "chrome",
    headless: true,
    viewport: { width: 1280, height: 860 },
    trace: "retain-on-failure",
    screenshot: "only-on-failure",
  },
  projects: [
    { name: "e2e", testMatch: "workflow.spec.ts" },
    // Owner-review screenshots: scripts/e2e.sh --screenshots.
    { name: "screenshots", testMatch: "screenshots.spec.ts" },
  ],
});
