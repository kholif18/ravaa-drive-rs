//! Pengumpulan file dari event drag & drop — termasuk folder.
//!
//! Chrome/Firefox TIDAK mengisi `dataTransfer.files` saat user menyeret
//! folder dari OS (hanya 1 item "file" di `dataTransfer.items` yang
//! merepresentasikan direktori). Karena itu drop folder harus ditraversi
//! lewat `webkitGetAsEntry()` secara rekursif — hasilnya diberi
//! `webkitRelativePath` supaya antrean upload mengarah ke
//! `POST /api/files/upload-folder` (sama seperti folder picker).

export interface DroppedFile {
  file: File;
  /** Path relatif dalam folder yang diseret, mis. `FolderA/Sub/b.txt`. */
  relativePath?: string;
}

type DirEntry = {
  isDirectory: boolean;
  name: string;
  fullPath: string;
  file(cb: (f: File | null) => void, errCb?: () => void): void;
  createReader(): {
    readEntries(cb: (entries: DirEntry[]) => void, errCb?: () => void): void;
  };
};

function entryToFile(entry: DirEntry): Promise<DroppedFile | null> {
  return new Promise((resolve) => {
    entry.file(
      (file) =>
        resolve(
          file
            ? {
                file,
                // fullPath selalu diawali "/" — buang agar cocok dengan
                // format webkitRelativePath dari folder picker.
                relativePath: entry.fullPath.replace(/^\//, ""),
              }
            : null
        ),
      () => resolve(null)
    );
  });
}

/** Baca seluruh isi satu direktori (readEntries max 100/batch → loop). */
function readAllEntries(reader: ReturnType<DirEntry["createReader"]>): Promise<DirEntry[]> {
  return new Promise((resolve) => {
    const all: DirEntry[] = [];
    const step = () => {
      reader.readEntries((batch) => {
        if (batch.length === 0) {
          resolve(all);
          return;
        }
        all.push(...batch);
        step();
      }, () => resolve(all));
    };
    step();
  });
}

async function traverse(entry: DirEntry, out: DroppedFile[], dirs: string[]): Promise<void> {
  if (entry.isDirectory) {
    // Catat setiap direktori (termasuk yang kosong) agar ikut dibuat
    // di server — file manager asli mempertahankan folder kosong.
    const rel = entry.fullPath.replace(/^\//, "");
    if (rel) dirs.push(rel);
    const children = await readAllEntries(entry.createReader());
    for (const child of children) {
      await traverse(child, out, dirs);
    }
  } else {
    const dropped = await entryToFile(entry);
    if (dropped) out.push(dropped);
  }
}

/**
 * Ambil semua file dari `DataTransfer` — termasuk folder yang diseret.
 *
 * - Ada entry direktori → traversal rekursif, setiap file diberi
 *   `relativePath` (dan `webkitRelativePath` agar antrean upload folder).
 * - Hanya file biasa → kembalikan apa adanya tanpa `relativePath`.
 */
export async function collectDroppedFiles(
  dt: DataTransfer
): Promise<{ files: DroppedFile[]; dirs: string[] }> {
  const items = Array.from(dt.items || []);
  const entries = items
    .map((item) =>
      typeof item.webkitGetAsEntry === "function"
        ? (item.webkitGetAsEntry() as DirEntry | null)
        : null
    )
    .filter((e): e is DirEntry => e !== null);

  // Fallback: tanpa dukungan entry → pakai files biasa (drop file polos).
  if (entries.length === 0) {
    return { files: Array.from(dt.files || []).map((file) => ({ file })), dirs: [] };
  }

  const out: DroppedFile[] = [];
  const dirs: string[] = [];
  for (const entry of entries) {
    await traverse(entry, out, dirs);
  }
  // Beberapa browser tetap mengisi .files untuk file polos yang juga
  // muncul di items — cegah duplikat berdasarkan nama+ukuran.
  if (out.length === 0 && dirs.length === 0) {
    return { files: Array.from(dt.files || []).map((file) => ({ file })), dirs: [] };
  }
  return { files: out, dirs };
}

/**
 * Tangkapan hasil `collectDroppedFiles` → array `File` siap `addFiles()`.
 * `webkitRelativePath` di-define manual karena File hasil traversal tidak
 * memilikinya — properti itulah yang dibaca widget upload untuk memilih
 * endpoint `/api/files/upload-folder`.
 */
export function toUploadFiles(dropped: {
  files: DroppedFile[];
  dirs: string[];
}): { files: File[]; isFolder: boolean; dirs: string[] } {
  const isFolder = dropped.files.some((d) => d.relativePath) || dropped.dirs.length > 0;
  const files = dropped.files.map(({ file, relativePath }) => {
    if (relativePath && !(file as File & { webkitRelativePath?: string }).webkitRelativePath) {
      Object.defineProperty(file, "webkitRelativePath", {
        value: relativePath,
        configurable: true,
      });
    }
    return file;
  });
  return { files, isFolder, dirs: dropped.dirs };
}
