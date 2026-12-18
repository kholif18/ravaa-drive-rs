//! Modul admin — mirror `app/api/admin/*` (Next.js lama) + helper
//! `lib/settings.ts`.
//!
//! Dua gaya gate dipertahankan persis seperti route lama:
//! - `require_forbidden` → 403 `{error:"Forbidden"}` (users, tokens, stats);
//! - `require_unauthorized` → **401** `{error:"Unauthorized"}` (settings,
//!   storage-locations, plugins) — memang401 di route lama, bukan 403.

pub mod plugins;
pub mod settings;
pub mod stats;
pub mod storage;
pub mod tokens;
pub mod users;

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use serde_json::{json, Value};
use sqlx::Row;

/// `DEFAULTS` — mirror `lib/settings.ts` (urutan kunci = urutan JSON
/// respons `GET /api/admin/settings`).
pub const DEFAULT_SETTINGS: [(&str, &str); 6] = [
    ("maintenance_mode", "0"),
    ("maintenance_block_shares", "0"),
    ("default_storage_limit", "5368709120"),
    ("sync_mode", "server_wins"),
    ("sync_poll_interval", "300"),
    ("file_version_retention", "10"),
];

/// `if (!user || user.role !== "admin")` → 403 `"Forbidden"`.
pub fn require_forbidden(user: &AuthUser) -> ApiResult<()> {
    if user.role == "admin" {
        Ok(())
    } else {
        Err(ApiError::forbidden("Forbidden"))
    }
}

/// Gate admin → 401 `"Unauthorized"` (settings/storage-locations/plugins).
pub fn require_unauthorized(user: &AuthUser) -> ApiResult<()> {
    if user.role == "admin" {
        Ok(())
    } else {
        Err(ApiError::unauthorized("Unauthorized"))
    }
}

/// `getSetting(key)` — nilai DB; gagal/absen → DEFAULTS; tak dikenal → "".
/// (Tanpa cache, seperti versi lama — baca selalu ke DB.)
pub async fn get_setting(state: &AppState, key: &str) -> String {
    let row = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"value\" FROM \"AppSettings\" WHERE \"key\" = $1 LIMIT 1"
    } else {
        "SELECT value FROM AppSettings WHERE \"key\" = ? LIMIT 1"
    })
    .bind(key)
    .fetch_optional(&state.db)
    .await;
    match row {
        Ok(Some(r)) => r
            .get::<Option<String>, _>("value")
            .unwrap_or_else(|| default_of(key).to_string()),
        _ => default_of(key).to_string(),
    }
}

fn default_of(key: &str) -> &str {
    DEFAULT_SETTINGS
        .iter()
        .find(|(k, _)| *k == key)
        .map(|(_, v)| *v)
        .unwrap_or("")
}

/// `setSetting(key, value)` — UPDATE dulu; 0 baris → INSERT (id baru);
/// gagal → `INSERT OR IGNORE` (fallback lama).
pub async fn set_setting(state: &AppState, key: &str, value: &str) -> ApiResult<()> {
    // `updatedAt`: String ISO (`prisma_now`) untuk kedua backend — SQL PG
    // memakai cast `$2::timestamptz` (bind text + cast diterima, sama seperti
    // endpoint lain yang sudah diverifikasi).
    let updated_at = crate::db::prisma_now();
    let res = sqlx::query(if cfg!(feature = "postgres") {
        "UPDATE \"AppSettings\" SET \"value\" = $1, \"updatedAt\" = $2::timestamptz WHERE \"key\" = $3"
    } else {
        "UPDATE AppSettings SET value = ?, updatedAt = ? WHERE \"key\" = ?"
    })
    .bind(value)
    .bind(updated_at.as_str())
    .bind(key)
    .execute(&state.db)
    .await;
    match res {
        Ok(r) if r.rows_affected() > 0 => return Ok(()),
        Ok(_) => {}
        Err(e) => tracing::debug!(error = %e, "set_setting update (fallback insert)"),
    }
    let ins = sqlx::query(if cfg!(feature = "postgres") {
        "INSERT INTO \"AppSettings\" (\"id\", \"key\", \"value\", \"updatedAt\") \
         VALUES ($1, $2, $3, $4::timestamptz) ON CONFLICT (\"key\") DO NOTHING"
    } else {
        "INSERT OR IGNORE INTO AppSettings (id, key, value, updatedAt) VALUES (?, ?, ?, ?)"
    })
    .bind(crate::util::new_id())
    .bind(key)
    .bind(value)
    .bind(updated_at)
    .execute(&state.db)
    .await;
    match ins {
        Ok(_) => Ok(()),
        Err(e) => {
            tracing::error!(error = %e, "set_setting insert");
            Err(ApiError::internal_leaky("Internal server error"))
        }
    }
}

/// `getAllSettings()` — objek flat; kunci urut DEFAULTS; nilai DB menang.
pub async fn get_all_settings(state: &AppState) -> ApiResult<Value> {
    let rows = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"key\", \"value\" FROM \"AppSettings\" \
         WHERE \"key\" IN ($1, $2, $3, $4, $5, $6)"
    } else {
        "SELECT key, value FROM AppSettings WHERE key IN (?, ?, ?, ?, ?, ?)"
    })
    .bind(DEFAULT_SETTINGS[0].0)
    .bind(DEFAULT_SETTINGS[1].0)
    .bind(DEFAULT_SETTINGS[2].0)
    .bind(DEFAULT_SETTINGS[3].0)
    .bind(DEFAULT_SETTINGS[4].0)
    .bind(DEFAULT_SETTINGS[5].0)
    .fetch_all(&state.db)
    .await;
    // map key → nilai DB (gagal query → semua default, ala catch lama)
    let mut db: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    if let Ok(rows) = rows {
        for r in &rows {
            let k: String = r.get("key");
            let v: Option<String> = r.get("value");
            if let Some(v) = v {
                db.insert(k, v);
            }
        }
    }
    let mut out = serde_json::Map::new();
    for (k, d) in DEFAULT_SETTINGS {
        let v = db.get(k).cloned().unwrap_or_else(|| d.to_string());
        out.insert(k.to_string(), json!(v));
    }
    Ok(Value::Object(out))
}
