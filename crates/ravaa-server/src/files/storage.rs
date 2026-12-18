//! Layout disk & kuota — mirror `lib/storage.ts` + `lib/storage-locations.ts`.
//!
//! - `filePath` di DB = path **relatif** terhadap root lokasi
//!   (`<ownerId>/<folderId…>/<ms>_<nama-disanitasi>`).
//! - Folder pada path = **id folder** (bukan nama).
//! - `updateUserStorage` lama adalah no-op ("SHELL no user update") →
//!   di sini kita hanya menyediakan `calculate_user_storage` untuk statistik.

use std::path::{Path, PathBuf};

use sqlx::Row;

use crate::state::AppState;

pub const DEFAULT_LOCATION_ID: &str = "default";

/// `resolveRoot(locationId)` — `None`/`"default"` → UPLOAD_DIR tanpa baca DB;
/// id lain wajib terdaftar & enabled, selain itu melempar error persis kode lama.
pub async fn resolve_root(state: &AppState, location_id: Option<&str>) -> Result<PathBuf, String> {
    match location_id {
        None | Some(DEFAULT_LOCATION_ID) => Ok(state.config.upload_dir.clone()),
        Some(id) => {
            let cfg = storage_locations_config(state).await?;
            cfg.into_iter()
                .find(|l| l.id == id && l.enabled)
                .map(|l| PathBuf::from(l.path))
                .ok_or_else(|| format!("Storage location \"{id}\" is not registered"))
        }
    }
}

/// `resolveFullPath(locationId, rel)` — join relatif ke root.
pub async fn resolve_full_path(
    state: &AppState,
    location_id: Option<&str>,
    rel: &str,
) -> Result<PathBuf, String> {
    Ok(resolve_root(state, location_id).await?.join(rel))
}

#[derive(Debug, Clone)]
pub struct StorageLocation {
    pub id: String,
    pub path: String,
    pub enabled: bool,
}

/// `getStorageLocationsConfig()` — parse `AppSettings.storage_locations`;
/// rusak/kosong → `[]` (identik: JSON.parse gagal → []).
pub async fn storage_locations_config(state: &AppState) -> Result<Vec<StorageLocation>, String> {
    let row = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"value\" FROM \"AppSettings\" WHERE \"key\" = 'storage_locations'"
    } else {
        "SELECT value FROM AppSettings WHERE \"key\" = 'storage_locations'"
    })
    .fetch_optional(&state.db)
    .await
    .map_err(|e| format!("settings read: {e}"))?;
    let Some(row) = row else {
        return Ok(Vec::new());
    };
    let value: Option<String> = row.get("value");
    let Some(value) = value.filter(|v| !v.is_empty()) else {
        return Ok(Vec::new());
    };
    let parsed: serde_json::Value = serde_json::from_str(&value).unwrap_or(serde_json::Value::Null);
    let Some(arr) = parsed.as_array() else {
        return Ok(Vec::new());
    };
    Ok(arr
        .iter()
        .filter(|e| e.is_object())
        .filter_map(|e| {
            let path = e.get("path")?.as_str()?.to_string();
            Some(StorageLocation {
                id: e.get("id")?.as_str()?.to_string(),
                path,
                enabled: e.get("enabled").and_then(|v| v.as_bool()).unwrap_or(false),
            })
        })
        .collect())
}

/// `isDefaultStorageEnabled()` — hanya nilai eksplisit `"0"` yang mematikan.
pub async fn default_storage_enabled(state: &AppState) -> bool {
    match sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"value\" FROM \"AppSettings\" WHERE \"key\" = 'default_storage_enabled'"
    } else {
        "SELECT value FROM AppSettings WHERE \"key\" = 'default_storage_enabled'"
    })
    .fetch_optional(&state.db)
    .await
    {
        Ok(Some(r)) => r.get::<Option<String>, _>("value").as_deref() != Some("0"),
        _ => true,
    }
}

pub fn mkdir_0700(dir: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .mode(0o700)
            .recursive(true)
            .create(dir)
            .map_err(|e| format!("mkdir {}: {e}", dir.display()))
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir_all(dir).map_err(|e| format!("mkdir {}: {e}", dir.display()))
    }
}

/// `getUserDir(owner, loc)` → `<root>/<ownerId>` (mkdir 0700).
pub async fn get_user_dir(
    state: &AppState,
    owner: &str,
    location_id: Option<&str>,
) -> Result<PathBuf, String> {
    let root = resolve_root(state, location_id).await?;
    let dir = root.join(owner);
    mkdir_0700(&dir)?;
    Ok(dir)
}

