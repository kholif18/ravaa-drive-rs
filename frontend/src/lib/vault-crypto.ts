//! Kriptografi Vault E2E (client-side murni, WebCrypto).
//!
//! Model kepercayaan: server adalah penyimpanan ciphertext buta. Kunci
//! vault dibangkitkan di browser, dibungkus KEK hasil PBKDF2-SHA256 dari
//! password vault, dan hanya paket bungkusannya yang disimpan server.
//! Password dan kunci asli tidak pernah meninggalkan browser — lupa
//! password berarti vault tidak bisa dibuka (tidak ada recovery).
//!
//! Setiap file memakai file-key acak sendiri (AES-GCM 256) yang dibungkus
//! kunci vault; metadata file (nama, mime, ukuran asli, iv) dienkripsi
//! sebagai satu blob JSON dengan kunci vault.

export const VAULT_KDF_ITERATIONS = 600_000;
/** Batas plaintext per file: enkripsi browser memuat file utuh di RAM. */
export const VAULT_MAX_FILE_BYTES = 256 * 1024 * 1024;

export interface VaultKeyPackage {
  salt: string;
  wrappedKey: string;
  wrapIv: string;
  kdfIterations: number;
  /** Kunci publik RSA-OAEP (SPKI base64) untuk berbagi antar-user. */
  publicKey?: string | null;
  /** Kunci privat PKCS8 yang dibungkus kunci vault (base64). */
  wrappedPrivateKey?: string | null;
  privateWrapIv?: string | null;
}

export interface VaultFileMeta {
  v: 1;
  name: string;
  mimeType: string;
  /** Ukuran plaintext asli (byte). */
  size: number;
  fileIv: string;
  wrappedFileKey: string;
  wrapIv: string;
}

function subtle(): SubtleCrypto {
  if (!window.isSecureContext || !window.crypto?.subtle) {
    throw new Error("Vault butuh konteks aman (HTTPS atau localhost)");
  }
  return window.crypto.subtle;
}

function randomBytes(length: number): Uint8Array<ArrayBuffer> {
  const buf = new Uint8Array(length);
  window.crypto.getRandomValues(buf);
  return buf;
}

function bytesToBase64(data: ArrayBuffer | Uint8Array): string {
  const bytes = data instanceof Uint8Array ? data : new Uint8Array(data);
  let binary = "";
  const CHUNK = 0x8000;
  for (let i = 0; i < bytes.length; i += CHUNK) {
    binary += String.fromCharCode(...bytes.subarray(i, i + CHUNK));
  }
  return btoa(binary);
}

function base64ToBytes(b64: string): Uint8Array<ArrayBuffer> {
  const binary = atob(b64);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i++) bytes[i] = binary.charCodeAt(i);
  return bytes;
}

async function deriveKek(
  password: string,
  saltB64: string,
  iterations: number
): Promise<CryptoKey> {
  const base = await subtle().importKey(
    "raw",
    new TextEncoder().encode(password),
    "PBKDF2",
    false,
    ["deriveKey"]
  );
  return subtle().deriveKey(
    {
      name: "PBKDF2",
      salt: base64ToBytes(saltB64) as BufferSource,
      iterations,
      hash: "SHA-256",
    },
    base,
    { name: "AES-GCM", length: 256 },
    false,
    ["encrypt", "decrypt"]
  );
}

async function generateAesKey(): Promise<CryptoKey> {
  return subtle().generateKey({ name: "AES-GCM", length: 256 }, true, [
    "encrypt",
    "decrypt",
  ]);
}

async function wrapKeyRaw(
  kek: CryptoKey,
  raw: ArrayBuffer
): Promise<{ wrappedKey: string; wrapIv: string }> {
  const iv = randomBytes(12);
  const wrapped = await subtle().encrypt({ name: "AES-GCM", iv }, kek, raw);
  return { wrappedKey: bytesToBase64(wrapped), wrapIv: bytesToBase64(iv) };
}

