//! `app/api/admin/stats/route.ts` — ringkasan sistem untuk dashboard.
//!
//! Quirk:
//! - gate 403 `"Forbidden"`; try/catch → 500 `"Internal server error"`;
//! - `totalStorage`/`totalSystemStorage`/`totalStorageUsed` dihitung live
//!   (kolom `User.storageUsed` stale — komentar di route lama), semua
//!   **number** (bukan string BigInt) — `Number(sum BigInt)`;
//! - `versionSum` = Σ versi file **non-trashed** (join ke File);
//! - `dbStatus` = probe `SELECT 1` ("ok"/"error");
//! - `hostStorage` = statfs `UPLOAD_DIR` dengan rumus **bfree**
//!   (`free = bfree * bsize`, `used = total - free`) — beda dengan
//!   `statDisk` locations (bavail); gagal stat → `null`;
//! - `uptimeSeconds` = lama proses server (detik, floor).

use axum::extract::{Extension, State};
use axum::Json;
use serde_json::{json, Value};
use sqlx::Row;
use std::sync::OnceLock;
use std::time::Instant;

use crate::admin::require_forbidden;
use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

/// Waktu mulai proses (untuk `uptimeSeconds` ala `process.uptime()`).
fn start_instant() -> &'static Instant {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now)
}

/// `GET /api/admin/stats`.
pub async fn get(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> ApiResult<Json<Value>> {
    require_forbidden(&user)?;

    let total_users: i64 = count(&state, "SELECT COUNT(*) FROM User").await?;
    let active_users: i64 = count(&state, "SELECT COUNT(*) FROM User WHERE isActive = 1").await?;
    let total_files: i64 = count(&state, "SELECT COUNT(*) FROM File WHERE isTrashed = 0").await?;
    let total_folders: i64 =
        count(&state, "SELECT COUNT(*) FROM Folder WHERE isTrashed = 0").await?;
    let total_shares: i64 =
        count(&state, "SELECT COUNT(*) FROM Share WHERE revokedAt IS NULL").await?;

    // Σ storageLimit semua user (Number(BigInt) → f64, lalu dijumlah).
    let limit_rows = sqlx::query("SELECT storageLimit FROM User")
        .fetch_all(&state.db)
        .await
        .map_err(|e| {
            tracing::error!(error = %e, "admin stats: limits");
            ApiError::internal_leaky("Internal server error")
        })?;
    let mut total_system_storage: i64 = 0;
    for r in &limit_rows {
        total_system_storage = total_system_storage.wrapping_add(r.get::<i64, _>("storageLimit"));
    }

    let file_sum: i64 = sum(
        &state,
        "SELECT COALESCE(SUM(fileSize), 0) FROM File WHERE isTrashed = 0",
    )
    .await?;
    let version_sum: i64 = sum(
        &state,
        "SELECT COALESCE(SUM(v.fileSize), 0) FROM FileVersion v \
         INNER JOIN File f ON f.id = v.fileId WHERE f.isTrashed = 0",
    )
    .await?;
    let total_storage_used = file_sum + version_sum;

    // Probe DB — ala `try { SELECT 1 } catch → "error"`.
    let db_status = match sqlx::query("SELECT 1").fetch_one(&state.db).await {
        Ok(_) => "ok",
        Err(e) => {
            tracing::error!(error = %e, "admin stats: db probe");
            "error"
        }
    };

    let host_storage = statfs_bfree(&state.config.upload_dir);

    let uptime = start_instant().elapsed().as_secs() as i64;

    Ok(Json(json!({
        "success": true,
        "data": {
            "stats": {
                "totalUsers": total_users,
                "activeUsers": active_users,
                "totalFiles": total_files,
                "totalFolders": total_folders,
                "totalStorage": total_system_storage,
                "totalSystemStorage": total_system_storage,
                "totalStorageUsed": total_storage_used,
                "totalShares": total_shares,
                "uptimeSeconds": uptime,
                "dbStatus": db_status,
                "hostStorage": host_storage,
            }
        }
    })))
}

async fn count(state: &AppState, sql: &str) -> ApiResult<i64> {
    sqlx::query(sql)
        .fetch_one(&state.db)
        .await
        .map(|r| r.get::<i64, _>(0))
        .map_err(|e| {
            tracing::error!(error = %e, "admin stats: count");
            ApiError::internal_leaky("Internal server error")
        })
}

async fn sum(state: &AppState, sql: &str) -> ApiResult<i64> {
    sqlx::query(sql)
        .fetch_one(&state.db)
        .await
        .map(|r| r.get::<i64, _>(0))
        .map_err(|e| {
            tracing::error!(error = %e, "admin stats: sum");
            ApiError::internal_leaky("Internal server error")
        })
}

/// statfs ala route lama: `free = bfree * bsize`, `used = total - free`.
/// (Bedanya dengan `storage::stat_disk` yang memakai `bavail` — sengaja
/// dipertahankan, dua rumus memang berbeda di dua route lama.)
fn statfs_bfree(path: &std::path::Path) -> Value {
    #[cfg(unix)]
    {
        use std::ffi::CString;
        let Ok(c) = CString::new(path.to_string_lossy().as_bytes()) else {
            return Value::Null;
        };
        unsafe {
            let mut s: libc::statfs = std::mem::zeroed();
            if libc::statfs(c.as_ptr(), &mut s) != 0 {
                return Value::Null;
            }
            let bsize = s.f_bsize as u64;
            let total = s.f_blocks as u64 * bsize;
            let free = s.f_bfree as u64 * bsize;
            let used = total.saturating_sub(free);
            json!({
                "total": total,
                "used": used,
                "free": free,
                "percentUsed": if total > 0 {
                    used as f64 / total as f64 * 100.0
                } else {
                    0.0
                },
                "mountPath": path.display().to_string(),
            })
        }
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Value::Null
    }
}
