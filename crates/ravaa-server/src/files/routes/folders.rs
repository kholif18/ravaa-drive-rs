//! `/api/folders/*` — buat, detail (+ `parent` & `permission`), rename, trash.

use axum::{
    extract::{Extension, Path, Query, State},
    http::HeaderMap,
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::Row;

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::files::{permission, serialize};
use crate::state::AppState;

#[derive(Debug, Default, Deserialize)]
pub struct CreateBody {
    pub name: Option<String>,
    #[serde(rename = "parentId")]
    pub parent_id: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct TokenQuery {
    pub token: Option<String>,
}

/// `POST /api/folders` — sesi **atau** `?token=` (link share edit).
#[utoipa::path(
    post,
    path = "/api/folders",
    tag = "files",
    security(("ravaa_session" = [])),
    request_body = Value,
    responses(
        (status = 200, description = "Berhasil", body = Value),
        (status = 400, description = "Permintaan tidak valid", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
        (status = 409, description = "Konflik (nama sudah dipakai)", body = Value),
    )
)]
pub async fn create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<TokenQuery>,
    Json(body): Json<CreateBody>,
) -> ApiResult<Json<Value>> {
    let name_raw = body.name.unwrap_or_default();
    if name_raw.trim().is_empty() {
        return Err(ApiError::bad_request("Folder name is required"));
    }
    let parent_id = body.parent_id.filter(|p| !p.is_empty());
    let name = name_raw.trim().to_string();

    // Token path: resolveFolderToken(token, parentId, true) — pesan share.
    // Sesi: cek izin parent dengan pesan khas rute ini.
    let actor = if let Some(token) = q.token.as_deref().filter(|t| !t.is_empty()) {
        let access = crate::files::share_link::resolve_folder_token(
            &state,
            Some(token),
            parent_id.as_deref(),
            true,
        )
        .await
        .map_err(|(s, m)| super::api_error_from(s, m))?;
        super::Actor {
            owner_id: access.owner_user_id,
            session: None,
        }
    } else {
        let user = crate::auth::user_from_headers(&state, &headers)
            .await
            .ok_or_else(|| ApiError::unauthorized("Unauthorized"))?;
        if let Some(pid) = &parent_id {
            let perm = permission::folder_permission(&state, &user.id, Some(pid))
                .await
                .map_err(ApiError::Sqlx)?;
            match perm {
                None => return Err(ApiError::not_found("Parent folder not found")),
                Some(permission::Permission::View) => {
                    return Err(ApiError::forbidden(
                        "You don't have permission to create folders in this folder",
                    ));
                }
                Some(_) => {}
            }
        }
        super::Actor {
            owner_id: user.id.clone(),
            session: Some(user),
        }
    };

    // Duplikat: nama trim + parent + owner (folder tak harus trashed — Prisma
    // findFirst tanpa filter isTrashed di rute ini).
    let dup = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"id\" FROM \"Folder\" WHERE \"name\" = $1 AND \"parentId\" IS NOT DISTINCT FROM $2 AND \"ownerId\" = $3 LIMIT 1"
    } else {
        "SELECT id FROM Folder WHERE name = ? AND parentId IS ? AND ownerId = ? LIMIT 1"
    })
    .bind(&name)
    .bind(parent_id.as_deref())
    .bind(&actor.owner_id)
    .fetch_optional(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;
    if dup.is_some() {
        return Err(ApiError::bad_request(
            "A folder with this name already exists",
        ));
    }

    let id = crate::util::new_id();
    sqlx::query(if cfg!(feature = "postgres") {
        "INSERT INTO \"Folder\" (\"id\", \"name\", \"parentId\", \"ownerId\", \"isTrashed\", \"createdAt\", \"updatedAt\") \
         VALUES ($1, $2, $3, $4, false, $5::timestamptz, $6::timestamptz)"
    } else {
        "INSERT INTO Folder (id, name, parentId, ownerId, isTrashed, createdAt, updatedAt) \
         VALUES (?, ?, ?, ?, 0, ?, ?)"
    })
    .bind(&id)
    .bind(&name)
    .bind(parent_id.as_deref())
    .bind(&actor.owner_id)
    .bind(chrono::Utc::now())
    .bind(chrono::Utc::now())
    .execute(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;

    let row = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"id\", \"name\", \"parentId\", \"ownerId\", \"isTrashed\", \"createdAt\", \"updatedAt\" \
         FROM \"Folder\" WHERE \"id\" = $1"
    } else {
        "SELECT id, name, parentId, ownerId, isTrashed, createdAt, updatedAt \
         FROM Folder WHERE id = ?"
    })
    .bind(&id)
    .fetch_one(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;

    Ok(Json(json!({
        "success": true,
        "data": { "folder": serialize::folder_json(&row) }
    })))
}

