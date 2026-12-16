
import { cn } from "@/lib/utils";

/**
 * Kora icon theme (https://github.com/bikass/kora) — GPL-3.0.
 * Full-color SVG icons for folders and file types.
 */

export const KORA_FOLDER = "/icons/kora/folder.svg";

/**
 * Accent color per Kora icon file — dark card background + bright label
 * color derived from the icon's dominant colors (PDF: bg #2C1F30, text
 * #FF6467). Keeps every file type visually distinct at a glance.
 */
const KORA_ACCENTS: Record<string, { bg: string; text: string }> = {
  "application-pdf.svg": { bg: "#2C1F30", text: "#FF6467" },
  // Office
  "application-msword.svg": { bg: "#152B45", text: "#5BA8E8" },
  "application-vnd.ms-excel.svg": { bg: "#0F2B17", text: "#4ADE80" },
  "text-csv.svg": { bg: "#0F2B17", text: "#4ADE80" },
  "application-vnd.ms-powerpoint.svg": { bg: "#2E1710", text: "#FF7A59" },
  "application-vnd.oasis.opendocument.text.svg": { bg: "#152B45", text: "#5BA8E8" },
  "application-vnd.oasis.opendocument.spreadsheet.svg": { bg: "#0F2B17", text: "#5FAD74" },
  "application-vnd.oasis.opendocument.presentation.svg": { bg: "#2E1710", text: "#FF7A59" },
  "application-vnd.oasis.opendocument.graphics.svg": { bg: "#2B2416", text: "#D9BC6A" },
  "text-rtf.svg": { bg: "#23262B", text: "#B5BDC2" },
  "text-markdown.svg": { bg: "#23262B", text: "#B5BDC2" },
  "text-html.svg": { bg: "#241530", text: "#C99BDE" },
  "application-xml.svg": { bg: "#122F33", text: "#7CC7D9" },
  // Code & dev
  "application-json.svg": { bg: "#122F33", text: "#7CC7D9" },
  "application-javascript.svg": { bg: "#2E2408", text: "#D9A92E" },
  "text-x-python.svg": { bg: "#2E2A10", text: "#F9C230" },
  "text-x-java.svg": { bg: "#2E1810", text: "#FF8A5C" },
  "text-x-c++.svg": { bg: "#2B2416", text: "#D9B93E" },
  "text-x-c.svg": { bg: "#2B2416", text: "#D9B93E" },
  "application-x-php.svg": { bg: "#1B1E33", text: "#8E98C5" },
  "application-x-shellscript.svg": { bg: "#23262B", text: "#B5BDC2" },
  "application-sql.svg": { bg: "#102433", text: "#70A8EB" },
  "text-x-tex.svg": { bg: "#2A1633", text: "#BD6CDF" },
  "application-x-msdownload.svg": { bg: "#23262B", text: "#B5BDC2" },
  // Archives
  "application-zip.svg": { bg: "#0C2E22", text: "#3EC884" },
  "application-x-rar.svg": { bg: "#0C2E22", text: "#3EC884" },
  "application-7zip.svg": { bg: "#0C2E22", text: "#3EC884" },
  "application-archive.svg": { bg: "#0C2E22", text: "#3EC884" },
  // Media
  "audio-x-generic.svg": { bg: "#2A1633", text: "#D59CFF" },
  // Fallback — generic text / document
  "text-x-generic.svg": { bg: "#23262B", text: "#B5BDC2" },
};

export function getKoraFileAccent(name: string, mimeType: string): { bg: string; text: string } {
  const icon = getKoraFileIcon(name, mimeType);
  const iconFile = icon.split("/").pop() ?? "";
  return KORA_ACCENTS[iconFile] ?? { bg: "#23262B", text: "#B5BDC2" };
}

