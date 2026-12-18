//! Indeks konten teks — mirror `lib/content-index.ts`.
//!
//! Batas & seleksi identik lama: file > 1 MB tidak diindeks; ekstensi/
//! MIME teks; konten diambil dari lokasi **default** saja; kegagalan apa pun
//! berakhir dengan menghapus indeks (stale tidak boleh bisa dicari).

use crate::js::slice_utf16;
use crate::state::AppState;

pub const MAX_INDEX_SIZE: usize = 1024 * 1024;

/// Ekstensi (regex lama `/\\.(txt|md|…)$/i` → cek suffix ".ext" pada nama huruf kecil).
const EXTENSIONS: &[&str] = &[
    "txt", "md", "markdown", "csv", "json", "xml", "html", "htm", "css", "js", "mjs", "cjs", "jsx",
    "ts", "tsx", "py", "pyw", "java", "c", "cpp", "cxx", "cc", "h", "hpp", "hxx", "php", "sh",
    "bash", "zsh", "sql", "tex", "ltx", "rtf", "log", "ini", "cfg", "conf", "yaml", "yml", "toml",
];

/// Prefix MIME yang dianggap teks.
const MIME_PREFIXES: &[&str] = &[
    "text/",
    "application/json",
    "application/xml",
    "application/javascript",
    "application/x-javascript",
    "application/x-shellscript",
    "application/sql",
    "application/x-tex",
];

/// MIME eksak (dipertahankan walau duplikat dengan prefix — ikut daftar lama).
const MIME_EXACT: &[&str] = &["application/x-httpd-php", "application/sql"];

/// `isIndexableFile(name, mimeType, fileSize)`.
pub fn is_indexable_file(name: &str, mime: &str, file_size: i64) -> bool {
    if file_size > MAX_INDEX_SIZE as i64 {
        return false;
    }
    let lower = name.to_lowercase();
    if EXTENSIONS.iter().any(|e| lower.ends_with(&format!(".{e}"))) {
        return true;
    }
    let lower_mime = mime.to_lowercase();
    if MIME_EXACT.contains(&lower_mime.as_str()) {
        return true;
    }
    MIME_PREFIXES.iter().any(|p| lower_mime.starts_with(p))
}

/// `indexFileContent(file)` — upsert satu baris per file; bukan teks → hapus
/// indeks. Selalu menelan error (kegagalan → indeks lama dihapus).
pub async fn index_file_content(state: &AppState, file: &FileIndexInput<'_>) {
    if !is_indexable_file(file.name, file.mime_type, file.file_size) {
        remove_file_content_index(state, file.id).await;
        return;
    }

    let result = async {
        let full = crate::files::storage::resolve_full_path(state, None, file.file_path)
            .await
            .map_err(|_| ())?;
        let bytes = tokio::fs::read(full).await.map_err(|_| ())?;
        let text = String::from_utf8_lossy(&bytes);
        let content = slice_utf16(&text, MAX_INDEX_SIZE);
        sqlx::query(if cfg!(feature = "postgres") {
            "INSERT INTO \"FileContentIndex\" (\"id\", \"fileId\", \"content\", \"updatedAt\") \
             VALUES ($1, $2, $3, $4::timestamptz) \
             ON CONFLICT(\"fileId\") DO UPDATE SET \"content\" = EXCLUDED.\"content\", \"updatedAt\" = EXCLUDED.\"updatedAt\""
        } else {
            "INSERT INTO FileContentIndex (id, fileId, content, updatedAt) \
             VALUES (?, ?, ?, ?) \
             ON CONFLICT(fileId) DO UPDATE SET content = excluded.content, updatedAt = excluded.updatedAt"
        })
        .bind(crate::util::new_id())
        .bind(file.id)
        .bind(&content)
        .bind(chrono::Utc::now())
        .execute(&state.db)
        .await
        .map_err(|_| ())
    }
    .await;

    if result.is_err() {
        // Kegagalan apa pun → indeks lama tidak boleh tersisa.
        remove_file_content_index(state, file.id).await;
    }
}

pub struct FileIndexInput<'a> {
    pub id: &'a str,
    pub file_path: &'a str,
    pub name: &'a str,
    pub mime_type: &'a str,
    pub file_size: i64,
}

/// `removeFileContentIndex(fileId)` — idempoten.
pub async fn remove_file_content_index(state: &AppState, file_id: &str) {
    let _ = sqlx::query(if cfg!(feature = "postgres") {
        "DELETE FROM \"FileContentIndex\" WHERE \"fileId\" = $1"
    } else {
        "DELETE FROM FileContentIndex WHERE fileId = ?"
    })
    .bind(file_id)
    .execute(&state.db)
    .await;
}

/// `removeFileContentIndexMany(ids)` — no-op bila kosong.
pub async fn remove_file_content_index_many(state: &AppState, file_ids: &[String]) {
    if file_ids.is_empty() {
        return;
    }
    let json = serde_json::to_string(file_ids).unwrap_or_else(|_| "[]".into());
    // SQLite: `json_each(?)`; PostgreSQL: `json_array_elements_text($1::json)`.
    let _ = sqlx::query(if cfg!(feature = "postgres") {
        "DELETE FROM \"FileContentIndex\" WHERE \"fileId\" IN \
         (SELECT json_array_elements_text($1::json))"
    } else {
        "DELETE FROM FileContentIndex WHERE fileId IN (SELECT value FROM json_each(?))"
    })
    .bind(&json)
    .execute(&state.db)
    .await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indexable_selection_matches_old_regex() {
        // ukuran
        assert!(!is_indexable_file(
            "a.txt",
            "text/plain",
            MAX_INDEX_SIZE as i64 + 1
        ));
        assert!(is_indexable_file("a.txt", "text/plain", 10));
        // ekstensi (case-insensitive)
        assert!(is_indexable_file(
            "Catatan.MD",
            "application/octet-stream",
            5
        ));
        assert!(is_indexable_file(
            "data.json",
            "application/octet-stream",
            5
        ));
        assert!(is_indexable_file("skrip.SH", "application/octet-stream", 5));
        assert!(!is_indexable_file("foto.jpg", "image/jpeg", 5));
        assert!(!is_indexable_file("arsip.tar.gz", "application/gzip", 5));
        // regex lama \.(txt|…)$ tetap cocok dengan ".txt" (titik di posisi 0)
        assert!(is_indexable_file(".txt", "application/octet-stream", 5));
        // MIME
        assert!(is_indexable_file("x.bin", "text/csv", 5));
        assert!(is_indexable_file("x.bin", "application/json", 5));
        assert!(is_indexable_file("x.bin", "application/x-httpd-php", 5));
        assert!(!is_indexable_file("x.bin", "image/png", 5));
    }

    #[test]
    fn utf16_slice_does_not_split_pairs() {
        // emoji = 2 unit UTF-16; potong tepat di batas pasangan
        let s = "😀".repeat(10); // 20 unit
        let out = slice_utf16(&s, 5); // unit ke-5 = setengah pasangan → mundur ke 4
        assert_eq!(out.encode_utf16().count(), 4);
        assert_eq!(out, "😀😀");
        // bawah aman
        assert_eq!(slice_utf16("pendek", 100), "pendek");
        // ASCII: irisan persis
        assert_eq!(slice_utf16("abcdef", 3), "abc");
    }
}
