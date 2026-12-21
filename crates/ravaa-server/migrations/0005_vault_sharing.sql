-- Vault sharing antar-user: kunci publik RSA-OAEP per user disimpan di
-- VaultKey (kunci privat ikut dibungkus kunci vault). VaultShare menyimpan
-- file-key yang dibungkus kunci publik penerima + metadata yang
-- dienkripsi file-key itu — server tetap tidak bisa membaca apa pun.

-- CreateTable
CREATE TABLE IF NOT EXISTS "VaultShare" (
    "id" TEXT NOT NULL PRIMARY KEY,
    "vaultFileId" TEXT NOT NULL,
    "ownerId" TEXT NOT NULL,
    "recipientId" TEXT NOT NULL,
    "wrappedFileKey" TEXT NOT NULL,
    "metaCipher" TEXT NOT NULL,
    "metaIv" TEXT NOT NULL,
    "createdAt" DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
    "updatedAt" DATETIME NOT NULL,
    CONSTRAINT "VaultShare_vaultFileId_fkey" FOREIGN KEY ("vaultFileId") REFERENCES "VaultFile" ("id") ON DELETE CASCADE ON UPDATE CASCADE,
    CONSTRAINT "VaultShare_ownerId_fkey" FOREIGN KEY ("ownerId") REFERENCES "User" ("id") ON DELETE CASCADE ON UPDATE CASCADE,
    CONSTRAINT "VaultShare_recipientId_fkey" FOREIGN KEY ("recipientId") REFERENCES "User" ("id") ON DELETE CASCADE ON UPDATE CASCADE
);

-- CreateIndex
CREATE UNIQUE INDEX IF NOT EXISTS "VaultShare_vaultFileId_recipientId_key" ON "VaultShare"("vaultFileId", "recipientId");

-- CreateIndex
CREATE INDEX IF NOT EXISTS "VaultShare_recipientId_idx" ON "VaultShare"("recipientId");

-- CreateIndex
CREATE INDEX IF NOT EXISTS "VaultShare_ownerId_idx" ON "VaultShare"("ownerId");

ALTER TABLE "VaultKey" ADD COLUMN "publicKey" TEXT;
ALTER TABLE "VaultKey" ADD COLUMN "wrappedPrivateKey" TEXT;
ALTER TABLE "VaultKey" ADD COLUMN "privateWrapIv" TEXT;
