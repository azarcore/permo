// End-to-end tests against a real `permo serve` with a seeded database:
// run them with scripts/e2e.sh (it creates the database, seeds it, starts
// the server and sets PERMO_E2E_BASE_URL). The demo build's test runs with
// scripts/e2e-demo.sh instead (no server: it serves web/dist-demo and sets
// PERMO_E2E_DEMO_URL). Uses the installed Google Chrome (no browser download).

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
    // The static demo on recorded sample data: scripts/e2e-demo.sh.
    {
      name: "demo",
      testMatch: "demo.spec.ts",
      use: { baseURL: process.env.PERMO_E2E_DEMO_URL ?? "http://127.0.0.1:4173" },
    },
    // The README's screenshots from the demo build: scripts/e2e-demo.sh --screenshots.
    {
      name: "demo-screenshots",
      testMatch: "demo-screenshots.spec.ts",
      use: { baseURL: process.env.PERMO_E2E_DEMO_URL ?? "http://127.0.0.1:4173" },
    },
  ],
});
