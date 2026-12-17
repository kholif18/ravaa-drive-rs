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
use crate::files::serialize::dt_to_iso;
use crate::state::AppState;

/// Truthiness JS (untuk `body.x || fallback`).
fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Number(n)) => n.as_f64().map(|f| f != 0.0 && !f.is_nan()).unwrap_or(false),
        Some(_) => true, // array / object
    }
}

/// `String(v)` JS.
fn js_string(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => match n.as_i64() {
            Some(i) => i.to_string(),
            None => n.to_string(),
        },
        Value::Null => "null".to_string(),
        Value::Array(_) => "[object Array]".to_string(),
        Value::Object(_) => "[object Object]".to_string(),
    }
}

/// `String(v || fallback)`.
fn js_string_or(v: Option<&Value>, fallback: &str) -> String {
    if truthy(v) {
        js_string(v.unwrap())
    } else {
        fallback.to_string()
    }
}

/// Potong string pada batas unit UTF-16 (`.slice(0, n)` JS).
fn slice_utf16(s: &str, max_units: usize) -> String {
    let mut out = String::new();
    let mut units = 0usize;
    for c in s.chars() {
        let w = c.len_utf16();
        if units + w > max_units {
            break;
        }
        units += w;
        out.push(c);
    }
    out
}

/// Baris `FileComment` → JSON (urutan kolom schema) + relasi `user`.
fn comment_json(r: &sqlx::sqlite::SqliteRow, email: &str, full_name: Option<String>) -> Value {
    let mut m = Map::new();
    m.insert("id".into(), json!(r.get::<String, _>("id")));
    m.insert("fileId".into(), json!(r.get::<String, _>("fileId")));
    m.insert("userId".into(), json!(r.get::<String, _>("userId")));
    m.insert("content".into(), json!(r.get::<String, _>("content")));
    m.insert(
        "createdAt".into(),
        json!(dt_to_iso(&r.get::<String, _>("createdAt"))),
    );
    m.insert(
        "user".into(),
        json!({ "email": email, "fullName": full_name }),
    );
    Value::Object(m)
}

/// Baris `FileComment` tanpa relasi (respons POST — `create()` Prisma).
fn comment_plain(r: &sqlx::sqlite::SqliteRow) -> Value {
    json!({
        "id": r.get::<String, _>("id"),
        "fileId": r.get::<String, _>("fileId"),
        "userId": r.get::<String, _>("userId"),
        "content": r.get::<String, _>("content"),
        "createdAt": dt_to_iso(&r.get::<String, _>("createdAt")),
    })
}

/// Cek file ada + milik sesi; selain itu → 404 `"Not found"`.
async fn owner_file(state: &AppState, user_id: &str, file_id: &str) -> ApiResult<Option<String>> {
    let row = sqlx::query("SELECT ownerId, name FROM File WHERE id = ?")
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
pub async fn list(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(file_id): Path<String>,
) -> ApiResult<axum::Json<Value>> {
    owner_file(&state, &user.id, &file_id).await?;

    let rows = sqlx::query(
        "SELECT c.id, c.fileId, c.userId, c.content, c.createdAt, \
                u.email AS u_email, u.fullName AS u_fullName \
         FROM FileComment c JOIN User u ON u.id = c.userId \
         WHERE c.fileId = ? ORDER BY c.createdAt DESC",
    )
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
    let res = sqlx::query(
        "INSERT INTO FileComment (id, fileId, userId, content, createdAt) \
         VALUES (?, ?, ?, ?, ?)",
    )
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

    let row = sqlx::query("SELECT * FROM FileComment WHERE id = ?")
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
pub async fn delete(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path((file_id, comment_id)): Path<(String, String)>,
) -> ApiResult<axum::Json<Value>> {
    let row = sqlx::query("SELECT fileId, userId FROM FileComment WHERE id = ?")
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

    let res = sqlx::query("DELETE FROM FileComment WHERE id = ?")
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
