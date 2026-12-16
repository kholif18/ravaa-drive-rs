//! Kategori storage — mirror `lib/file-categories.ts`.
//!
//! Dipakai `GET /api/files/storage-stats` (dan di mana pun butuh pengelompokan
//! kasar "jenis file apa ini"). Urutan, label, dan warna harus persis —
//! frontend merender array kategori berurutan.

/// Info satu kategori (key, label CSS, warna bar).
pub struct CategoryInfo {
    pub key: &'static str,
    pub label: &'static str,
    pub color: &'static str,
}

/// Urutan tetap — frontend mengandalkan urutan ini untuk bar storage.
pub const STORAGE_CATEGORIES: [CategoryInfo; 7] = [
    CategoryInfo {
        key: "image",
        label: "Images",
        color: "bg-green-500",
    },
    CategoryInfo {
        key: "video",
        label: "Videos",
        color: "bg-purple-500",
    },
    CategoryInfo {
        key: "audio",
        label: "Audio",
        color: "bg-pink-500",
    },
    CategoryInfo {
        key: "document",
        label: "Documents",
        color: "bg-blue-500",
    },
    CategoryInfo {
        key: "archive",
        label: "Archives",
        color: "bg-amber-500",
    },
    CategoryInfo {
        key: "code",
        label: "Code",
        color: "bg-cyan-500",
    },
    CategoryInfo {
        key: "other",
        label: "Other",
        color: "bg-slate-500",
    },
];

const DOCUMENT_EXTS: &[&str] = &[
    "doc", "docx", "xls", "xlsx", "ppt", "pptx", "odt", "ods", "odp", "rtf", "txt", "md", "csv",
    "epub", "pdf",
];
const ARCHIVE_EXTS: &[&str] = &["zip", "rar", "7z", "tar", "gz", "bz2", "xz", "tgz", "iso"];
const CODE_EXTS: &[&str] = &[
    "js", "ts", "jsx", "tsx", "py", "java", "c", "cpp", "h", "hpp", "cs", "go", "rb", "rs", "php",
    "sh", "sql", "css", "scss", "sass", "yaml", "yml", "toml", "vue", "svelte", "kt", "swift",
    "dart", "lua", "r", "pl",
];

/// Kategori kasar untuk satu file — mimeType dulu, fallback ekstensi.
///
/// Urutan pemeriksaan identik JS (quirk dipertahankan): `image/video/audio`
/// via prefix mime → document (mime pdf ATAU ekstensi) → archive (ekstensi
/// ATAU mime mengandung "zip"/"compressed") → code → other. Akibatnya file
/// `x.js` ber-mime `application/zip` jadi **archive**, bukan code.
pub fn categorize_file(mime: &str, name: &str) -> &'static str {
    let m = mime.to_lowercase();
    if m.starts_with("image/") {
        return "image";
    }
    if m.starts_with("video/") {
        return "video";
    }
    if m.starts_with("audio/") {
        return "audio";
    }

    let ext = match name.rfind('.') {
        Some(dot) => name[dot + 1..].to_lowercase(),
        None => String::new(),
    };

    if m == "application/pdf" || DOCUMENT_EXTS.contains(&ext.as_str()) {
        return "document";
    }
    if ARCHIVE_EXTS.contains(&ext.as_str()) || m.contains("zip") || m.contains("compressed") {
        return "archive";
    }
    if CODE_EXTS.contains(&ext.as_str()) {
        return "code";
    }
    "other"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefix_mime_wins() {
        assert_eq!(categorize_file("image/png", "foto.PNG"), "image");
        assert_eq!(categorize_file("video/mp4", "a.mp4"), "video");
        assert_eq!(categorize_file("audio/mpeg", "lagu.mp3"), "audio");
        // mime image dengan ekstensi aneh tetap image (dicek duluan).
        assert_eq!(categorize_file("image/svg+xml", "ikon.zip"), "image");
    }

    #[test]
    fn documents() {
        assert_eq!(categorize_file("application/pdf", "dok.pdf"), "document");
        assert_eq!(categorize_file("text/plain", "catatan.txt"), "document");
        assert_eq!(
            categorize_file("application/octet-stream", "buku.epub"),
            "document"
        );
        // mime pdf menang walau ekstensi bukan dokumenter.
        assert_eq!(categorize_file("application/pdf", "aneh.xyz"), "document");
    }

    #[test]
    fn archive_before_code_quirk() {
        assert_eq!(categorize_file("application/zip", "arsip.zip"), "archive");
        // Quirk: mime mengandung "zip" menang sebelum cek ekstensi code.
        assert_eq!(
            categorize_file("application/x-zip-compressed", "skrip.js"),
            "archive"
        );
        assert_eq!(categorize_file("application/gzip", "b.tar.gz"), "archive");
        // Tanpa ekstensi tapi mime compressed → archive.
        assert_eq!(
            categorize_file("application/x-compressed", "tanpa-ekstensi"),
            "archive"
        );
    }

    #[test]
    fn code_and_other() {
        assert_eq!(categorize_file("text/plain", "skrip.py"), "code");
        assert_eq!(categorize_file("text/javascript", "app.tsx"), "code");
        // Tanpa titik sama sekali → ext kosong → other.
        assert_eq!(
            categorize_file("application/octet-stream", "tanpatitik"),
            "other"
        );
        // Titik di akhir → ext kosong.
        assert_eq!(
            categorize_file("application/octet-stream", "akhir."),
            "other"
        );
        assert_eq!(
            categorize_file("application/octet-stream", "aneh.xyz"),
            "other"
        );
        // Ekstensi case campur.
        assert_eq!(categorize_file("text/plain", "Data.CSV"), "document");
    }
}
