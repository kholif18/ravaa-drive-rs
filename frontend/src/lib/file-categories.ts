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

const DOCUMENT_EXTS = new Set([
  "doc", "docx", "xls", "xlsx", "ppt", "pptx",
  "odt", "ods", "odp", "rtf", "txt", "md", "csv", "epub", "pdf",
]);
const ARCHIVE_EXTS = new Set(["zip", "rar", "7z", "tar", "gz", "bz2", "xz", "tgz", "iso"]);
const CODE_EXTS = new Set([
  "js", "ts", "jsx", "tsx", "py", "java", "c", "cpp", "h", "hpp", "cs",
  "go", "rb", "rs", "php", "sh", "sql", "css", "scss", "sass", "yaml",
  "yml", "toml", "vue", "svelte", "kt", "swift", "dart", "lua", "r", "pl",
]);

/** Coarse file-type category for a file (mimeType first, extension fallback). */
export function categorizeFile(mimeType: string, name: string): StorageCategoryKey {
  const m = mimeType.toLowerCase();
  if (m.startsWith("image/")) return "image";
  if (m.startsWith("video/")) return "video";
  if (m.startsWith("audio/")) return "audio";

  const dot = name.lastIndexOf(".");
  const ext = dot >= 0 ? name.slice(dot + 1).toLowerCase() : "";

  if (m === "application/pdf" || DOCUMENT_EXTS.has(ext)) return "document";
  if (ARCHIVE_EXTS.has(ext) || m.includes("zip") || m.includes("compressed")) return "archive";
  if (CODE_EXTS.has(ext)) return "code";
  return "other";
}