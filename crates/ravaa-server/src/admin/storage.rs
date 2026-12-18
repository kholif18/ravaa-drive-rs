//! `app/api/admin/storage-locations/route.ts` + `move/route.ts` + helper
//! `lib/storage-locations.ts` dan `lib/migrate-location.ts`.
//!
//! Quirk:
//! - semua route gate **401** `"Unauthorized"`;
//! - GET → `{locations, mounts}` tanpa wrapper; lokasi **default dulu**;
//!   `fileCount` = jumlah SEMUA file (termasuk trashed, groupBy
//!   `storageLocation`); `free` pakai **bavail**, `used = (blocks-bfree)`;
//!   `mounts` dari `/proc/mounts` (fs nyata + mount user), `"/"` disembunyikan
//!   bila sudah dipakai lokasi, urut `"/"` dulu lalu alfabet;
//! - POST body `.catch(→null)`; `path` wajib string non-kosong → 400
//!   `"Path is required"`; validasi: absolut, direktori, writable, bukan
//!   default, belum terdaftar — error → **400 pesan** (bukan 500);
//!   id = `loc_` + base36(ms) + 6 char acak;
//! - DELETE: `id` wajib → 400 `"id is required"`; `"default"` → 400
//!   `"The default location cannot be removed"`; belum terdaftar →
//!   400 `"Location not found"`; masih ada file/versi → 400
//!   `"Cannot remove — {f} file(s) and {v} version(s) still stored there"`;
//! - PATCH: `defaultEnabled` wajib boolean → 400
//!   `"defaultEnabled must be a boolean"`;
//! - move: `fromId`/`toId` wajib → 400 `"fromId and toId are required"`;
//!   sumber `"default"` → 400; sama → 400; tak terdaftar → 400 pesan;
//!   tak ada file → 400 `"There are no files on this location to move"`;
//!   selama pindah, lokasi sumber dimatikan lalu dikembalikan (`finally`);
//!   copy diverifikasi ukurannya; baris DB diperbarui lalu bytes sumber
//!   dihapus; respons `{fromId,toId,movedFiles,movedVersions}`.

use axum::extract::{Extension, State};
use axum::Json;
use serde_json::{json, Value};
use sqlx::Row;
use std::path::{Path, PathBuf};

use crate::admin::require_unauthorized;
use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::files::storage;
use crate::state::AppState;

/// Daftar fs "nyata" — mirror `isRealFs`.
const REAL_FS: [&str; 13] = [
    "ext2", "ext3", "ext4", "btrfs", "xfs", "f2fs", "ntfs", "ntfs3", "exfat", "vfat", "fuseblk",
    "zfs", "hfsplus",
];

// ── GET /api/admin/storage-locations ────────────────────────────────────

#[utoipa::path(
    get,
    path = "/api/admin/storage-locations",
    tag = "admin",
    security(("ravaa_session" = [])),
    responses(
        (status = 200, description = "Berhasil", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
        (status = 403, description = "Ditolak: bukan pemilik/admin", body = Value),
    )
)]
pub async fn list(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> ApiResult<Json<Value>> {
    require_unauthorized(&user)?;
    let locations = detailed_locations(&state).await?;
    let mounts = scan_mounts(&state).await?;
    Ok(Json(
        json!({ "success": true, "data": { "locations": locations, "mounts": mounts } }),
    ))
}

/// `POST /api/admin/storage-locations`.
#[utoipa::path(
    post,
    path = "/api/admin/storage-locations",
    tag = "admin",
    security(("ravaa_session" = [])),
    request_body = Value,
    responses(
        (status = 200, description = "Berhasil", body = Value),
        (status = 400, description = "Permintaan tidak valid", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
        (status = 403, description = "Ditolak: bukan pemilik/admin", body = Value),
    )
)]
pub async fn create(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Json(body): Json<Value>,
) -> ApiResult<Json<Value>> {
    require_unauthorized(&user)?;
    let raw_path = body
        .get("path")
        .and_then(|p| p.as_str())
        .map(str::trim)
        .unwrap_or("");
    if raw_path.is_empty() {
        return Err(ApiError::bad_request("Path is required"));
    }
    let location = add_location(&state, raw_path)
        .await
        .map_err(ApiError::bad_request)?;
    Ok(Json(
        json!({ "success": true, "data": { "location": location } }),
    ))
}

