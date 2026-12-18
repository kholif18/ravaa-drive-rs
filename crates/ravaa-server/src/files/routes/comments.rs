//! Komentar file — mirror `app/api/files/[fileId]/comments/*`.
//!
//! Quirk yang dipertahankan:
//! - GET/POST hanya **pemilik file** (`file.ownerId !== user.id` → 404
//!   `"Not found"` — bukan `canEditFile`, share-holder tak bisa);
//! - POST: `String(body.content || "").trim().slice(0, 1000)` (koersi JS,
//!   potong unit UTF-16), kosong → 400 `"Content required"`, lalu
//!   `logActivity` fire-and-forget (`action: "comment"`, `details:
//!   { content }`);
//! - DELETE: komentar milik file lain / orang lain → 404, respons
//!   `{ success: true }` **tanpa `data`**;
//! - error internal → 500 `"Internal server error"`.

use axum::extract::{Extension, Path, State};
use serde_json::{json, Map, Value};
use sqlx::Row;

use crate::activity::{log as log_activity, ActivityEvent};
use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
use crate::files::serialize::dt_to_iso;
#[cfg(feature = "postgres")]
use crate::files::serialize::pg_dt_str;
use crate::js::{js_string_or, slice_utf16};
use crate::state::AppState;

/// Baris `FileComment` → JSON (urutan kolom schema) + relasi `user`.
/// GET query columns: 0=id, 1=fileId, 2=userId, 3=content, 4=createdAt, 5=u_email, 6=u_fullName
#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
fn comment_json(r: &sqlx::sqlite::SqliteRow, email: &str, full_name: Option<String>) -> Value {
    let mut m = Map::new();
    m.insert("id".into(), json!(r.get::<String, _>(0)));
    m.insert("fileId".into(), json!(r.get::<String, _>(1)));
    m.insert("userId".into(), json!(r.get::<String, _>(2)));
    m.insert("content".into(), json!(r.get::<String, _>(3)));
    m.insert("createdAt".into(), json!(dt_to_iso(&r.get::<String, _>(4))));
    m.insert(
        "user".into(),
        json!({ "email": email, "fullName": full_name }),
    );
    Value::Object(m)
}

#[cfg(feature = "postgres")]
fn comment_json(r: &sqlx::postgres::PgRow, email: &str, full_name: Option<String>) -> Value {
    let mut m = Map::new();
    m.insert("id".into(), json!(r.get::<String, _>(0)));
    m.insert("fileId".into(), json!(r.get::<String, _>(1)));
    m.insert("userId".into(), json!(r.get::<String, _>(2)));
    m.insert("content".into(), json!(r.get::<String, _>(3)));
    m.insert("createdAt".into(), json!(pg_dt_str(r.get(4))));
    m.insert(
        "user".into(),
        json!({ "email": email, "fullName": full_name }),
    );
    Value::Object(m)
}

/// Baris `FileComment` tanpa relasi (respons POST — `create()` Prisma).
/// FileComment columns: id, fileId, userId, content, createdAt
#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
fn comment_plain(r: &sqlx::sqlite::SqliteRow) -> Value {
    json!({
        "id": r.get::<String, _>(0),
        "fileId": r.get::<String, _>(1),
        "userId": r.get::<String, _>(2),
        "content": r.get::<String, _>(3),
        "createdAt": dt_to_iso(&r.get::<String, _>(4)),
    })
}

#[cfg(feature = "postgres")]
fn comment_plain(r: &sqlx::postgres::PgRow) -> Value {
    json!({
        "id": r.get::<String, _>(0),
        "fileId": r.get::<String, _>(1),
        "userId": r.get::<String, _>(2),
        "content": r.get::<String, _>(3),
        "createdAt": pg_dt_str(r.get(4)),
    })
}

/// Cek file ada + milik sesi; selain itu → 404 `"Not found"`.
async fn owner_file(state: &AppState, user_id: &str, file_id: &str) -> ApiResult<Option<String>> {
    let row = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"ownerId\", \"name\" FROM \"File\" WHERE \"id\" = $1"
    } else {
        "SELECT ownerId, name FROM File WHERE id = ?"
    })
    .bind(file_id)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "comments file");
        ApiError::internal_leaky("Internal server error")
    })?;
    match row {
        Some(r) if r.get::<String, _>("ownerId") == user_id => Ok(Some(r.get("name"))),
        _ => Err(ApiError::not_found("Not found")),
    }
}

