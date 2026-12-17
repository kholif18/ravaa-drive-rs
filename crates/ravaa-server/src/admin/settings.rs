//! `app/api/admin/settings/route.ts` — GET + PATCH (bukan PUT!).
//!
//! Quirk:
//! - keduanya gate **401** `"Unauthorized"` (bukan 403);
//! - GET → objek flat 6 kunci DEFAULTS (nilai DB menang), tanpa wrapper
//!   `{settings}`; error → 500 `"Internal server error"`;
//! - PATCH: **tanpa `.catch`** pada `request.json()` → JSON rusak → 500;
//!   hanya kunci di daftar `allowed` yang diambil; `String(body[key])`
//!   (koersi JS: number/bool/null/array → string); tak ada satu pun →
//!   400 `"No valid keys"`; body non-objek → TypeError → 500.

use axum::extract::{Extension, State};
use axum::Json;
use serde_json::{json, Value};

use crate::admin::{get_all_settings, js_string, require_unauthorized, set_setting};
use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

const ALLOWED: [&str; 6] = [
    "maintenance_mode",
    "maintenance_block_shares",
    "default_storage_limit",
    "sync_mode",
    "sync_poll_interval",
    "file_version_retention",
];

/// `GET /api/admin/settings`.
pub async fn get(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> ApiResult<Json<Value>> {
    require_unauthorized(&user)?;
    let settings = get_all_settings(&state).await.map_err(|e| {
        tracing::error!(error = %e, "admin settings get");
        ApiError::internal_leaky("Internal server error")
    })?;
    Ok(Json(json!({ "success": true, "data": settings })))
}

/// `PATCH /api/admin/settings`.
pub async fn patch(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    body: axum::body::Bytes,
) -> ApiResult<Json<Value>> {
    require_unauthorized(&user)?;

    // request.json() TANPA .catch → gagal parse = TypeError → 500.
    let body: Value = serde_json::from_slice(&body).map_err(|e| {
        tracing::error!(error = %e, "admin settings patch: body");
        ApiError::internal_leaky("Internal server error")
    })?;

    // `key in body` — TypeError untuk number/bool/null → 500.
    let mut entries: Vec<(String, String)> = Vec::new();
    match &body {
        Value::Object(map) => {
            for key in ALLOWED {
                if let Some(v) = map.get(key) {
                    entries.push((key.to_string(), js_string(v)));
                }
            }
        }
        Value::Array(_) | Value::String(_) => {} // tak ada key yang cocok
        _ => {
            return Err(ApiError::internal_leaky("Internal server error"));
        }
    }

    if entries.is_empty() {
        return Err(ApiError::bad_request("No valid keys"));
    }

    for (k, v) in &entries {
        set_setting(&state, k, v).await.map_err(|e| {
            tracing::error!(error = %e, "admin settings patch: set");
            ApiError::internal_leaky("Internal server error")
        })?;
    }

    let settings = get_all_settings(&state).await.map_err(|e| {
        tracing::error!(error = %e, "admin settings patch: get");
        ApiError::internal_leaky("Internal server error")
    })?;
    Ok(Json(json!({ "success": true, "data": settings })))
}
