import { beforeAll, describe, expect, it } from "vitest";
import {
  createVaultPackage,
  decryptSharedVaultFile,
  decryptVaultFile,
  decryptVaultMetadata,
  encryptVaultFile,
  encryptVaultMetadata,
  importFileKey,
  unlockVault,
  unwrapFileKeyRaw,
  wrapFileKeyForRecipient,
} from "./vault-crypto";

// vault-crypto membaca `window.crypto` — di node test kita sediakan
// stub minimal (WebCrypto Node tersedia global di globalThis.crypto).
beforeAll(() => {
  (globalThis as unknown as { window: unknown }).window = {
    isSecureContext: true,
    crypto: globalThis.crypto,
  };
});

describe("vault-crypto (WebCrypto)", () => {
  it("setup → encrypt file → unlock dengan password benar → dekripsi sama", async () => {
    const { pkg, vaultKey } = await createVaultPackage("password-vault-1");
    const file = new File(["halo vault"], "catatan.txt", { type: "text/plain" });
    const { ciphertext, meta } = await encryptVaultFile(file, vaultKey);
    // Ciphertext tidak boleh sama isi dan tidak boleh berisi plaintext.
    expect(new TextDecoder().decode(ciphertext)).not.toContain("halo vault");

    // Metadata ikut terenkripsi; nama asli tak tampak di ciphertext.
    const encMeta = await encryptVaultMetadata(meta, vaultKey);
    expect(encMeta.metaCipher).not.toContain("catatan.txt");

    const { vaultKey: unlocked } = await unlockVault("password-vault-1", pkg);
    const decMeta = await decryptVaultMetadata(encMeta.metaCipher, encMeta.metaIv, unlocked);
    const blob = await decryptVaultFile(decMeta, unlocked, ciphertext);
    expect(await blob.text()).toBe("halo vault");
    expect(decMeta.name).toBe("catatan.txt");
  });

  it("password salah menolak unlock", async () => {
    const { pkg } = await createVaultPackage("password-benar");
    await expect(unlockVault("password-salah", pkg)).rejects.toThrow();
  });

  it("berbagi antar-user: file-key dibungkus kunci publik penerima", async () => {
    const owner = await createVaultPackage("password-owner");
    const recipient = await createVaultPackage("password-penerima");
    const { vaultKey: unlockedRecipient } = await unlockVault(
      "password-penerima",
      recipient.pkg
    );
    void unlockedRecipient;

    const file = new File(["rahasia bersama"], "data.txt", { type: "text/plain" });
    const { ciphertext, meta } = await encryptVaultFile(file, owner.vaultKey);

    // Pemilik: buka file-key, enkripsi metadata dengan file-key itu,
    // bungkus file-key untuk penerima — persis alur halaman Vault.
    const rawFileKey = await unwrapFileKeyRaw(meta, owner.vaultKey);
    const fileKey = await importFileKey(rawFileKey);
    const metaEnc = await encryptVaultMetadata(meta, fileKey);
    const wrapped = await wrapFileKeyForRecipient(rawFileKey, recipient.pkg.publicKey!);

    const { blob, meta: decMeta } = await decryptSharedVaultFile({
      metaCipher: metaEnc.metaCipher,
      metaIv: metaEnc.metaIv,
      wrappedFileKey: wrapped,
      privateKey: recipient.privateKey,
      ciphertext,
    });
    expect(await blob.text()).toBe("rahasia bersama");
    expect(decMeta.name).toBe("data.txt");
  });
});
