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
    let row = sqlx::query("SELECT value FROM AppSettings WHERE \"key\" = ? LIMIT 1")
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
    let res = sqlx::query("UPDATE AppSettings SET value = ?, updatedAt = ? WHERE \"key\" = ?")
        .bind(value)
        .bind(crate::db::prisma_now())
        .bind(key)
        .execute(&state.db)
        .await;
    match res {
        Ok(r) if r.rows_affected() > 0 => return Ok(()),
        Ok(_) => {}
        Err(e) => tracing::debug!(error = %e, "set_setting update (fallback insert)"),
    }
    let ins = sqlx::query(
        "INSERT OR IGNORE INTO AppSettings (id, key, value, updatedAt) VALUES (?, ?, ?, ?)",
    )
    .bind(crate::util::new_id())
    .bind(key)
    .bind(value)
    .bind(crate::db::prisma_now())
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
    let rows = sqlx::query("SELECT key, value FROM AppSettings WHERE key IN (?, ?, ?, ?, ?, ?)")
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

/// `String(x)` ala JS — dipakai `PATCH /api/admin/settings` (koersi eksplisit).
pub fn js_string(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Bool(b) => b.to_string(),
        Value::Null => "null".to_string(),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i.to_string()
            } else if let Some(u) = n.as_u64() {
                u.to_string()
            } else {
                let f = n.as_f64().unwrap_or(f64::NAN);
                // JS: bilangan bulat tanpa notasi ilmiah → "5", bukan "5.0".
                if f.fract() == 0.0 && f.abs() < 1e21 {
                    format!("{}", f as i64)
                } else {
                    format!("{f}")
                }
            }
        }
        Value::Array(a) => a.iter().map(js_string).collect::<Vec<_>>().join(","),
        Value::Object(_) => "[object Object]".to_string(),
    }
}

/// Truthiness JS — `!x` lama (falsy: null/false/0/""/NaN).
pub fn js_truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().map(|f| f != 0.0).unwrap_or(false),
        Value::String(s) => !s.is_empty(),
        // Array/object selalu truthy (termasuk []).
        _ => true,
    }
}

/// `Number(x)` ala JS — untuk koersi `Math.round(...)` di routes users.
/// `None` = NaN.
pub fn js_number(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => {
            let t = s.trim();
            if t.is_empty() {
                return Some(0.0); // Number("") === 0
            }
            // JS Number(): desimal + notasi ilmiah; "0x.." sengaja tak
            // didukung (tak dipakai FE lama).
            // "+5"/"-5" sudah ditangani parse Rust; selain itu NaN.
            t.parse::<f64>().ok()
        }
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        Value::Null => Some(0.0), // Number(null) === 0
        _ => None,                // array/object → NaN
    }
}

/// `BigInt(Math.round(x))` ala JS — `Err` = pesan RangeError (→ 500).
pub fn js_round_bigint(v: &Value) -> Result<i64, String> {
    let n = js_number(v).ok_or_else(|| "Cannot convert NaN to a BigInt".to_string())?;
    if n.is_nan() {
        return Err("Cannot convert NaN to a BigInt".to_string());
    }
    if n.is_infinite() {
        return Err("Cannot convert Infinity to a BigInt".to_string());
    }
    // Math.round = floor(x + 0.5); BigInt() membulatkan ke nol — setelah
    // Math.round hasilnya selalu integer (kecuali di luar rentang).
    let r = (n + 0.5).floor();
    if r.abs() >= 9.223372036854776e18 {
        return Err("Number is too large".to_string());
    }
    Ok(r as i64)
}

/// `.slice(0, n)` pada string JS = potong unit UTF-16.
pub fn slice_utf16(s: &str, end: usize) -> String {
    let mut out = String::new();
    let mut units = 0usize;
    for c in s.chars() {
        if units >= end {
            break;
        }
        out.push(c);
        units += c.len_utf16();
    }
    out
}
