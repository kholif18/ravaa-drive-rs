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

use crate::admin::{get_all_settings, get_setting, require_unauthorized, set_setting};
use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::js::js_string;
use crate::state::AppState;

const ALLOWED: [&str; 10] = [
    "maintenance_mode",
    "maintenance_block_shares",
    "default_storage_limit",
    "sync_mode",
    "sync_poll_interval",
    "file_version_retention",
    "google_oauth_client_id",
    "google_oauth_client_secret",
    "google_oauth_redirect_uri",
    "google_oauth_enabled",
];

/// Sisipkan kunci Google OAuth ke objek settings + flag configured.
/// Kunci-kunci ini TIDAK ada di DEFAULT_SETTINGS `get_all_settings`,
/// jadi wajib ditambahkan eksplisit — tanpa ini respons tidak pernah
/// memuat client_id/secret/configured dan banner UI selalu
/// "Belum dikonfigurasi" walau nilai sudah tersimpan di DB.
/// Secret selalu dimasking ("") — flag configured yang memberi tahu
/// UI bahwa secret sudah tersimpan.
async fn attach_google_settings(state: &AppState, settings: &mut Value) {
    if let Some(obj) = settings.as_object_mut() {
        let secret = get_setting(state, "google_oauth_client_secret").await;
        let configured = !secret.is_empty();
        obj.insert(
            "google_oauth_client_id".to_string(),
            json!(get_setting(state, "google_oauth_client_id").await),
        );
        obj.insert("google_oauth_client_secret".to_string(), json!(""));
        // Tampilkan redirect URI *efektif* (DB kosong → turunan APP_URL):
        // nilai inilah yang benar-benar dikirim ke Google — UI tak boleh
        // mengarang localhost sendiri (jebakan mismatch saat disimpan).
        let stored_redirect = get_setting(state, "google_oauth_redirect_uri").await;
        obj.insert(
            "google_oauth_redirect_uri".to_string(),
            json!(crate::google_calendar::effective_redirect_uri(Some(
                &stored_redirect
            ))),
        );
        obj.insert(
            "google_oauth_enabled".to_string(),
            json!(get_setting(state, "google_oauth_enabled").await),
        );
        obj.insert("google_oauth_configured".to_string(), json!(configured));
    }
}

/// `GET /api/admin/settings`.
#[utoipa::path(
    get,
    path = "/api/admin/settings",
    tag = "admin",
    security(("ravaa_session" = [])),
    responses(
        (status = 200, description = "Berhasil", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
        (status = 403, description = "Ditolak: bukan pemilik/admin", body = Value),
    )
)]
pub async fn get(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> ApiResult<Json<Value>> {
    require_unauthorized(&user)?;
    let mut settings = get_all_settings(&state).await.map_err(|e| {
        tracing::error!(error = %e, "admin settings get");
        ApiError::internal_leaky("Internal server error")
    })?;
    attach_google_settings(&state, &mut settings).await;
    Ok(Json(json!({ "success": true, "data": settings })))
}

/// `PATCH /api/admin/settings`.
#[utoipa::path(
    patch,
    path = "/api/admin/settings",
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
        if k == "google_oauth_client_secret" && v.trim().is_empty() {
            continue;
        }
        set_setting(&state, k, v).await.map_err(|e| {
            tracing::error!(error = %e, "admin settings patch: set");
            ApiError::internal_leaky("Internal server error")
        })?;
    }

    let mut settings = get_all_settings(&state).await.map_err(|e| {
        tracing::error!(error = %e, "admin settings patch: get");
        ApiError::internal_leaky("Internal server error")
    })?;
    attach_google_settings(&state, &mut settings).await;
    Ok(Json(json!({ "success": true, "data": settings })))
}
