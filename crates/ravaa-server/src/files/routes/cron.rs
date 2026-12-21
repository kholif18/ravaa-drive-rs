//! `POST|GET /api/cron/trash` — purge trash otomatis via cron job atau manual admin.
//! Mirror `app/api/cron/trash/route.ts` lama.

use axum::{extract::State, http::HeaderMap, Json};
use serde_json::{json, Value};

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::files::lifecycle;
use crate::state::AppState;

/// `POST|GET /api/cron/trash` — purge trash yang sudah lewat masa retensi.
/// Allow: `x-cron-secret` header (systemd timer) ATAU user admin.
pub async fn handle(
    State(state): State<AppState>,
    headers: HeaderMap,
    user: Option<axum::Extension<AuthUser>>,
) -> ApiResult<Json<Value>> {
    let cron_secret = std::env::var("CRON_SECRET").ok();
    let header_secret = headers.get("x-cron-secret").and_then(|v| v.to_str().ok());

    let is_cron =
        cron_secret.is_some() && header_secret.is_some() && cron_secret.as_deref() == header_secret;

    if !is_cron {
        // Jika bukan via cron secret, butuh auth admin.
        let Some(axum::Extension(auth_user)) = user else {
            return Err(ApiError::unauthorized("Unauthorized"));
        };
        if auth_user.role != "admin" {
            return Err(ApiError::forbidden("Forbidden"));
        }
    }

    // Jalankan purge dengan retention days dari config.
    match lifecycle::clean_trash(&state, state.config.trash_retention_days).await {
        Ok(deleted) => {
            // Sekalian bersihkan potongan upload yatim (`.part` milik
            // client yang putus di tengah) yang lebih tua dari 24 jam.
            let chunks_cleaned = cleanup_old_chunks(&state.config.upload_dir.join(".chunks"));
            Ok(Json(json!({
                "success": true,
                "data": { "deleted": deleted, "chunksCleaned": chunks_cleaned }
            })))
        }
        Err(e) => {
            tracing::error!("[cron/trash] failed to clean trash: {}", e);
            Err(ApiError::Internal("Internal server error".into()))
        }
    }
}

/// Umur maksimum file `.part` sebelum dianggap yatim (24 jam) — upload
/// yang disambung ulang selalu menulis chunk baru sehingga file lama
/// tidak mungkin masih dibutuhkan.
const CHUNK_MAX_AGE: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);

/// Hapus file `.chunks/*.part` yang lebih tua dari [`CHUNK_MAX_AGE`].
/// Best-effort: error baca direktori/file hanya dicatat — cron trash
/// tidak boleh gagal hanya karena satu file potongan bermasalah.
/// Mengembalikan jumlah file yang terhapus.
pub(crate) fn cleanup_old_chunks(dir: &std::path::Path) -> usize {
    let now = std::time::SystemTime::now();
    let mut removed = 0usize;
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("part") {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let Ok(modified) = meta.modified() else {
            continue;
        };
        let old = now
            .duration_since(modified)
            .map(|age| age > CHUNK_MAX_AGE)
            .unwrap_or(false);
        if old && std::fs::remove_file(&path).is_ok() {
            removed += 1;
        }
    }
    if removed > 0 {
        tracing::info!("[cron/trash] chunks yatim dibersihkan: {removed}");
    }
    removed
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime};

    #[test]
    fn cleanup_removes_only_old_part_files() {
        let dir =
            std::env::temp_dir().join(format!("ravaa-cron-chunks-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");
        let old = dir.join("old.part");
        let fresh = dir.join("fresh.part");
        let other = dir.join("keep.txt");
        for p in [&old, &fresh, &other] {
            std::fs::write(p, b"x").expect("tulis");
        }
        let f = std::fs::OpenOptions::new()
            .write(true)
            .open(&old)
            .expect("buka old");
        f.set_modified(SystemTime::now() - Duration::from_secs(25 * 60 * 60))
            .expect("set mtime");
        drop(f);

        assert_eq!(cleanup_old_chunks(&dir), 1);
        assert!(!old.exists(), "file .part lama terhapus");
        assert!(fresh.exists(), "file .part baru dipertahankan");
        assert!(other.exists(), "file non-.part tidak disentuh");

        // Direktori tidak ada → 0, bukan error.
        assert_eq!(cleanup_old_chunks(&dir.join("tidak-ada")), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
