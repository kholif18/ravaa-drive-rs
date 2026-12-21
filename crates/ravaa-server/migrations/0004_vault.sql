-- Vault E2E (opt-in, pribadi): server hanya menyimpan bahan kriptografi
-- publik (salt + wrapped key) dan ciphertext metadata/file. Plaintext
-- nama file, isi file, dan password vault TIDAK PERNAH menyentuh server.
-- Blob ciphertext disimpan di disk: data/uploads/vault/{userId}/{id}.bin

-- CreateTable
CREATE TABLE IF NOT EXISTS "VaultKey" (
    "id" TEXT NOT NULL PRIMARY KEY,
    "userId" TEXT NOT NULL,
    "salt" TEXT NOT NULL,
    "wrappedKey" TEXT NOT NULL,
    "wrapIv" TEXT NOT NULL,
    "kdfIterations" INTEGER NOT NULL,
    "createdAt" DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
    "updatedAt" DATETIME NOT NULL,
    CONSTRAINT "VaultKey_userId_fkey" FOREIGN KEY ("userId") REFERENCES "User" ("id") ON DELETE CASCADE ON UPDATE CASCADE
);

-- CreateTable
CREATE TABLE IF NOT EXISTS "VaultFile" (
    "id" TEXT NOT NULL PRIMARY KEY,
    "userId" TEXT NOT NULL,
    "metaCipher" TEXT NOT NULL,
    "metaIv" TEXT NOT NULL,
    "size" BIGINT NOT NULL,
    "createdAt" DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
    "updatedAt" DATETIME NOT NULL,
    CONSTRAINT "VaultFile_userId_fkey" FOREIGN KEY ("userId") REFERENCES "User" ("id") ON DELETE CASCADE ON UPDATE CASCADE
);

-- CreateIndex
CREATE UNIQUE INDEX IF NOT EXISTS "VaultKey_userId_key" ON "VaultKey"("userId");

-- CreateIndex
CREATE INDEX IF NOT EXISTS "VaultFile_userId_idx" ON "VaultFile"("userId");
