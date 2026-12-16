//! Rute `/api/user/*` — mirror `app/api/user/*` (Fase 2).

use axum::{
    extract::{Extension, State},
    Json,
};
use serde_json::{json, Value};
use sqlx::Row;

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

/// `GET /api/user/plugins` — mirror `app/api/user/plugins/route.ts`.
///
/// Quirk yang dipertahankan:
/// - admin → daftar tetap `["notes","tasks","office","photos"]` (urutan persis,
///   tanpa query DB);
/// - user → `UserPlugin` dengan `enabled = 1` saja, urutan insert (tanpa
///   `orderBy` → rowid);
/// - tanpa sesi → 401 guard; error → 500 `"Internal server error"` (catch lama).
pub async fn plugins(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> ApiResult<Json<Value>> {
    if user.role == "admin" {
        return Ok(Json(json!({
            "success": true,
            "data": { "plugins": ["notes", "tasks", "office", "photos"] }
        })));
    }

    let rows = sqlx::query("SELECT pluginId FROM UserPlugin WHERE userId = ? AND enabled = 1")
        .bind(&user.id)
        .fetch_all(&state.db)
        .await
        .map_err(|e| {
            tracing::error!(error = %e, "user plugins");
            ApiError::internal_leaky("Internal server error")
        })?;

    let plugins: Vec<String> = rows
        .iter()
        .map(|r| r.get::<String, _>("pluginId"))
        .collect();

    Ok(Json(
        json!({ "success": true, "data": { "plugins": plugins } }),
    ))
}