/// `DELETE /api/admin/storage-locations`.
#[utoipa::path(
    delete,
    path = "/api/admin/storage-locations",
    tag = "admin",
    security(("ravaa_session" = [])),
    request_body = Value,
    responses(
        (status = 200, description = "Berhasil", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
        (status = 403, description = "Ditolak: bukan pemilik/admin", body = Value),
        (status = 404, description = "Tidak ditemukan", body = Value),
    )
)]
pub async fn remove(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Json(body): Json<Value>,
) -> ApiResult<Json<Value>> {
    require_unauthorized(&user)?;
    let id = body.get("id").and_then(|v| v.as_str()).unwrap_or("");
    if id.is_empty() {
        return Err(ApiError::bad_request("id is required"));
    }
    remove_location(&state, id)
        .await
        .map_err(ApiError::bad_request)?;
    Ok(Json(
        json!({ "success": true, "data": { "removed": true } }),
    ))
}

/// `PATCH /api/admin/storage-locations` — toggle lokasi default.
#[utoipa::path(
    patch,
    path = "/api/admin/storage-locations",
    tag = "admin",
    security(("ravaa_session" = [])),
    request_body = Value,
    responses(
        (status = 200, description = "Berhasil", body = Value),
        (status = 400, description = "Permintaan tidak valid", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
        (status = 403, description = "Ditolak: bukan pemilik/admin", body = Value),
        (status = 404, description = "Tidak ditemukan", body = Value),
    )
)]
pub async fn patch(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Json(body): Json<Value>,
) -> ApiResult<Json<Value>> {
    require_unauthorized(&user)?;
    let enabled = body.get("defaultEnabled").and_then(|v| v.as_bool());
    let Some(enabled) = enabled else {
        return Err(ApiError::bad_request("defaultEnabled must be a boolean"));
    };
    let value = if enabled { "1" } else { "0" };
    sqlx::query(if cfg!(feature = "postgres") {
        "INSERT INTO \"AppSettings\" (\"id\", \"key\", \"value\", \"updatedAt\") VALUES ($1, 'default_storage_enabled', $2, $3::timestamptz) \
         ON CONFLICT(\"key\") DO UPDATE SET \"value\" = EXCLUDED.\"value\", \"updatedAt\" = EXCLUDED.\"updatedAt\""
    } else {
        "INSERT INTO AppSettings (id, key, value, updatedAt) VALUES (?, 'default_storage_enabled', ?, ?) \
         ON CONFLICT(\"key\") DO UPDATE SET value = excluded.value, updatedAt = excluded.updatedAt"
    })
    .bind(crate::util::new_id())
    .bind(value)
    .bind(crate::db::prisma_now())
    .execute(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "admin default storage toggle");
        ApiError::bad_request("Failed to update default storage")
    })?;
    Ok(Json(
        json!({ "success": true, "data": { "defaultEnabled": enabled } }),
    ))
}

/// `POST /api/admin/storage-locations/move`.
#[utoipa::path(
    post,
    path = "/api/admin/storage-locations/move",
    tag = "admin",
    security(("ravaa_session" = [])),
    request_body = Value,
    responses(
        (status = 200, description = "Berhasil", body = Value),
        (status = 400, description = "Permintaan tidak valid", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
        (status = 403, description = "Ditolak: bukan pemilik/admin", body = Value),
    )
)]
pub async fn move_loc(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Json(body): Json<Value>,
) -> ApiResult<Json<Value>> {
    require_unauthorized(&user)?;
    let get_str = |k: &str| -> String {
        body.get(k)
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string()
    };
    let from_id = get_str("fromId");
    let to_id = get_str("toId");
    if from_id.is_empty() || to_id.is_empty() {
        return Err(ApiError::bad_request("fromId and toId are required"));
    }
    let result = migrate_location(&state, &from_id, &to_id)
        .await
        .map_err(ApiError::bad_request)?;
    Ok(Json(json!({ "success": true, "data": result })))
}

// ── getStorageLocationsDetailed ─────────────────────────────────────────

