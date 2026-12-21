import { expect, test } from "@playwright/test";
import { E2E_EMAIL, login, seedUser } from "./seed";

test.beforeAll(async () => {
  await seedUser();
});

test("login sukses masuk ke My Drive, password salah tetap di login", async ({ page }) => {
  await page.goto("/login");
  await page.locator('input[type="email"]').fill(E2E_EMAIL);
  await page.locator('input[type="password"]').fill("salah-total");
  await page.getByRole("button", { name: "Sign in" }).click();
  await page.waitForTimeout(800);
  expect(page.url()).toContain("/login");

  await login(page);
  await expect(page.getByRole("heading", { name: "My Drive" })).toBeVisible();
});

test("sidebar berkelompok: Drive, Sharing, Workspace, Tools terlihat", async ({ page }) => {
  await login(page);
  const nav = page.locator("nav").first();
  for (const label of ["Drive", "Sharing", "Workspace", "Tools"]) {
    await expect(nav.getByText(label, { exact: true })).toBeVisible();
  }
  await expect(nav.getByText("Shared with me")).toBeVisible();
  await expect(nav.getByText("My Shares")).toBeVisible();
  await expect(nav.getByText("Vault")).toBeVisible();
});

test("buat folder dari My Drive tampil di grid", async ({ page }) => {
  await login(page);
  await page.getByRole("button", { name: /New Folder/ }).click();
  await page.getByPlaceholder("My Folder").fill("E2E Folder");
  await page.getByRole("button", { name: "Create", exact: true }).click();
  await expect(page.getByText("E2E Folder")).toBeVisible();
});

test("navigasi ke My Shares dan Vault lewat sidebar", async ({ page }) => {
  await login(page);
  await page.locator("nav").first().getByText("My Shares").click();
  await page.waitForURL("**/drive/my-shares");
  await expect(page.getByRole("heading", { name: "My Shares" })).toBeVisible();

  await page.locator("nav").first().getByText("Vault", { exact: true }).click();
  await page.waitForURL("**/vault");
  await expect(
    page.getByText("Buat Vault Terenkripsi").or(page.getByText("Vault Terkunci"))
  ).toBeVisible();
});