/// `GET /api/folders/{folderId}` — + `parent: {id,name}|null` + `permission`.
#[utoipa::path(
    get,
    path = "/api/folders/{folderId}",
    tag = "files",
    security(("ravaa_session" = [])),
    responses(
        (status = 200, description = "Berhasil", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
        (status = 404, description = "Tidak ditemukan", body = Value),
    )
)]
pub async fn get(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(folder_id): Path<String>,
) -> ApiResult<Json<Value>> {
    let row = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"id\", \"name\", \"parentId\", \"ownerId\", \"isTrashed\", \"createdAt\", \"updatedAt\" \
         FROM \"Folder\" WHERE \"id\" = $1"
    } else {
        "SELECT id, name, parentId, ownerId, isTrashed, createdAt, updatedAt \
         FROM Folder WHERE id = ?"
    })
    .bind(&folder_id)
    .fetch_optional(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;
    let Some(row) = row else {
        return Err(ApiError::not_found("Folder not found"));
    };

    let perm = permission::folder_permission(&state, &user.id, Some(&folder_id))
        .await
        .map_err(ApiError::Sqlx)?;
    let Some(perm) = perm else {
        return Err(ApiError::forbidden("Access denied"));
    };

    // parent {id, name} (nested, hanya dua field).
    let parent: Option<Value> = match row.get::<Option<String>, _>("parentId") {
        Some(pid) => {
            let p = sqlx::query(if cfg!(feature = "postgres") {
                "SELECT \"id\", \"name\" FROM \"Folder\" WHERE \"id\" = $1"
            } else {
                "SELECT id, name FROM Folder WHERE id = ?"
            })
            .bind(&pid)
            .fetch_optional(&state.db)
            .await
            .map_err(ApiError::Sqlx)?;
            p.map(|r| json!({ "id": r.get::<String, _>("id"), "name": r.get::<String, _>("name") }))
        }
        None => None,
    };

    let mut folder = serialize::folder_json(&row);
    if let Value::Object(o) = &mut folder {
        o.insert("parent".into(), parent.unwrap_or(Value::Null));
    }

    Ok(Json(json!({
        "success": true,
        "data": { "folder": folder, "permission": perm.as_str() }
    })))
}

#[derive(Debug, Default, Deserialize)]
pub struct PatchBody {
    pub name: Option<String>,
}

/// `PATCH /api/folders/{folderId}` — **hanya pemilik** (rename).
#[utoipa::path(
    patch,
    path = "/api/folders/{folderId}",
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
pub async fn patch(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(folder_id): Path<String>,
    Json(body): Json<PatchBody>,
) -> ApiResult<Json<Value>> {
    let row = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"ownerId\" FROM \"Folder\" WHERE \"id\" = $1"
    } else {
        "SELECT ownerId FROM Folder WHERE id = ?"
    })
    .bind(&folder_id)
    .fetch_optional(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;
    let Some(row) = row else {
        return Err(ApiError::not_found("Folder not found"));
    };
    if row.get::<String, _>("ownerId") != user.id {
        return Err(ApiError::forbidden("Access denied"));
    }

    if let Some(name) = body.name {
        sqlx::query(if cfg!(feature = "postgres") {
            "UPDATE \"Folder\" SET \"name\" = $1, \"updatedAt\" = $2 WHERE \"id\" = $3"
        } else {
            "UPDATE Folder SET name = ?, updatedAt = ? WHERE id = ?"
        })
        .bind(&name)
        .bind(chrono::Utc::now())
        .bind(&folder_id)
        .execute(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
    }

    let updated = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"id\", \"name\", \"parentId\", \"ownerId\", \"isTrashed\", \"createdAt\", \"updatedAt\" \
         FROM \"Folder\" WHERE \"id\" = $1"
    } else {
        "SELECT id, name, parentId, ownerId, isTrashed, createdAt, updatedAt \
         FROM Folder WHERE id = ?"
    })
    .bind(&folder_id)
    .fetch_one(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;

    Ok(Json(json!({
        "success": true,
        "data": { "folder": serialize::folder_json(&updated) }
    })))
}

/// `DELETE /api/folders/{folderId}` — **hanya pemilik**; soft delete
/// (anak-anak disembunyikan oleh flag bendera masing-masing, ikut lama).
/// Respons: `{ "success": true }` tanpa data/message.
#[utoipa::path(
    delete,
    path = "/api/folders/{folderId}",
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
    Path(folder_id): Path<String>,
) -> ApiResult<Json<Value>> {
    let row = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"ownerId\" FROM \"Folder\" WHERE \"id\" = $1"
    } else {
        "SELECT ownerId FROM Folder WHERE id = ?"
    })
    .bind(&folder_id)
    .fetch_optional(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;
    let Some(row) = row else {
        return Err(ApiError::not_found("Folder not found"));
    };
    if row.get::<String, _>("ownerId") != user.id {
        return Err(ApiError::forbidden("Access denied"));
    }

    sqlx::query(if cfg!(feature = "postgres") {
        "UPDATE \"Folder\" SET \"isTrashed\" = true, \"updatedAt\" = $1 WHERE \"id\" = $2"
    } else {
        "UPDATE Folder SET isTrashed = 1, updatedAt = ? WHERE id = ?"
    })
    .bind(chrono::Utc::now())
    .bind(&folder_id)
    .execute(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;

    Ok(Json(json!({ "success": true })))
}