export function getKoraFileIcon(name: string, mimeType: string): string {
  const n = name.toLowerCase();
  const m = mimeType.toLowerCase();

  // Images
  if (/\.(png|jpe?g|gif|webp|svg|bmp|ico|heic|avif)$/.test(n)) {
    return "/icons/kora/image-x-generic.svg";
  }
  // Videos
  if (/\.(mp4|webm|mkv|avi|mov|wmv|flv|m4v|3gp)$/.test(n)) {
    return "/icons/kora/video-x-generic.svg";
  }
  // Audio
  if (m.startsWith("audio/") || /\.(mp3|wav|flac|aac|ogg|m4a|opus)$/.test(n)) {
    return "/icons/kora/audio-x-generic.svg";
  }
  // PDF
  if (/\.pdf$/.test(n)) {
    return "/icons/kora/application-pdf.svg";
  }
  // Archives
  if (m.includes("zip") || /\.zip$/.test(n)) {
    return "/icons/kora/application-zip.svg";
  }
  if (m.includes("rar") || /\.rar$/.test(n)) {
    return "/icons/kora/application-x-rar.svg";
  }
  if (m.includes("7z") || /\.7z$/.test(n)) {
    return "/icons/kora/application-7zip.svg";
  }
  if (m.includes("archive") || /\.(tar|gz|bz2|xz|tgz|zst)$/.test(n)) {
    return "/icons/kora/application-archive.svg";
  }

  // ─── Office & documents ───────────────────────────────────────────
  // Word: .doc / .docx / .dotx
  if (
    /\.docx?$/.test(n) ||
    m.includes("wordprocessingml") ||
    m.includes("msword") ||
    m.includes("ms-word")
  ) {
    return "/icons/kora/application-msword.svg";
  }
  // Excel: .xls / .xlsx / .xlsm / .csv
  if (
    /\.xlsx?$/.test(n) ||
    /\.xlsm$/.test(n) ||
    m.includes("spreadsheetml") ||
    m.includes("ms-excel")
  ) {
    return "/icons/kora/application-vnd.ms-excel.svg";
  }
  // PowerPoint: .ppt / .pptx / .pps / .pptm
  if (
    /\.pptx?$/.test(n) ||
    /\.ppsx?$/.test(n) ||
    m.includes("presentationml") ||
    m.includes("ms-powerpoint")
  ) {
    return "/icons/kora/application-vnd.ms-powerpoint.svg";
  }
  // LibreOffice / OpenDocument
  if (m.includes("opendocument.text") || /\.odt$/.test(n)) {
    return "/icons/kora/application-vnd.oasis.opendocument.text.svg";
  }
  if (m.includes("opendocument.spreadsheet") || /\.ods$/.test(n)) {
    return "/icons/kora/application-vnd.oasis.opendocument.spreadsheet.svg";
  }
  if (m.includes("opendocument.presentation") || /\.odp$/.test(n)) {
    return "/icons/kora/application-vnd.oasis.opendocument.presentation.svg";
  }
  if (m.includes("opendocument.graphics") || /\.odg$/.test(n)) {
    return "/icons/kora/application-vnd.oasis.opendocument.graphics.svg";
  }
  // RTF
  if (m.includes("rtf") || /\.rtf$/.test(n)) {
    return "/icons/kora/text-rtf.svg";
  }
  // CSV
  if (m.includes("csv") || /\.csv$/.test(n)) {
    return "/icons/kora/text-csv.svg";
  }
  // Markdown
  if (m.includes("markdown") || /\.mdx?$/.test(n)) {
    return "/icons/kora/text-markdown.svg";
  }
  // HTML / XML
  if (m.includes("html") || /\.html?$/.test(n)) {
    return "/icons/kora/text-html.svg";
  }
  if (m.includes("xml") || /\.xml$/.test(n)) {
    return "/icons/kora/application-xml.svg";
  }

  // ─── Code & dev files ─────────────────────────────────────────────
  if (m.includes("json") || /\.json$/.test(n)) {
    return "/icons/kora/application-json.svg";
  }
  if (m.includes("javascript") || /\.m?jsx?$/.test(n) || /\.tsx?$/.test(n)) {
    return "/icons/kora/application-javascript.svg";
  }
  if (m.includes("python") || /\.pyw?$/.test(n)) {
    return "/icons/kora/text-x-python.svg";
  }
  if (m.includes("java") || /\.java$/.test(n)) {
    return "/icons/kora/text-x-java.svg";
  }
  if (m.includes("c++") || /\.(cpp|cxx|cc|hpp|hxx)$/.test(n)) {
    return "/icons/kora/text-x-c++.svg";
  }
  if (m.includes("c-source") || /\.c$/.test(n) || /\.h$/.test(n)) {
    return "/icons/kora/text-x-c.svg";
  }
  if (m.includes("php") || /\.php$/.test(n)) {
    return "/icons/kora/application-x-php.svg";
  }
  if (m.includes("shellscript") || /\.(sh|bash|zsh)$/.test(n)) {
    return "/icons/kora/application-x-shellscript.svg";
  }
  if (m.includes("sql") || /\.sql$/.test(n)) {
    return "/icons/kora/application-sql.svg";
  }
  if (m.includes("tex") || /\.(tex|ltx)$/.test(n)) {
    return "/icons/kora/text-x-tex.svg";
  }
  if (m.includes("msdownload") || /\.(exe|msi|dll)$/.test(n)) {
    return "/icons/kora/application-x-msdownload.svg";
  }

  // Fallback — generic document / text file
  if (m.startsWith("text/")) {
    return "/icons/kora/text-x-generic.svg";
  }
  return "/icons/kora/text-x-generic.svg";
}

export function KoraFolderIcon({ className }: { className?: string }) {
  return (
    <img
      src={KORA_FOLDER}
      alt=""
      draggable={false}
      className={cn("shrink-0 pointer-events-none", className)}
    />
  );
}

export function KoraFileIcon({
  name,
  mimeType,
  className,
}: {
  name: string;
  mimeType: string;
  className?: string;
}) {
  return (
    <img
      src={getKoraFileIcon(name, mimeType)}
      alt=""
      draggable={false}
      className={cn("shrink-0 pointer-events-none", className)}
    />
  );
}
