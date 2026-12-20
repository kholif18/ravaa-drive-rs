-- Kontak (CardDAV): sumber data untuk /carddav/ dan API /api/contacts.
-- `vcard` menyimpan kartu vCard utuh (RFC 6352) sebagai sumber kebenaran
-- untuk sinkronisasi; kolom terurai dipakai API web & pencarian.

CREATE TABLE IF NOT EXISTS "Contact" (
    "id" TEXT NOT NULL PRIMARY KEY,
    "ownerId" TEXT NOT NULL,
    "uid" TEXT NOT NULL,
    "firstName" TEXT,
    "lastName" TEXT,
    "displayName" TEXT NOT NULL,
    "email" TEXT,
    "phone" TEXT,
    "organization" TEXT,
    "title" TEXT,
    "note" TEXT,
    "vcard" TEXT NOT NULL,
    "etag" TEXT,
    "createdAt" TEXT NOT NULL,
    "updatedAt" TEXT NOT NULL,
    CONSTRAINT "Contact_ownerId_fkey" FOREIGN KEY ("ownerId") REFERENCES "User" ("id") ON DELETE CASCADE ON UPDATE CASCADE,
    CONSTRAINT "Contact_ownerId_uid_key" UNIQUE ("ownerId", "uid")
);

CREATE INDEX IF NOT EXISTS "Contact_ownerId_idx" ON "Contact" ("ownerId");
