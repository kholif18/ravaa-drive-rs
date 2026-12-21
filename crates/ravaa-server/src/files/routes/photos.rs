//! `GET /api/files/photos` — mirror `app/api/files/photos/route.ts`.

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
#[cfg(feature = "postgres")]
use crate::files::serialize::pg_dt_str;
use crate::plugin;
use crate::state::AppState;
use axum::extract::{Extension, State};
use axum::Json;
use serde_json::{json, Value};
use sqlx::Row;

#[utoipa::path(
    get,
    path = "/api/files/photos",
    tag = "files",
    security(("ravaa_session" = [])),
    responses(
        (status = 200, description = "Berhasil", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
    )
)]
pub async fn list(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> ApiResult<Json<Value>> {
    plugin::require_plugin(&state, &user, "photos").await?;

    // Hanya file gambar, tidak di-trash, urut createdAt desc, maks 200.
    let rows = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"id\", \"name\", \"mimeType\", \"fileSize\", \"isStarred\", \"createdAt\", \"folderId\" \
         FROM \"File\" \
         WHERE \"ownerId\" = $1 AND \"isTrashed\" = false AND \"mimeType\" ILIKE 'image/%' \
         ORDER BY \"createdAt\" DESC \
         LIMIT 200"
    } else {
        "SELECT id, name, mimeType, fileSize, isStarred, createdAt, folderId \
         FROM File \
         WHERE ownerId = ? AND isTrashed = 0 AND mimeType LIKE 'image/%' \
         ORDER BY createdAt DESC \
         LIMIT 200"
    })
    .bind(&user.id)
    .fetch_all(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;

    // Urutan kunci JSON = urutan `select` Prisma lama; fileSize BigInt →
    // string (sanitizeBigInt).
    let mut files: Vec<Value> = rows
        .iter()
        .map(|r| {
            // createdAt: TEXT di SQLite (via dt_to_iso), TIMESTAMPTZ di
            // PostgreSQL (format ISO langsung).
            #[cfg(not(feature = "postgres"))]
            let created = crate::files::serialize::dt_to_iso(&r.get::<String, _>("createdAt"));
            #[cfg(feature = "postgres")]
            let created = {
                let dt: chrono::DateTime<chrono::Utc> = r.get("createdAt");
                pg_dt_str(dt)
            };
            json!({
                "id": r.get::<String, _>("id"),
                "name": r.get::<String, _>("name"),
                "mimeType": r.get::<String, _>("mimeType"),
                "fileSize": r.get::<i64, _>("fileSize").to_string(),
                "isStarred": r.get::<bool, _>("isStarred"),
                "createdAt": created,
                "folderId": r.get::<Option<String>, _>("folderId"),
            })
        })
        .collect();
    crate::files::routes::share::attach_share_marks(&state, &user.id, &mut files, &mut Vec::new())
        .await?;

    Ok(Json(json!({ "success": true, "data": { "files": files } })))
}