/// `GET /api/files/{fileId}/comments`.
#[utoipa::path(
    get,
    path = "/api/files/{fileId}/comments",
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
        "SELECT c.\"id\", c.\"fileId\", c.\"userId\", c.\"content\", c.\"createdAt\", \
                u.\"email\" AS u_email, u.\"fullName\" AS \"u_fullName\" \
         FROM \"FileComment\" c JOIN \"User\" u ON u.\"id\" = c.\"userId\" \
         WHERE c.\"fileId\" = $1 ORDER BY c.\"createdAt\" DESC"
    } else {
        "SELECT c.id, c.fileId, c.userId, c.content, c.createdAt, \
                u.email AS u_email, u.fullName AS u_fullName \
         FROM FileComment c JOIN User u ON u.id = c.userId \
         WHERE c.fileId = ? ORDER BY c.createdAt DESC"
    })
    .bind(&file_id)
    .fetch_all(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "GET comments");
        ApiError::internal_leaky("Internal server error")
    })?;

    let comments: Vec<Value> = rows
        .iter()
        .map(|r| {
            let email: String = r.get("u_email");
            let full: Option<String> = r.get("u_fullName");
            comment_json(r, &email, full)
        })
        .collect();
    Ok(axum::Json(
        json!({ "success": true, "data": { "comments": comments } }),
    ))
}

/// `POST /api/files/{fileId}/comments`.
#[utoipa::path(
    post,
    path = "/api/files/{fileId}/comments",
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
    let file_name = owner_file(&state, &user.id, &file_id).await?;

    // `String(body.content || "").trim().slice(0, 1000)`.
    let raw = js_string_or(body.get("content"), "");
    let content = slice_utf16(raw.trim(), 1000);
    if content.is_empty() {
        return Err(ApiError::bad_request("Content required"));
    }

    let now = crate::db::prisma_now();
    let id = crate::util::new_id();
    let res = sqlx::query(if cfg!(feature = "postgres") {
        "INSERT INTO \"FileComment\" (\"id\", \"fileId\", \"userId\", \"content\", \"createdAt\") \
         VALUES ($1, $2, $3, $4, $5::timestamptz)"
    } else {
        "INSERT INTO FileComment (id, fileId, userId, content, createdAt) \
         VALUES (?, ?, ?, ?, ?)"
    })
    .bind(&id)
    .bind(&file_id)
    .bind(&user.id)
    .bind(&content)
    .bind(&now)
    .execute(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "POST comments");
        ApiError::internal_leaky("Internal server error")
    })?;
    if res.rows_affected() == 0 {
        return Err(ApiError::internal_leaky("Internal server error"));
    }

    // `logActivity` di-await tapi hasil diabaikan (fire-and-forget).
    log_activity(
        &state,
        ActivityEvent {
            user_id: user.id.clone(),
            action: "comment".into(),
            target_type: "file".into(),
            target_id: Some(file_id.clone()),
            target_name: file_name,
            details: Some(json!({ "content": content })),
        },
    );

    let row = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT * FROM \"FileComment\" WHERE \"id\" = $1"
    } else {
        "SELECT * FROM FileComment WHERE id = ?"
    })
    .bind(&id)
    .fetch_one(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "POST comments readback");
        ApiError::internal_leaky("Internal server error")
    })?;
    Ok(axum::Json(
        json!({ "success": true, "data": { "comment": comment_plain(&row) } }),
    ))
}

/// `DELETE /api/files/{fileId}/comments/{commentId}`.
#[utoipa::path(
    delete,
    path = "/api/files/{fileId}/comments/{commentId}",
    tag = "files",
    security(("ravaa_session" = [])),
    responses(
        (status = 200, description = "Berhasil", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
        (status = 404, description = "Tidak ditemukan", body = Value),
    )
)]
pub async fn delete(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path((file_id, comment_id)): Path<(String, String)>,
) -> ApiResult<axum::Json<Value>> {
    let row = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"fileId\", \"userId\" FROM \"FileComment\" WHERE \"id\" = $1"
    } else {
        "SELECT fileId, userId FROM FileComment WHERE id = ?"
    })
    .bind(&comment_id)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "DELETE comment");
        ApiError::internal_leaky("Internal server error")
    })?;
    match row {
        Some(r)
            if r.get::<String, _>("fileId") == file_id
                && r.get::<String, _>("userId") == user.id => {}
        _ => return Err(ApiError::not_found("Not found")),
    }

    let res = sqlx::query(if cfg!(feature = "postgres") {
        "DELETE FROM \"FileComment\" WHERE \"id\" = $1"
    } else {
        "DELETE FROM FileComment WHERE id = ?"
    })
    .bind(&comment_id)
    .execute(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "DELETE comment row");
        ApiError::internal_leaky("Internal server error")
    })?;
    if res.rows_affected() == 0 {
        return Err(ApiError::not_found("Not found")); // P2025
    }
    Ok(axum::Json(json!({ "success": true })))
}