async fn detailed_locations(state: &AppState) -> ApiResult<Vec<Value>> {
    let config = storage::storage_locations_config(state)
        .await
        .map_err(|e| {
            tracing::error!(error = %e, "admin locations: config");
            ApiError::internal_leaky("Internal server error")
        })?;
    let default_enabled = storage::default_storage_enabled(state).await;

    // default dulu, lalu config yang enabled (urutan lama).
    let mut entries: Vec<(String, PathBuf, bool, bool)> = Vec::new();
    entries.push((
        "default".to_string(),
        state.config.upload_dir.clone(),
        true,
        default_enabled,
    ));
    for l in config.iter().filter(|l| l.enabled) {
        entries.push((l.id.clone(), PathBuf::from(&l.path), false, true));
    }

    // groupBy storageLocation — semua file, termasuk trashed.
    let grouped = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"storageLocation\", COUNT(*) AS n FROM \"File\" GROUP BY \"storageLocation\""
    } else {
        "SELECT storageLocation, COUNT(*) AS n FROM File GROUP BY storageLocation"
    })
    .fetch_all(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "admin locations: groupBy");
        ApiError::internal_leaky("Internal server error")
    })?;
    let count_for = |id: Option<&str>| -> i64 {
        for r in &grouped {
            let loc: Option<String> = r.get("storageLocation");
            if loc.as_deref() == id {
                return r.get::<i64, _>("n");
            }
        }
        0
    };

    let mut out = Vec::with_capacity(entries.len());
    for (id, path, is_default, enabled) in entries {
        let stats = storage::stat_disk(&path);
        let exists = stats.is_some();
        let writable = is_writable(&path);
        let file_count = count_for(if id == "default" {
            None
        } else {
            Some(id.as_str())
        });
        let (total, used, free, percent) = match &stats {
            Some(s) => (s.total, s.used, s.free, s.percent_used),
            None => (0, 0, 0, 0.0),
        };
        out.push(json!({
            "id": id,
            "path": path.display().to_string(),
            "enabled": enabled,
            "isDefault": is_default,
            "writable": writable,
            "exists": exists,
            "fileCount": file_count,
            "total": total,
            "used": used,
            "free": free,
            "percentUsed": percent,
        }));
    }
    Ok(out)
}

fn is_writable(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::ffi::CString;
        let Ok(c) = CString::new(path.to_string_lossy().as_bytes()) else {
            return false;
        };
        // `fs.access(dir, W_OK)` — akses(2) dengan UID nyata.
        unsafe { libc::access(c.as_ptr(), libc::W_OK) == 0 }
    }
    #[cfg(not(unix))]
    {
        path.exists()
    }
}

// ── scanMountPoints ─────────────────────────────────────────────────────

async fn scan_mounts(state: &AppState) -> ApiResult<Vec<Value>> {
    let content = match std::fs::read_to_string("/proc/mounts") {
        Ok(c) => c,
        Err(_) => return Ok(Vec::new()),
    };
    let roots: Vec<String> = detailed_locations(state)
        .await?
        .iter()
        .filter_map(|l| l.get("path").and_then(|p| p.as_str()).map(str::to_string))
        .collect();

    let mut mounts: Vec<Value> = Vec::new();
    for line in content.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 3 {
            continue;
        }
        let (device, mount_point, fs_type) = (parts[0], parts[1], parts[2]);
        if !REAL_FS.contains(&fs_type) || !is_user_mount(mount_point) {
            continue;
        }
        let sep = std::path::MAIN_SEPARATOR.to_string();
        let is_used = roots
            .iter()
            .any(|r| r == mount_point || r.starts_with(&format!("{mount_point}{sep}")));
        if mount_point == "/" && is_used {
            continue;
        }
        let stats = storage::stat_disk(Path::new(mount_point));
        mounts.push(json!({
            "mountPoint": mount_point,
            "fsType": fs_type,
            "device": device,
            "writable": is_writable(Path::new(mount_point)),
            "isUsed": is_used,
            "stats": match stats {
                Some(s) => json!({
                    "total": s.total,
                    "used": s.used,
                    "free": s.free,
                    "percentUsed": s.percent_used,
                }),
                None => Value::Null,
            },
        }));
    }

    // Urut: "/" dulu, lalu alfabet (localeCompare ≈ byte order utk path).
    mounts.sort_by(|a, b| {
        let ma = a["mountPoint"].as_str().unwrap_or("");
        let mb = b["mountPoint"].as_str().unwrap_or("");
        match (ma == "/", mb == "/") {
            (true, false) => std::cmp::Ordering::Less,
            (false, true) => std::cmp::Ordering::Greater,
            _ => ma.cmp(mb),
        }
    });
    Ok(mounts)
}

