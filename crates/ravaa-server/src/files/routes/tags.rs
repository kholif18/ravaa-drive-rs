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
use crate::files::serialize::dt_to_iso;
use crate::state::AppState;

/// Truthiness JS (untuk `body.x || fallback` / `if (!tagId && !name)`).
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

/// Baris `FileTag` → JSON (urutan kolom schema).
fn tag_json(r: &sqlx::sqlite::SqliteRow) -> Value {
    json!({
        "id": r.get::<String, _>("id"),
        "fileId": r.get::<String, _>("fileId"),
        "userId": r.get::<String, _>("userId"),
        "name": r.get::<String, _>("name"),
        "color": r.get::<String, _>("color"),
        "createdAt": dt_to_iso(&r.get::<String, _>("createdAt")),
    })
}

/// Cek file ada + milik sesi; selain itu → 404 `"Not found"`.
async fn owner_file(state: &AppState, user_id: &str, file_id: &str) -> ApiResult<()> {
    let row = sqlx::query("SELECT ownerId FROM File WHERE id = ?")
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
pub async fn list(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(file_id): Path<String>,
) -> ApiResult<axum::Json<Value>> {
    owner_file(&state, &user.id, &file_id).await?;

    let rows = sqlx::query("SELECT * FROM FileTag WHERE fileId = ? ORDER BY createdAt DESC")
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
    let res = sqlx::query(
        "INSERT INTO FileTag (id, fileId, userId, name, color, createdAt) \
         VALUES (?, ?, ?, ?, ?, ?)",
    )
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

    let row = sqlx::query("SELECT * FROM FileTag WHERE id = ?")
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
        sqlx::query("SELECT * FROM FileTag WHERE fileId = ? AND id = ? LIMIT 1")
            .bind(&file_id)
            .bind(tid)
            .fetch_optional(&state.db)
            .await
    } else {
        sqlx::query("SELECT * FROM FileTag WHERE fileId = ? AND name = ? LIMIT 1")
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

    let res = sqlx::query("DELETE FROM FileTag WHERE id = ?")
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
