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
        Ok(deleted) => Ok(Json(json!({
            "success": true,
            "data": { "deleted": deleted }
        }))),
        Err(e) => {
            tracing::error!("[cron/trash] failed to clean trash: {}", e);
            Err(ApiError::Internal("Internal server error".into()))
        }
    }
}
