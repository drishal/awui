import { defineConfig, devices } from "@playwright/test";

// Browsers come from nixpkgs via PLAYWRIGHT_BROWSERS_PATH; @playwright/test is
// pinned to the matching playwright-driver version. Never `playwright install`.
// AWUI_E2E_PORT moves the suite off 4791, so two checkouts can run it at once.
export const E2E_PORT = Number(process.env.AWUI_E2E_PORT) || 4791;

export default defineConfig({
  testDir: "tests/e2e",
  // Only a test that hangs should meet this: each wait has its own limit below, and a slow CI machine takes a long scenario near 30 s.
  timeout: 60_000,
  expect: { timeout: 8_000 },
  fullyParallel: false,
  workers: 1,
  retries: 0,
  reporter: [["list"]],
  globalSetup: "./tests/e2e/global-setup.ts",
  use: {
    baseURL: `http://127.0.0.1:${E2E_PORT}`,
    // A failed test keeps its trace's DOM snapshots and action log; the screencast is left out, since recording it
    // for every test cost a tenth of the suite's CPU, and the suite is CPU-bound once it runs in shards.
    trace: { mode: "retain-on-failure", screenshots: false },
    // The app's service worker takes the page over a moment after load, and a request it lets through in that moment can miss
    // Playwright's interception: page.route and waitForRequest then never hear of it. The specs that test the worker allow it.
    serviceWorkers: "block",
  },
  projects: [{ name: "chromium", use: { ...devices["Desktop Chrome"] } }],
});