/** Pasangan kunci RSA-OAEP 2048 untuk berbagi file antar-user. */
async function generateRsaKeyPair(): Promise<{
  pair: CryptoKeyPair;
  publicKeyB64: string;
  privatePkcs8: ArrayBuffer;
}> {
  const pair = (await subtle().generateKey(
    {
      name: "RSA-OAEP",
      modulusLength: 2048,
      publicExponent: new Uint8Array([1, 0, 1]),
      hash: "SHA-256",
    },
    true,
    ["encrypt", "decrypt"]
  )) as CryptoKeyPair;
  const spki = await subtle().exportKey("spki", pair.publicKey);
  const pkcs8 = await subtle().exportKey("pkcs8", pair.privateKey);
  return { pair, publicKeyB64: bytesToBase64(spki), privatePkcs8: pkcs8 };
}

/** Bungkus kunci privat RSA dengan kunci vault (AES-GCM). */
async function wrapPrivateKey(
  vaultKey: CryptoKey,
  pkcs8: ArrayBuffer
): Promise<{ wrappedPrivateKey: string; privateWrapIv: string }> {
  const { wrappedKey, wrapIv } = await wrapKeyRaw(vaultKey, pkcs8);
  return { wrappedPrivateKey: wrappedKey, privateWrapIv: wrapIv };
}

/** Setup vault baru: kunci vault + pasangan RSA, dibungkus password vault. */
export async function createVaultPackage(
  password: string
): Promise<{ pkg: VaultKeyPackage; vaultKey: CryptoKey; privateKey: CryptoKey }> {
  const salt = bytesToBase64(randomBytes(16));
  const kek = await deriveKek(password, salt, VAULT_KDF_ITERATIONS);
  const vaultKey = await generateAesKey();
  const raw = await subtle().exportKey("raw", vaultKey);
  const { wrappedKey, wrapIv } = await wrapKeyRaw(kek, raw);
  const { pair, publicKeyB64, privatePkcs8 } = await generateRsaKeyPair();
  const { wrappedPrivateKey, privateWrapIv } = await wrapPrivateKey(vaultKey, privatePkcs8);
  return {
    pkg: {
      salt,
      wrappedKey,
      wrapIv,
      kdfIterations: VAULT_KDF_ITERATIONS,
      publicKey: publicKeyB64,
      wrappedPrivateKey,
      privateWrapIv,
    },
    vaultKey,
    privateKey: pair.privateKey,
  };
}

/** Buka vault: derive KEK lalu unwrap. Password salah → melempar error.
 *  Kunci privat RSA ikut dibuka bila paket punya (vault pasca-fitur-share);
 *  gagal membuka privat tidak menghalangi vault utama (kembali null). */
export async function unlockVault(
  password: string,
  pkg: VaultKeyPackage
): Promise<{ vaultKey: CryptoKey; privateKey: CryptoKey | null }> {
  const kek = await deriveKek(password, pkg.salt, pkg.kdfIterations);
  const raw = await subtle().decrypt(
    { name: "AES-GCM", iv: base64ToBytes(pkg.wrapIv) as BufferSource },
    kek,
    base64ToBytes(pkg.wrappedKey) as BufferSource
  );
  const vaultKey = await subtle().importKey(
    "raw",
    raw,
    { name: "AES-GCM", length: 256 },
    true,
    ["encrypt", "decrypt"]
  );
  let privateKey: CryptoKey | null = null;
  if (pkg.wrappedPrivateKey && pkg.privateWrapIv) {
    try {
      const pkcs8 = await subtle().decrypt(
        { name: "AES-GCM", iv: base64ToBytes(pkg.privateWrapIv) as BufferSource },
        vaultKey,
        base64ToBytes(pkg.wrappedPrivateKey) as BufferSource
      );
      privateKey = await subtle().importKey(
        "pkcs8",
        pkcs8,
        { name: "RSA-OAEP", hash: "SHA-256" },
        true,
        ["decrypt"]
      );
    } catch {
      privateKey = null;
    }
  }
  return { vaultKey, privateKey };
}

