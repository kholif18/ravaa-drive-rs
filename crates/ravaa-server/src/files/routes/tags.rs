//! Tag file — mirror `app/api/files/[fileId]/tags/route.ts`.
//!
//! Quirk yang dipertahankan:
//! - GET/POST hanya **pemilik file** → 404 `"Not found"`;
//! - POST: `String(body.name || "").trim().slice(0, 30).toLowerCase()`
//!   (potong unit UTF-16), `color = body.color || "#3b82f6"` (falsy →
//!   default; truthy bukan string → Prisma validation → 500), kosong →
//!   400 `"Name required"`, duplikat `(fileId, name)` → 409
//!   `"Tag already exists"`;
//! - DELETE: **tanpa cek file** — `tagId` ATAU `name` wajib (400
//!   `"tagId or name required"`), `findFirst` (id bila `tagId` truthy,
//!   selain itu name), bukan milik → 404, respons `{ success: true }`
//!   tanpa `data`.

use axum::extract::{Extension, Path, Query, State};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::Row;

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
use crate::files::serialize::dt_to_iso;
#[cfg(feature = "postgres")]
use crate::files::serialize::pg_dt_str;
use crate::js::{js_string, slice_utf16, truthy};
use crate::state::AppState;

/// Baris `FileTag` → JSON (urutan kolom schema).
/// FileTag columns: 0=id, 1=fileId, 2=userId, 3=name, 4=color, 5=createdAt
#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
fn tag_json(r: &sqlx::sqlite::SqliteRow) -> Value {
    json!({
        "id": r.try_get::<String, _>(0usize).ok().unwrap_or_default(),
        "fileId": r.try_get::<String, _>(1usize).ok().unwrap_or_default(),
        "userId": r.try_get::<String, _>(2usize).ok().unwrap_or_default(),
        "name": r.try_get::<String, _>(3usize).ok().unwrap_or_default(),
        "color": r.try_get::<String, _>(4usize).ok().unwrap_or_default(),
        "createdAt": dt_to_iso(&r.try_get::<String, _>(5usize).ok().unwrap_or_default()),
    })
}

#[cfg(feature = "postgres")]
fn tag_json(r: &sqlx::postgres::PgRow) -> Value {
    json!({
        "id": r.try_get::<String, _>(0usize).ok().unwrap_or_default(),
        "fileId": r.try_get::<String, _>(1usize).ok().unwrap_or_default(),
        "userId": r.try_get::<String, _>(2usize).ok().unwrap_or_default(),
        "name": r.try_get::<String, _>(3usize).ok().unwrap_or_default(),
        "color": r.try_get::<String, _>(4usize).ok().unwrap_or_default(),
        "createdAt": r.try_get::<chrono::DateTime<chrono::Utc>, _>(5usize)
            .map(pg_dt_str)
            .unwrap_or_default(),
    })
}

/// Cek file ada + milik sesi; selain itu → 404 `"Not found"`.
async fn owner_file(state: &AppState, user_id: &str, file_id: &str) -> ApiResult<()> {
    let row = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"ownerId\" FROM \"File\" WHERE \"id\" = $1"
    } else {
        "SELECT ownerId FROM File WHERE id = ?"
    })
    .bind(file_id)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "tags file");
        ApiError::internal_leaky("Internal server error")
    })?;
    match row {
        Some(r) if r.get::<String, _>("ownerId") == user_id => Ok(()),
        _ => Err(ApiError::not_found("Not found")),
    }
}

/// `GET /api/files/{fileId}/tags`.
#[utoipa::path(
    get,
    path = "/api/files/{fileId}/tags",
    tag = "files",
    security(("ravaa_session" = [])),
    responses(
        (status = 200, description = "Berhasil", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
        (status = 404, description = "Tidak ditemukan", body = Value),
    )
)]
pub async fn list(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(file_id): Path<String>,
) -> ApiResult<axum::Json<Value>> {
    owner_file(&state, &user.id, &file_id).await?;

    let rows = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT * FROM \"FileTag\" WHERE \"fileId\" = $1 ORDER BY \"createdAt\" DESC"
    } else {
        "SELECT * FROM FileTag WHERE fileId = ? ORDER BY createdAt DESC"
    })
    .bind(&file_id)
    .fetch_all(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "GET tags");
        ApiError::internal_leaky("Internal server error")
    })?;
    let tags: Vec<Value> = rows.iter().map(tag_json).collect();
    Ok(axum::Json(
        json!({ "success": true, "data": { "tags": tags } }),
    ))
}

