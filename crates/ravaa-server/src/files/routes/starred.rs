//! `GET /api/files/starred` — mirror `app/api/files/starred/route.ts`.
//!
//! Quirk yang dipertahankan: tanpa `take`/limit (seluruh hasil), urut
//! `name ASC`, hanya `isStarred = true` aktif milik sesi; error → 500
//! `"Internal server error"`.

use axum::extract::{Extension, State};
use axum::Json;
use serde_json::{json, Value};

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::files::serialize::file_json;
use crate::state::AppState;

pub async fn starred(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> ApiResult<Json<Value>> {
    let rows = sqlx::query(
        "SELECT * FROM File \
         WHERE ownerId = ? AND isStarred = 1 AND isTrashed = 0 \
         ORDER BY name ASC",
    )
    .bind(&user.id)
    .fetch_all(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "starred files");
        ApiError::internal_leaky("Internal server error")
    })?;

    let files: Vec<Value> = rows.iter().map(file_json).collect();
    Ok(Json(json!({ "success": true, "data": { "files": files } })))
}