/** Buat pasangan RSA untuk vault lama (upgrade sekali jalan saat unlock). */
export async function generateShareKeyPair(vaultKey: CryptoKey): Promise<{
  publicKey: string;
  wrappedPrivateKey: string;
  privateWrapIv: string;
  privateKey: CryptoKey;
}> {
  const { pair, publicKeyB64, privatePkcs8 } = await generateRsaKeyPair();
  const { wrappedPrivateKey, privateWrapIv } = await wrapPrivateKey(vaultKey, privatePkcs8);
  return { publicKey: publicKeyB64, wrappedPrivateKey, privateWrapIv, privateKey: pair.privateKey };
}

/** Ganti password: bungkus ulang kunci vault yang sama (file lama aman). */
export async function rewrapVaultKey(
  vaultKey: CryptoKey,
  newPassword: string
): Promise<VaultKeyPackage> {
  const salt = bytesToBase64(randomBytes(16));
  const kek = await deriveKek(newPassword, salt, VAULT_KDF_ITERATIONS);
  const raw = await subtle().exportKey("raw", vaultKey);
  const { wrappedKey, wrapIv } = await wrapKeyRaw(kek, raw);
  return { salt, wrappedKey, wrapIv, kdfIterations: VAULT_KDF_ITERATIONS };
}

/** Enkripsi satu file utuh; hasil ciphertext di-upload apa adanya. */
export async function encryptVaultFile(
  file: File,
  vaultKey: CryptoKey
): Promise<{ ciphertext: ArrayBuffer; meta: VaultFileMeta }> {
  const fileKey = await generateAesKey();
  const fileIv = randomBytes(12);
  const data = await file.arrayBuffer();
  const ciphertext = await subtle().encrypt(
    { name: "AES-GCM", iv: fileIv },
    fileKey,
    data
  );
  const rawFileKey = await subtle().exportKey("raw", fileKey);
  const { wrappedKey: wrappedFileKey, wrapIv } = await wrapKeyRaw(vaultKey, rawFileKey);
  return {
    ciphertext,
    meta: {
      v: 1,
      name: file.name,
      mimeType: file.type || "application/octet-stream",
      size: file.size,
      fileIv: bytesToBase64(fileIv),
      wrappedFileKey,
      wrapIv,
    },
  };
}

/** Dekripsi ciphertext file vault → Blob plaintext siap unduh. */
export async function decryptVaultFile(
  meta: VaultFileMeta,
  vaultKey: CryptoKey,
  ciphertext: ArrayBuffer
): Promise<Blob> {
  const rawFileKey = await subtle().decrypt(
    { name: "AES-GCM", iv: base64ToBytes(meta.wrapIv) as BufferSource },
    vaultKey,
    base64ToBytes(meta.wrappedFileKey) as BufferSource
  );
  const fileKey = await subtle().importKey(
    "raw",
    rawFileKey,
    { name: "AES-GCM", length: 256 },
    false,
    ["decrypt"]
  );
  const plain = await subtle().decrypt(
    { name: "AES-GCM", iv: base64ToBytes(meta.fileIv) as BufferSource },
    fileKey,
    ciphertext
  );
  return new Blob([plain], { type: meta.mimeType || "application/octet-stream" });
}

/** Enkripsi metadata file (JSON) dengan kunci vault. */
export async function encryptVaultMetadata(
  meta: VaultFileMeta,
  vaultKey: CryptoKey
): Promise<{ metaCipher: string; metaIv: string }> {
  const iv = randomBytes(12);
  const encoded = new TextEncoder().encode(JSON.stringify(meta));
  const cipher = await subtle().encrypt({ name: "AES-GCM", iv }, vaultKey, encoded);
  return { metaCipher: bytesToBase64(cipher), metaIv: bytesToBase64(iv) };
}

