import { expect, test } from "@playwright/test";
import { readFile } from "node:fs/promises";
import { login, seedUser, unlockVault } from "./seed";

const FILE_NAME = "e2e-note.txt";
const FILE_CONTENT = "halo vault e2e\n";

test.beforeAll(async () => {
  await seedUser();
});

test("vault: setup/unlock, upload terenkripsi, kunci, buka lagi, unduh terdekripsi sama", async ({
  page,
}) => {
  await login(page);
  await unlockVault(page);

  // Upload file lewat label-input vault (dienkripsi di browser).
  await page.locator('[data-testid="vault-file-input"]').setInputFiles({
    name: FILE_NAME,
    mimeType: "text/plain",
    buffer: Buffer.from(FILE_CONTENT),
  });
  await expect(page.getByText(FILE_NAME).first()).toBeVisible();

  // Kunci vault → form unlock muncul lagi.
  await page.getByRole("button", { name: "Kunci Vault" }).click();
  await expect(page.getByText("Vault Terkunci")).toBeVisible();

  // Buka lagi → file masih terdaftar (metadata terdekripsi untuk ditampilkan).
  await unlockVault(page);
  await expect(page.getByText(FILE_NAME).first()).toBeVisible();

  // Unduh → isi plaintext persis sama dengan yang di-upload.
  const downloadPromise = page.waitForEvent("download");
  await page.getByTitle("Download (dekripsi di browser)").first().click();
  const download = await downloadPromise;
  expect(download.suggestedFilename()).toBe(FILE_NAME);
  const path = await download.path();
  expect(path).toBeTruthy();
  const content = await readFile(path!);
  expect(content.toString()).toBe(FILE_CONTENT);
});