fn is_user_mount(mount_point: &str) -> bool {
    mount_point == "/"
        || mount_point.starts_with("/mnt")
        || mount_point.starts_with("/media")
        || mount_point.starts_with("/run/media")
        || mount_point.starts_with("/srv")
        || mount_point.starts_with("/data")
        || mount_point.starts_with("/home")
}

// ── addStorageLocation ──────────────────────────────────────────────────

async fn add_location(state: &AppState, raw_path: &str) -> Result<Value, String> {
    let target = resolve_cwd(raw_path.trim());

    // `path.isAbsolute` — resolve() sudah absolut kecuali path kosong
    // (sudah diguard di route).
    if !target.is_absolute() {
        return Err("Path must be absolute".into());
    }
    let meta = std::fs::metadata(&target).map_err(|_| "Path is not a directory")?;
    if !meta.is_dir() {
        return Err("Path is not a directory".into());
    }
    if !is_writable(&target) {
        return Err("Directory is not writable by the app".into());
    }

    // Tidak boleh sama dengan default / sudah terdaftar.
    let default_resolved = resolve_cwd(&state.config.upload_dir);
    if default_resolved == target {
        return Err("That is the default storage location".into());
    }
    let existing = storage::storage_locations_config(state)
        .await
        .map_err(|e| format!("settings read: {e}"))?;
    if existing.iter().any(|l| resolve_cwd(&l.path) == target) {
        return Err("That location is already registered".into());
    }

    let location = json!({
        "id": loc_id(),
        "path": target.display().to_string(),
        "enabled": true,
    });

    // Simpan: config lama + lokasi baru (upsert AppSettings).
    let mut arr: Vec<Value> = existing
        .iter()
        .map(|l| json!({ "id": l.id, "path": l.path, "enabled": l.enabled }))
        .collect();
    arr.push(location.clone());
    upsert_config(state, &Value::Array(arr)).await?;
    Ok(location)
}

/// `path.resolve(x)` — absolut relatif ke cwd, normalisasi `..`/`.`.
fn resolve_cwd<P: AsRef<Path>>(p: P) -> PathBuf {
    let base = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"));
    let p = p.as_ref();
    let joined = if p.is_absolute() {
        p.to_path_buf()
    } else {
        base.join(p)
    };
    normalize(&joined)
}

fn normalize(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            std::path::Component::ParentDir => {
                out.pop();
            }
            std::path::Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    if out.as_os_str().is_empty() {
        PathBuf::from("/")
    } else {
        out
    }
}

/// `Date.now().toString(36)` + `Math.random().toString(36).slice(2, 8)`.
fn loc_id() -> String {
    use rand::Rng;
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_millis();
    let mut rng = rand::rng();
    const ALPH: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let rand6: String = (0..6)
        .map(|_| ALPH[(rng.random_range(0..36)) as usize] as char)
        .collect();
    format!("loc_{}{}", base36(ms), rand6)
}

fn base36(mut n: u128) -> String {
    const ALPH: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    if n == 0 {
        return "0".into();
    }
    let mut out = String::new();
    while n > 0 {
        out.insert(0, ALPH[(n % 36) as usize] as char);
        n /= 36;
    }
    out
}

async fn upsert_config(state: &AppState, value: &Value) -> Result<(), String> {
    let s = serde_json::to_string(value).map_err(|e| e.to_string())?;
    sqlx::query(if cfg!(feature = "postgres") {
        "INSERT INTO \"AppSettings\" (\"id\", \"key\", \"value\", \"updatedAt\") VALUES ($1, 'storage_locations', $2, $3::timestamptz) \
         ON CONFLICT(\"key\") DO UPDATE SET \"value\" = EXCLUDED.\"value\", \"updatedAt\" = EXCLUDED.\"updatedAt\""
    } else {
        "INSERT INTO AppSettings (id, key, value, updatedAt) VALUES (?, 'storage_locations', ?, ?) \
         ON CONFLICT(\"key\") DO UPDATE SET value = excluded.value, updatedAt = excluded.updatedAt"
    })
    .bind(crate::util::new_id())
    .bind(&s)
    .bind(crate::db::prisma_now())
    .execute(&state.db)
    .await
    .map_err(|e| format!("settings write: {e}"))?;
    Ok(())
}