/** Dekripsi metadata file vault. */
export async function decryptVaultMetadata(
  metaCipher: string,
  metaIv: string,
  vaultKey: CryptoKey
): Promise<VaultFileMeta> {
  const plain = await subtle().decrypt(
    { name: "AES-GCM", iv: base64ToBytes(metaIv) as BufferSource },
    vaultKey,
    base64ToBytes(metaCipher) as BufferSource
  );
  return JSON.parse(new TextDecoder().decode(plain)) as VaultFileMeta;
}

// ── Berbagi antar-user ────────────────────────────────────────────────────

/** Lepas bungkusan file-key milik pemilik → raw bytes file-key. */
export async function unwrapFileKeyRaw(
  meta: VaultFileMeta,
  vaultKey: CryptoKey
): Promise<ArrayBuffer> {
  return subtle().decrypt(
    { name: "AES-GCM", iv: base64ToBytes(meta.wrapIv) as BufferSource },
    vaultKey,
    base64ToBytes(meta.wrappedFileKey) as BufferSource
  );
}

/** Import raw file-key sebagai AES key (untuk enkripsi metadata share). */
export async function importFileKey(raw: ArrayBuffer): Promise<CryptoKey> {
  return subtle().importKey("raw", raw, { name: "AES-GCM", length: 256 }, false, [
    "encrypt",
    "decrypt",
  ]);
}

/** Bungkus file-key dengan kunci publik RSA penerima (SPKI base64). */
export async function wrapFileKeyForRecipient(
  rawFileKey: ArrayBuffer,
  publicSpkiB64: string
): Promise<string> {
  const publicKey = await subtle().importKey(
    "spki",
    base64ToBytes(publicSpkiB64) as BufferSource,
    { name: "RSA-OAEP", hash: "SHA-256" },
    false,
    ["encrypt"]
  );
  const wrapped = await subtle().encrypt({ name: "RSA-OAEP" }, publicKey, rawFileKey);
  return bytesToBase64(wrapped);
}

/** Dekripsi ciphertext file dengan file-key yang sudah terbuka. */
async function decryptBytesWithFileKey(
  fileKey: CryptoKey,
  meta: VaultFileMeta,
  ciphertext: ArrayBuffer
): Promise<Blob> {
  const plain = await subtle().decrypt(
    { name: "AES-GCM", iv: base64ToBytes(meta.fileIv) as BufferSource },
    fileKey,
    ciphertext
  );
  return new Blob([plain], { type: meta.mimeType || "application/octet-stream" });
}

/** Untuk penerima: lepas RSA → file-key → dekripsi metadata yang
 *  dienkripsi file-key tersebut (varian share). */
export async function decryptSharedMetadata(
  metaCipher: string,
  metaIv: string,
  wrappedFileKeyB64: string,
  privateKey: CryptoKey
): Promise<{ meta: VaultFileMeta; rawFileKey: ArrayBuffer }> {
  const rawFileKey = await subtle().decrypt(
    { name: "RSA-OAEP" },
    privateKey,
    base64ToBytes(wrappedFileKeyB64) as BufferSource
  );
  const fileKey = await importFileKey(rawFileKey);
  const meta = await decryptVaultMetadata(metaCipher, metaIv, fileKey);
  return { meta, rawFileKey };
}

/** Untuk penerima: lepas RSA → file-key → dekripsi isi file. */
export async function decryptSharedVaultFile(args: {
  metaCipher: string;
  metaIv: string;
  wrappedFileKey: string;
  privateKey: CryptoKey;
  ciphertext: ArrayBuffer;
}): Promise<{ blob: Blob; meta: VaultFileMeta }> {
  const { meta, rawFileKey } = await decryptSharedMetadata(
    args.metaCipher,
    args.metaIv,
    args.wrappedFileKey,
    args.privateKey
  );
  const fileKey = await importFileKey(rawFileKey);
  const blob = await decryptBytesWithFileKey(fileKey, meta, args.ciphertext);
  return { blob, meta };
}