/// `getFolderDir(owner, folderId, loc)` — rekursif ke akar; folder milik orang
/// lain / tak ada → error `"Folder not found or access denied"` (identik lama).
/// Hasil: `<root>/<ownerId>/<idFolder>/<idParent…>`.
pub async fn get_folder_dir(
    state: &AppState,
    owner: &str,
    folder_id: Option<&str>,
    location_id: Option<&str>,
) -> Result<PathBuf, String> {
    let Some(folder_id) = folder_id else {
        return get_user_dir(state, owner, location_id).await;
    };
    let row = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"parentId\", \"ownerId\" FROM \"Folder\" WHERE \"id\" = $1"
    } else {
        "SELECT parentId, ownerId FROM Folder WHERE id = ?"
    })
    .bind(folder_id)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| format!("folder lookup: {e}"))?;
    let Some(row) = row else {
        return Err("Folder not found or access denied".into());
    };
    if row.get::<String, _>("ownerId") != owner {
        return Err("Folder not found or access denied".into());
    }
    let parent: Option<String> = row.get("parentId");
    let parent_dir = Box::pin(get_folder_dir(state, owner, parent.as_deref(), location_id)).await?;
    let dir = parent_dir.join(folder_id);
    mkdir_0700(&dir)?;
    Ok(dir)
}

/// Sanitasi nama file tersimpan: `[^a-zA-Z0-9._-]` → `_`.
pub fn sanitize_stored_name(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Nama unik di disk: `<ms>_<sanitasi>` (Date.now() lama).
pub fn stored_file_name(name: &str) -> String {
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    format!("{ms}_{}", sanitize_stored_name(name))
}

/// `moveFileBytes(fromPath, toPath, fromLoc, toLoc)` — mkdir parent
/// (recursive), `rename`, gagal → `copyFile` + `unlink` (identik
/// `lib/storage.ts`; semua error diteruskan → 500 ala JS throw).
pub async fn move_file_bytes(
    state: &AppState,
    from_rel: &str,
    to_rel: &str,
    from_loc: Option<&str>,
    to_loc: Option<&str>,
) -> Result<(), String> {
    let from = resolve_full_path(state, from_loc, from_rel).await?;
    let to = resolve_full_path(state, to_loc, to_rel).await?;
    if let Some(parent) = to.parent() {
        mkdir_0700(parent)?;
    }
    match tokio::fs::rename(&from, &to).await {
        Ok(()) => Ok(()),
        Err(_) => {
            tokio::fs::copy(&from, &to)
                .await
                .map_err(|e| format!("copy: {e}"))?;
            tokio::fs::remove_file(&from)
                .await
                .map_err(|e| format!("unlink: {e}"))?;
            Ok(())
        }
    }
}

/// `generateStoredPath(owner, folderId, fileName, loc)` — path relatif root
/// (membuat direktori 0700; murni perhitungan, tidak menulis file).
pub async fn generate_stored_path(
    state: &AppState,
    owner: &str,
    folder_id: Option<&str>,
    file_name: &str,
    location_id: Option<&str>,
) -> Result<String, String> {
    let root = resolve_root(state, location_id).await?;
    let user_dir = get_folder_dir(state, owner, folder_id, location_id).await?;
    let full = user_dir.join(stored_file_name(file_name));
    let rel = full
        .strip_prefix(&root)
        .map_err(|e| format!("strip prefix: {e}"))?;
    Ok(rel.to_string_lossy().replace('\\', "/"))
}

/// `deleteFile(filePath, loc)` — unlink; semua error ditelan.
pub async fn delete_file_bytes(state: &AppState, rel: &str, location_id: Option<&str>) {
    let full = match resolve_full_path(state, location_id, rel).await {
        Ok(p) => p,
        Err(_) => return,
    };
    let _ = tokio::fs::remove_file(full).await;
}

/// `writeFileContent` — tulis atomik: file sementara lalu rename (0600).
pub async fn write_file_atomic(full: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = full.with_extension("ravaa-up");
    #[cfg(unix)]
    {
        let mut opts = tokio::fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true).mode(0o600);
        let mut f = opts
            .open(&tmp)
            .await
            .map_err(|e| format!("open tmp: {e}"))?;
        tokio::io::AsyncWriteExt::write_all(&mut f, bytes)
            .await
            .map_err(|e| format!("write tmp: {e}"))?;
        // Flush sebelum drop/rename — tulisan `tokio::fs::File` buffered di
        // memori; tanpa ini pembaca segera (uji content, download) bisa
        // melihat file lama/parsial.
        tokio::io::AsyncWriteExt::flush(&mut f)
            .await
            .map_err(|e| format!("flush tmp: {e}"))?;
        drop(f);
    }
    #[cfg(not(unix))]
    {
        tokio::fs::write(&tmp, bytes)
            .await
            .map_err(|e| format!("write tmp: {e}"))?;
    }
    tokio::fs::rename(&tmp, full)
        .await
        .map_err(|e| format!("rename: {e}"))
}