/// `POST /api/files/{fileId}/tags`.
#[utoipa::path(
    post,
    path = "/api/files/{fileId}/tags",
    tag = "files",
    security(("ravaa_session" = [])),
    request_body = Value,
    responses(
        (status = 200, description = "Berhasil", body = Value),
        (status = 400, description = "Permintaan tidak valid", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
        (status = 404, description = "Tidak ditemukan", body = Value),
    )
)]
pub async fn create(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(file_id): Path<String>,
    axum::Json(body): axum::Json<Value>,
) -> ApiResult<axum::Json<Value>> {
    owner_file(&state, &user.id, &file_id).await?;

    // `String(body.name || "").trim().slice(0, 30).toLowerCase()`.
    let name_raw = if truthy(body.get("name")) {
        js_string(body.get("name").unwrap())
    } else {
        String::new()
    };
    let name = slice_utf16(name_raw.trim(), 30).to_lowercase();
    if name.is_empty() {
        return Err(ApiError::bad_request("Name required"));
    }

    // `body.color || "#3b82f6"` — falsy → default; truthy bukan string →
    // Prisma tipe String menerima nilai invalid → throw → 500.
    let color = if truthy(body.get("color")) {
        match body.get("color") {
            Some(Value::String(s)) => s.clone(),
            _ => return Err(ApiError::internal_leaky("Internal server error")),
        }
    } else {
        "#3b82f6".to_string()
    };

    let id = crate::util::new_id();
    let now = crate::db::prisma_now();
    let res = sqlx::query(if cfg!(feature = "postgres") {
        "INSERT INTO \"FileTag\" (\"id\", \"fileId\", \"userId\", \"name\", \"color\", \"createdAt\") \
         VALUES ($1, $2, $3, $4, $5, $6::timestamptz)"
    } else {
        "INSERT INTO FileTag (id, fileId, userId, name, color, createdAt) \
         VALUES (?, ?, ?, ?, ?, ?)"
    })
    .bind(&id)
    .bind(&file_id)
    .bind(&user.id)
    .bind(&name)
    .bind(&color)
    .bind(&now)
    .execute(&state.db)
    .await
    .map_err(|e| {
        // P2002 (unique fileId+name) → 409.
        if let sqlx::Error::Database(ref db) = e {
            if db.is_unique_violation() {
                return ApiError::conflict("Tag already exists");
            }
        }
        tracing::error!(error = %e, "POST tags");
        ApiError::internal_leaky("Internal server error")
    })?;
    if res.rows_affected() == 0 {
        return Err(ApiError::internal_leaky("Internal server error"));
    }

    let row = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT * FROM \"FileTag\" WHERE \"id\" = $1"
    } else {
        "SELECT * FROM FileTag WHERE id = ?"
    })
    .bind(&id)
    .fetch_one(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "POST tags readback");
        ApiError::internal_leaky("Internal server error")
    })?;
    Ok(axum::Json(
        json!({ "success": true, "data": { "tag": tag_json(&row) } }),
    ))
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TagQuery {
    tag_id: Option<String>,
    name: Option<String>,
}

/// `DELETE /api/files/{fileId}/tags?tagId=|name=`.
#[utoipa::path(
    delete,
    path = "/api/files/{fileId}/tags",
    tag = "files",
    security(("ravaa_session" = [])),
    request_body = Value,
    responses(
        (status = 200, description = "Berhasil", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
        (status = 404, description = "Tidak ditemukan", body = Value),
    )
)]
pub async fn delete(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(file_id): Path<String>,
    Query(q): Query<TagQuery>,
) -> ApiResult<axum::Json<Value>> {
    let tag_id = q.tag_id.filter(|s| !s.is_empty());
    let name = q.name.filter(|s| !s.is_empty());
    // `if (!tagId && !name)`.
    if tag_id.is_none() && name.is_none() {
        return Err(ApiError::bad_request("tagId or name required"));
    }

    // findFirst: bila `tagId` truthy → where id; selain itu where name.
    let found = if let Some(tid) = &tag_id {
        sqlx::query(if cfg!(feature = "postgres") {
            "SELECT * FROM \"FileTag\" WHERE \"fileId\" = $1 AND \"id\" = $2 LIMIT 1"
        } else {
            "SELECT * FROM FileTag WHERE fileId = ? AND id = ? LIMIT 1"
        })
        .bind(&file_id)
        .bind(tid)
        .fetch_optional(&state.db)
        .await
    } else {
        sqlx::query(if cfg!(feature = "postgres") {
            "SELECT * FROM \"FileTag\" WHERE \"fileId\" = $1 AND \"name\" = $2 LIMIT 1"
        } else {
            "SELECT * FROM FileTag WHERE fileId = ? AND name = ? LIMIT 1"
        })
        .bind(&file_id)
        .bind(name.as_deref().unwrap_or(""))
        .fetch_optional(&state.db)
        .await
    };
    let found = found.map_err(|e| {
        tracing::error!(error = %e, "DELETE tag find");
        ApiError::internal_leaky("Internal server error")
    })?;

    let Some(tag) = found else {
        return Err(ApiError::not_found("Not found"));
    };
    if tag.get::<String, _>("userId") != user.id {
        return Err(ApiError::not_found("Not found"));
    }
    let tag_row_id: String = tag.get("id");

    let res = sqlx::query(if cfg!(feature = "postgres") {
        "DELETE FROM \"FileTag\" WHERE \"id\" = $1"
    } else {
        "DELETE FROM FileTag WHERE id = ?"
    })
    .bind(&tag_row_id)
    .execute(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "DELETE tag row");
        ApiError::internal_leaky("Internal server error")
    })?;
    if res.rows_affected() == 0 {
        return Err(ApiError::not_found("Not found")); // P2025
    }
    Ok(axum::Json(json!({ "success": true })))
}
