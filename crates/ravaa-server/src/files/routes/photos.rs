//! `GET /api/files/photos` — mirror `app/api/files/photos/route.ts`.

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::files::serialize::dt_to_iso;
use crate::plugin;
use crate::state::AppState;
use axum::extract::{Extension, State};
use axum::Json;
use serde_json::{json, Value};
use sqlx::Row;

pub async fn list(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> ApiResult<Json<Value>> {
    plugin::require_plugin(&state, &user, "photos").await?;

    // Hanya file gambar, tidak di-trash, urut createdAt desc, maks 200.
    let rows = sqlx::query(
        "SELECT id, name, mimeType, fileSize, isStarred, createdAt, folderId \
         FROM File \
         WHERE ownerId = ? AND isTrashed = 0 AND mimeType LIKE 'image/%' \
         ORDER BY createdAt DESC \
         LIMIT 200",
    )
    .bind(&user.id)
    .fetch_all(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;

    // Urutan kunci JSON = urutan `select` Prisma lama; fileSize BigInt →
    // string (sanitizeBigInt).
    let files: Vec<Value> = rows
        .iter()
        .map(|r| {
            json!({
                "id": r.get::<String, _>("id"),
                "name": r.get::<String, _>("name"),
                "mimeType": r.get::<String, _>("mimeType"),
                "fileSize": r.get::<i64, _>("fileSize").to_string(),
                "isStarred": r.get::<bool, _>("isStarred"),
                "createdAt": dt_to_iso(&r.get::<String, _>("createdAt")),
                "folderId": r.get::<Option<String>, _>("folderId"),
            })
        })
        .collect();

    Ok(Json(json!({ "success": true, "data": { "files": files } })))
}
