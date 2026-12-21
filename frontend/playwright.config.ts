import { defineConfig } from "@playwright/test";

// E2E: server Rust sungguhan (binary release) dengan DB SQLite terisolasi
// di e2e-data/ — tidak menyentuh data dev/production. User tes di-seed
// oleh e2e/seed.ts sebelum tiap spec (INSERT OR IGNORE).
// Prasyarat lokal: `cargo build --release` (binary) dan `npm run build`
// di frontend/ (server menyajikan frontend/dist dari disk).
export default defineConfig({
  testDir: "./e2e",
  timeout: 60_000,
  expect: { timeout: 10_000 },
  fullyParallel: false,
  workers: 1,
  reporter: "list",
  use: {
    baseURL: "http://127.0.0.1:27199",
    trace: "retain-on-failure",
  },
  projects: [{ name: "chromium", use: { browserName: "chromium" } }],
  webServer: {
    command:
      "DATABASE_URL=file:./e2e-data/ravaa.db UPLOAD_DIR=./e2e-data/uploads PORT=27199 JWT_SECRET=e2e-test-secret-at-least-32-chars APP_ENV=development ./target/release/ravaa-drive",
    cwd: "..",
    url: "http://127.0.0.1:27199/api/health",
    reuseExistingServer: false,
    timeout: 120_000,
  },
});