/// `statDisk(root)` — total/used/free/percent (Linux: statfs).
pub struct DiskStats {
    pub total: u64,
    pub used: u64,
    pub free: u64,
    pub percent_used: f64,
}

pub fn stat_disk(root: &Path) -> Option<DiskStats> {
    #[cfg(unix)]
    {
        use std::ffi::CString;
        let c = CString::new(root.to_string_lossy().as_bytes()).ok()?;
        unsafe {
            let mut s: libc::statfs = std::mem::zeroed();
            if libc::statfs(c.as_ptr(), &mut s) != 0 {
                return None;
            }
            let bsize = s.f_bsize as u64;
            let total = s.f_blocks as u64 * bsize;
            let free = s.f_bavail as u64 * bsize;
            let used = total.saturating_sub(s.f_bfree as u64 * bsize);
            Some(DiskStats {
                total,
                used,
                free,
                percent_used: if total > 0 {
                    used as f64 / total as f64 * 100.0
                } else {
                    0.0
                },
            })
        }
    }
    #[cfg(not(unix))]
    {
        let _ = root;
        None
    }
}

/// `getBestStorageLocation()` — kandidat: default (bila enabled) dulu, lalu
/// lokasi enabled sesuai urutan config; pilih `free` terbesar (strict `>`),
/// lewati yang gagal stat; kosong → default. Kembali `(locationId, root)`.
pub async fn get_best_storage_location(state: &AppState) -> (Option<String>, PathBuf) {
    let mut candidates: Vec<(Option<String>, PathBuf)> = Vec::new();
    if default_storage_enabled(state).await {
        candidates.push((None, state.config.upload_dir.clone()));
    }
    if let Ok(cfg) = storage_locations_config(state).await {
        for l in cfg.into_iter().filter(|l| l.enabled) {
            candidates.push((Some(l.id), PathBuf::from(l.path)));
        }
    }
    if candidates.is_empty() {
        candidates.push((None, state.config.upload_dir.clone()));
    }

    let mut best_idx = 0usize;
    let mut best_free: i64 = -1;
    for (i, (_, root)) in candidates.iter().enumerate() {
        let Some(stats) = stat_disk(root) else {
            continue;
        };
        if stats.free as i64 > best_free {
            best_free = stats.free as i64;
            best_idx = i;
        }
    }
    candidates.swap_remove(best_idx)
}

/// `calculateUserStorage(userId)` — Σ fileSize file non-trashed
/// + Σ fileSize versi dari file non-trashed (BigInt → i64).
pub async fn calculate_user_storage(state: &AppState, user_id: &str) -> Result<i64, sqlx::Error> {
    let row = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \
           COALESCE((SELECT SUM(\"fileSize\") FROM \"File\" WHERE \"ownerId\" = $1 AND \"isTrashed\" = false), 0) + \
           COALESCE((SELECT SUM(v.\"fileSize\") FROM \"FileVersion\" v \
             INNER JOIN \"File\" f ON f.\"id\" = v.\"fileId\" \
             WHERE f.\"ownerId\" = $2 AND f.\"isTrashed\" = false), 0) AS total"
    } else {
        "SELECT \
           COALESCE((SELECT SUM(fileSize) FROM File WHERE ownerId = ? AND isTrashed = 0), 0) + \
           COALESCE((SELECT SUM(v.fileSize) FROM FileVersion v \
             INNER JOIN File f ON f.id = v.fileId \
             WHERE f.ownerId = ? AND f.isTrashed = 0), 0) AS total"
    })
    .bind(user_id)
    .bind(user_id)
    .fetch_one(&state.db)
    .await?;
    Ok(row.get::<i64, _>("total"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_name_sanitizes_like_js_regex() {
        // JS: name.replace(/[^a-zA-Z0-9._-]/g, "_")
        assert_eq!(
            sanitize_stored_name("laporan final (1).pdf"),
            "laporan_final__1_.pdf"
        );
        assert_eq!(sanitize_stored_name("café.txt"), "caf_.txt");
        assert_eq!(sanitize_stored_name("a-b_c.d"), "a-b_c.d");
        let n = stored_file_name("x.txt");
        assert!(n.ends_with("_x.txt"), "{n}");
        assert!(n[..n.len() - 6].chars().all(|c| c.is_ascii_digit()), "{n}");
    }
}
