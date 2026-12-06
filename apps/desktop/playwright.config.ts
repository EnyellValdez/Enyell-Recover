import { defineConfig } from "@playwright/test";

// Uses the Microsoft Edge already installed on Windows (no browser download).
export default defineConfig({
  testDir: "tests/e2e",
  timeout: 30_000,
  use: { baseURL: "http://localhost:4173", channel: "msedge", viewport: { width: 1360, height: 860 } },
  webServer: { command: "npm run build && npm run preview", url: "http://localhost:4173", reuseExistingServer: true, timeout: 120_000 },
});