// ── removeStorageLocation ───────────────────────────────────────────────

async fn remove_location(state: &AppState, id: &str) -> Result<(), String> {
    if id == "default" {
        return Err("The default location cannot be removed".into());
    }
    let existing = storage::storage_locations_config(state)
        .await
        .map_err(|e| format!("settings read: {e}"))?;
    if !existing.iter().any(|l| l.id == id) {
        return Err("Location not found".into());
    }

    let files: i64 = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT COUNT(*) FROM \"File\" WHERE \"storageLocation\" = $1"
    } else {
        "SELECT COUNT(*) FROM File WHERE storageLocation = ?"
    })
    .bind(id)
    .fetch_one(&state.db)
    .await
    .map_err(|e| format!("count files: {e}"))?
    .get(0);
    let versions: i64 = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT COUNT(*) FROM \"FileVersion\" WHERE \"storageLocation\" = $1"
    } else {
        "SELECT COUNT(*) FROM FileVersion WHERE storageLocation = ?"
    })
    .bind(id)
    .fetch_one(&state.db)
    .await
    .map_err(|e| format!("count versions: {e}"))?
    .get(0);
    if files > 0 || versions > 0 {
        return Err(format!(
            "Cannot remove — {files} file(s) and {versions} version(s) still stored there"
        ));
    }

    let arr: Vec<Value> = existing
        .iter()
        .filter(|l| l.id != id)
        .map(|l| json!({ "id": l.id, "path": l.path, "enabled": l.enabled }))
        .collect();
    upsert_config(state, &Value::Array(arr)).await
}

// ── migrateLocation ─────────────────────────────────────────────────────

async fn migrate_location(state: &AppState, from_id: &str, to_id: &str) -> Result<Value, String> {
    if from_id == "default" {
        return Err("The default location cannot be the source".into());
    }
    if to_id == from_id {
        return Err("Source and target are the same location".into());
    }

    let config = storage::storage_locations_config(state)
        .await
        .map_err(|e| format!("settings read: {e}"))?;
    let source = config
        .iter()
        .find(|l| l.id == from_id && l.enabled)
        .ok_or_else(|| format!("Source location \"{from_id}\" is not registered or enabled"))?;

    let target_is_default = to_id == "default";
    if !target_is_default && !config.iter().any(|l| l.id == to_id && l.enabled) {
        return Err(format!(
            "Target location \"{to_id}\" is not registered or enabled"
        ));
    }

    let src_root = resolve_cwd(&source.path);
    let dst_root = if target_is_default {
        state.config.upload_dir.clone()
    } else {
        resolve_cwd(
            config
                .iter()
                .find(|l| l.id == to_id)
                .map(|l| l.path.clone())
                .unwrap_or_default(),
        )
    };
    if normalize(&src_root) == normalize(&dst_root) {
        return Err("Source and target are the same directory".into());
    }

    let file_count: i64 = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT COUNT(*) FROM \"File\" WHERE \"storageLocation\" = $1"
    } else {
        "SELECT COUNT(*) FROM File WHERE storageLocation = ?"
    })
    .bind(from_id)
    .fetch_one(&state.db)
    .await
    .map_err(|e| format!("count files: {e}"))?
    .get(0);
    let version_count: i64 = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT COUNT(*) FROM \"FileVersion\" WHERE \"storageLocation\" = $1"
    } else {
        "SELECT COUNT(*) FROM FileVersion WHERE storageLocation = ?"
    })
    .bind(from_id)
    .fetch_one(&state.db)
    .await
    .map_err(|e| format!("count versions: {e}"))?
    .get(0);
    if file_count == 0 && version_count == 0 {
        return Err("There are no files on this location to move".into());
    }

    // Matikan lokasi sumber selama migrasi.
    set_location_enabled(state, from_id, false).await?;

    let new_location: Option<&str> = if target_is_default { None } else { Some(to_id) };

    // `try/finally` — hasil/error apapun, sumber dikembalikan dulu.
    let outcome = run_migrations(state, from_id, new_location, &src_root, &dst_root).await;
    set_location_enabled(state, from_id, source.enabled).await?;
    let (moved_files, moved_versions) = outcome?;

    Ok(json!({
        "fromId": from_id,
        "toId": to_id,
        "movedFiles": moved_files,
        "movedVersions": moved_versions,
    }))
}

