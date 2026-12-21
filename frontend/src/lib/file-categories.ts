/**
 * File-type categories used by the storage statistics page (and anywhere
 * else that needs a coarse "what kind of file is this" grouping).
 */

export type StorageCategoryKey =
  | "image"
  | "video"
  | "audio"
  | "document"
  | "archive"
  | "code"
  | "other";

export interface StorageCategoryInfo {
  key: StorageCategoryKey;
  label: string;
  /** Tailwind text color for the category bar/icon. */
  color: string;
}

export const STORAGE_CATEGORIES: StorageCategoryInfo[] = [
  { key: "image", label: "Images", color: "bg-green-500" },
  { key: "video", label: "Videos", color: "bg-purple-500" },
  { key: "audio", label: "Audio", color: "bg-pink-500" },
  { key: "document", label: "Documents", color: "bg-blue-500" },
  { key: "archive", label: "Archives", color: "bg-amber-500" },
  { key: "code", label: "Code", color: "bg-cyan-500" },
  { key: "other", label: "Other", color: "bg-slate-500" },
];

// Catatan: fungsi `categorizeFile` pernah ada di sini tapi tidak pernah
// dipakai (halaman statistik memakai konstanta di atas apa adanya) —
// dihapus 21 Des 2026 sebagai kode yatim.