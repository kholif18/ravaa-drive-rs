import { DatabaseSync } from "node:sqlite";
import path from "node:path";
import { fileURLToPath } from "node:url";
import type { Page } from "@playwright/test";

export const E2E_EMAIL = "e2e@ravaa.local";
export const E2E_PASSWORD = "secret123";
const VAULT_PASSWORD = "vault-e2e-password";

// bcrypt("secret123", cost 12) — cukup untuk user tes lokal ini.
const SECRET123_HASH =
  "$2b$12$IgeCFYY88hmQur9TucD.Q.qaGPrrSmJHaX1QsHhZwrE3mC7dMeu5O";

const DB_PATH = path.resolve(
  path.dirname(fileURLToPath(import.meta.url)),
  "../../e2e-data/ravaa.db"
);

/** Tunggu tabel User ada (migrasi server), lalu insert user tes sekali. */
export async function seedUser(): Promise<void> {
  const deadline = Date.now() + 15_000;
  for (;;) {
    try {
      const db = new DatabaseSync(DB_PATH, { readOnly: true });
      const row = db
        .prepare(
          "SELECT name FROM sqlite_master WHERE type='table' AND name='User'"
        )
        .get();
      db.close();
      if (row) break;
    } catch {
      // file belum dibuat server — coba lagi
    }
    if (Date.now() > deadline) throw new Error("DB e2e belum siap (tabel User)");
    await new Promise((r) => setTimeout(r, 300));
  }

  const db = new DatabaseSync(DB_PATH);
  db.prepare(
    `INSERT OR IGNORE INTO User
     (id, email, password, fullName, role, storageLimit, storageUsed, isActive, createdAt, updatedAt)
     VALUES ('e2e-user', ?, ?, 'E2E Tester', 'user', 5368709120, 0, 1, datetime('now'), datetime('now'))`
  ).run(E2E_EMAIL, SECRET123_HASH);
  db.close();
}

/** Login UI standar untuk semua spec. */
export async function login(page: Page): Promise<void> {
  await page.goto("/login");
  await page.locator('input[type="email"]').fill(E2E_EMAIL);
  await page.locator('input[type="password"]').fill(E2E_PASSWORD);
  await page.getByRole("button", { name: "Sign in" }).click();
  await page.waitForURL("**/drive");
}

/** Buka vault: setup pertama kali, atau unlock bila sudah pernah dibuat. */
export async function unlockVault(page: Page): Promise<void> {
  await page.goto("/vault");
  const setupPw = page.getByPlaceholder("Password vault (min. 8 karakter)");
  const unlockPw = page.getByPlaceholder("Password vault", { exact: true });
  // Tunggu salah satu form muncul (halaman mulai dari skeleton loading).
  await setupPw.or(unlockPw).first().waitFor();
  if (await setupPw.isVisible().catch(() => false)) {
    await setupPw.fill(VAULT_PASSWORD);
    await page.getByPlaceholder("Ulangi password").fill(VAULT_PASSWORD);
    await page.locator('label:has-text("Saya paham")').click();
    await page.getByRole("button", { name: "Buat Vault" }).click();
  } else {
    await unlockPw.fill(VAULT_PASSWORD);
    await page.getByRole("button", { name: "Buka Vault" }).click();
  }
  await page.getByText("Enkripsi & Upload", { exact: true }).waitFor();
}