async fn run_migrations(
    state: &AppState,
    from_id: &str,
    new_location: Option<&str>,
    src_root: &Path,
    dst_root: &Path,
) -> Result<(i64, i64), String> {
    let files = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"id\", \"filePath\", \"fileSize\" FROM \"File\" WHERE \"storageLocation\" = $1"
    } else {
        "SELECT id, filePath, fileSize FROM File WHERE storageLocation = ?"
    })
    .bind(from_id)
    .fetch_all(&state.db)
    .await
    .map_err(|e| format!("list files: {e}"))?;
    let mut moved_files = 0i64;
    for f in &files {
        let rel: String = f.get("filePath");
        let size: i64 = f.get("fileSize");
        let id: String = f.get("id");
        copy_verified(&rel, size, src_root, dst_root)?;
        sqlx::query(if cfg!(feature = "postgres") {
            "UPDATE \"File\" SET \"storageLocation\" = $1, \"updatedAt\" = $2::timestamptz WHERE \"id\" = $3"
        } else {
            "UPDATE File SET storageLocation = ?, updatedAt = ? WHERE id = ?"
        })
            .bind(new_location)
            .bind(crate::db::prisma_now())
            .bind(&id)
            .execute(&state.db)
            .await
            .map_err(|e| format!("update file: {e}"))?;
        let _ = std::fs::remove_file(src_root.join(&rel));
        moved_files += 1;
    }

    let versions = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"id\", \"filePath\", \"fileSize\" FROM \"FileVersion\" WHERE \"storageLocation\" = $1"
    } else {
        "SELECT id, filePath, fileSize FROM FileVersion WHERE storageLocation = ?"
    })
    .bind(from_id)
            .fetch_all(&state.db)
            .await
            .map_err(|e| format!("list versions: {e}"))?;
    let mut moved_versions = 0i64;
    for v in &versions {
        let rel: String = v.get("filePath");
        let size: i64 = v.get("fileSize");
        let id: String = v.get("id");
        copy_verified(&rel, size, src_root, dst_root)?;
        sqlx::query(if cfg!(feature = "postgres") {
            "UPDATE \"FileVersion\" SET \"storageLocation\" = $1 WHERE \"id\" = $2"
        } else {
            "UPDATE FileVersion SET storageLocation = ? WHERE id = ?"
        })
        .bind(new_location)
        .bind(&id)
        .execute(&state.db)
        .await
        .map_err(|e| format!("update version: {e}"))?;
        let _ = std::fs::remove_file(src_root.join(&rel));
        moved_versions += 1;
    }
    Ok((moved_files, moved_versions))
}

/// `copyVerified` — salin lalu verifikasi ukuran.
fn copy_verified(rel: &str, expected: i64, src_root: &Path, dst_root: &Path) -> Result<(), String> {
    let from = src_root.join(rel);
    let to = dst_root.join(rel);
    let parent = to.parent().ok_or_else(|| format!("mkdir: {rel}"))?;
    storage::mkdir_0700(parent)?;
    std::fs::copy(&from, &to).map_err(|e| format!("copy {}: {e}", from.display()))?;
    let actual = std::fs::metadata(&to)
        .map_err(|e| format!("stat {}: {e}", to.display()))?
        .len() as i64;
    if actual != expected {
        return Err(format!(
            "Size mismatch after copying \"{rel}\" ({actual} != {expected}) — migration aborted"
        ));
    }
    Ok(())
}

async fn set_location_enabled(state: &AppState, id: &str, enabled: bool) -> Result<(), String> {
    let config = storage::storage_locations_config(state)
        .await
        .map_err(|e| format!("settings read: {e}"))?;
    let arr: Vec<Value> = config
        .iter()
        .map(|l| {
            if l.id == id {
                json!({ "id": l.id, "path": l.path, "enabled": enabled })
            } else {
                json!({ "id": l.id, "path": l.path, "enabled": l.enabled })
            }
        })
        .collect();
    upsert_config(state, &Value::Array(arr)).await
}
