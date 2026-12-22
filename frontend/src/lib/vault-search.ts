//! Pencarian & pengurutan vault di sisi klien.
//!
//! Server vault bersifat zero-knowledge: nama/mime/ukuran asli file
//! hanya ada sebagai metadata terenkripsi, jadi pencarian server-side
//! tidak mungkin tanpa membocorkan plaintext. Sebaliknya, setelah
//! unlock metadata semua entri sudah terdekripsi di memori tab
//! (lihat `decryptVaultMetadata` di vault-crypto.ts) — pencarian
//! dilakukan atas salinan itu. Query tidak pernah dikirim ke server.
//!
//! Entri yang metadata-nya gagal didekripsi (`meta === null`, mis.
//! dibagikan sebelum pasangan kunci dibuat) tetap tampil pada query
//! kosong, tetapi tidak pernah cocok dengan query berisi teks karena
//! tidak ada nama/mime yang bisa dicocokkan.

import type { VaultFileMeta } from "./vault-crypto";

/** Bentuk minimal entri vault yang bisa dicari (cukup metadata + tanggal). */
export interface VaultSearchEntry {
  meta: VaultFileMeta | null;
  createdAt: string;
}

export type VaultSortKey = "date" | "name" | "size";

/**
 * Apakah satu entri cocok dengan query? Query dipecah menjadi token
 * whitespace dan semua token harus cocok (AND); token cocok bila ia
 * substring dari nama file ATAU mime type (case-insensitive) — token
 * ekstensi seperti "pdf" dengan demikian bekerja lewat nama & mime.
 * Query kosong selalu cocok.
 */
export function vaultEntryMatches(entry: VaultSearchEntry, query: string): boolean {
  const tokens = query.toLowerCase().split(/\s+/).filter(Boolean);
  if (tokens.length === 0) return true;
  if (!entry.meta) return false;
  const name = entry.meta.name.toLowerCase();
  const mime = entry.meta.mimeType.toLowerCase();
  return tokens.every((t) => name.includes(t) || mime.includes(t));
}

/** Saring entri berdasarkan query. Mengembalikan array baru. */
export function filterVaultEntries<T extends VaultSearchEntry>(
  entries: readonly T[],
  query: string
): T[] {
  return entries.filter((e) => vaultEntryMatches(e, query));
}

/**
 * Urutkan entri tanpa memutasi array asal:
 * - `date`: terbaru dulu (sesuai urutan server),
 * - `name`: nama naik A–Z, yang tak terdekripsi di akhir,
 * - `size`: ukuran plaintext terbesar dulu, yang tak terdekripsi di akhir.
 */
export function sortVaultEntries<T extends VaultSearchEntry>(
  entries: readonly T[],
  key: VaultSortKey
): T[] {
  const byName = (a: T, b: T) =>
    (a.meta?.name ?? "").localeCompare(b.meta?.name ?? "");
  const sorted = [...entries];
  switch (key) {
    case "name":
      sorted.sort((a, b) => {
        if (!a.meta && !b.meta) return 0;
        if (!a.meta) return 1;
        if (!b.meta) return -1;
        return byName(a, b);
      });
      break;
    case "size":
      sorted.sort((a, b) => {
        if (!a.meta && !b.meta) return 0;
        if (!a.meta) return 1;
        if (!b.meta) return -1;
        return b.meta.size - a.meta.size || byName(a, b);
      });
      break;
    case "date":
      sorted.sort(
        (a, b) => b.createdAt.localeCompare(a.createdAt) || byName(a, b)
      );
      break;
  }
  return sorted;
}
