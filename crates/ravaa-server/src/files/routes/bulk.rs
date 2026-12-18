//! `POST /api/files/bulk-delete`, `/bulk-move`, `/bulk-share` — mirror
//! `app/api/files/bulk-*/route.ts`.
//!
//! Quirk yang dipertahankan:
//! - `ids` kosong / bukan array → 400 `"No items provided"`;
//! - **hitungan `deleted`/`moved`/`shared` memakai panjang array klasifikasi
//!   awal**, bukan jumlah baris yang benar-benar ter-update (folder milik
//!   user lain tetap dihitung walau `updateMany`-nya menyentuh 0 baris);
//! - bulk-delete: folder **hanya milik user** yang di-trash (editor share
//!   tak bisa), file via `canEditFile` (owner + editor), index konten file
//!   ikut dihapus;
//! - bulk-move: folder trashed tak ikut terklasifikasi; file milik orang
//!   lain hanya boleh pindah dalam pohon owner yang sama (tak bisa ke root);
//!   cek "folder into itself" **sebelum** "into own subfolder";
//! - bulk-share: email wajib, share dengan diri → 400, re-share yang pernah
//!   dihapus penerima → re-aktivasi (`recipientRemovedAt = null`, TANPA
//!   menghitung `shared`), sudah ada & aktif → diabaikan;
//! - semua error internal → 500 dengan pesan spesifik per route.

use axum::extract::{Extension, Json, State};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::Row;

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::files::{content_index, permission};
use crate::state::AppState;
use crate::util;

/// `isFolderDescendant(folderId, ancestorId)` — naik rantai parent
/// (cap 100, identik loop `depth < 100` lama).
async fn is_folder_descendant(
    state: &AppState,
    folder_id: &str,
    ancestor_id: &str,
) -> Result<bool, sqlx::Error> {
    let mut current: Option<String> = Some(folder_id.to_string());
    let mut depth = 0;
    while let Some(id) = current {
        if depth >= 100 {
            break;
        }
        if id == ancestor_id {
            return Ok(true);
        }
        let row = sqlx::query(if cfg!(feature = "postgres") {
            "SELECT \"parentId\" FROM \"Folder\" WHERE \"id\" = $1"
        } else {
            "SELECT parentId FROM Folder WHERE id = ?"
        })
        .bind(&id)
        .fetch_optional(&state.db)
        .await?;
        let Some(row) = row else {
            return Ok(false);
        };
        current = row.get::<Option<String>, _>("parentId");
        depth += 1;
    }
    Ok(false)
}

/// Klasifikasi `ids` → (fileIds, folderIds). File menang bila id tabrakan.
/// Quirk: folder ikut walau trashed (beda bulk-move).
async fn classify(
    state: &AppState,
    ids: &[String],
) -> Result<(Vec<String>, Vec<String>), ApiError> {
    let mut file_ids = Vec::new();
    let mut folder_ids = Vec::new();
    for id in ids {
        let is_file = sqlx::query(if cfg!(feature = "postgres") {
            "SELECT \"id\" FROM \"File\" WHERE \"id\" = $1"
        } else {
            "SELECT id FROM File WHERE id = ?"
        })
        .bind(id)
        .fetch_optional(&state.db)
        .await
        .map_err(ApiError::Sqlx)?
        .is_some();
        if is_file {
            file_ids.push(id.clone());
            continue;
        }
        let is_folder = sqlx::query(if cfg!(feature = "postgres") {
            "SELECT \"id\" FROM \"Folder\" WHERE \"id\" = $1"
        } else {
            "SELECT id FROM Folder WHERE id = ?"
        })
        .bind(id)
        .fetch_optional(&state.db)
        .await
        .map_err(ApiError::Sqlx)?
        .is_some();
        if is_folder {
            folder_ids.push(id.clone());
        }
    }
    Ok((file_ids, folder_ids))
}

fn ids_body(body: &Value) -> Result<Vec<String>, ApiError> {
    match body.get("ids").and_then(Value::as_array) {
        Some(arr) if !arr.is_empty() => Ok(arr
            .iter()
            .map(|v| v.as_str().unwrap_or_default().to_string())
            .collect()),
        _ => Err(ApiError::bad_request("No items provided")),
    }
}

/// `POST /api/files/bulk-delete`.
#[utoipa::path(
    post,
    path = "/api/files/bulk-delete",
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
pub async fn bulk_delete(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Json(body): Json<Value>,
) -> ApiResult<Json<Value>> {
    let ids = ids_body(&body)?;
    let (file_ids, folder_ids) = classify(&state, &ids).await?;

    // File → trash bila owner ATAU editor share (view-only di-skip).
    let mut trashed_file_ids: Vec<String> = Vec::new();
    for id in &file_ids {
        if permission::can_edit_file(&state, &user.id, id)
            .await
            .map_err(ApiError::Sqlx)?
        {
            trashed_file_ids.push(id.clone());
        }
    }
    if !trashed_file_ids.is_empty() {
        let json = serde_json::to_string(&trashed_file_ids).unwrap_or_else(|_| "[]".into());
        sqlx::query(if cfg!(feature = "postgres") {
            "UPDATE \"File\" SET \"isTrashed\" = true \
             WHERE \"id\" IN (SELECT json_array_elements_text($1::json))"
        } else {
            "UPDATE File SET isTrashed = 1 \
             WHERE id IN (SELECT value FROM json_each(?))"
        })
        .bind(&json)
        .execute(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
        // File trash harus keluar dari indeks pencarian.
        content_index::remove_file_content_index_many(&state, &trashed_file_ids).await;
    }

    // Folder → trash hanya milik user (editor share tak bisa).
    if !folder_ids.is_empty() {
        let json = serde_json::to_string(&folder_ids).unwrap_or_else(|_| "[]".into());
        sqlx::query(if cfg!(feature = "postgres") {
            "UPDATE \"Folder\" SET \"isTrashed\" = true \
             WHERE \"id\" IN (SELECT json_array_elements_text($1::json)) AND \"ownerId\" = $2"
        } else {
            "UPDATE Folder SET isTrashed = 1 \
             WHERE id IN (SELECT value FROM json_each(?)) AND ownerId = ?"
        })
        .bind(&json)
        .bind(&user.id)
        .execute(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
    }

    let deleted = trashed_file_ids.len() + folder_ids.len();
    crate::activity::log(
        &state,
        crate::activity::ActivityEvent {
            user_id: user.id.clone(),
            action: "trash".into(),
            target_type: "file".into(),
            target_id: None,
            target_name: Some(format!("{deleted} items")),
            details: None,
        },
    );
    Ok(Json(
        json!({ "success": true, "data": { "deleted": deleted } }),
    ))
}

#[derive(Debug, Deserialize)]
pub struct MoveBody {
    ids: Option<Vec<String>>,
    #[serde(rename = "folderId")]
    folder_id: Option<String>,
}

/// `POST /api/files/bulk-move`.
#[utoipa::path(
    post,
    path = "/api/files/bulk-move",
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
pub async fn bulk_move(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Json(body): Json<MoveBody>,
) -> ApiResult<Json<Value>> {
    let ids = match body.ids.filter(|v| !v.is_empty()) {
        Some(v) => v,
        None => return Err(ApiError::bad_request("No items provided")),
    };
    let target = body.folder_id.as_deref();

    // Klasifikasi: file apa adanya; folder hanya yang tak trashed.
    let mut file_ids: Vec<String> = Vec::new();
    let mut folder_ids_owned: Vec<String> = Vec::new();
    for id in &ids {
        let file = sqlx::query(if cfg!(feature = "postgres") {
            "SELECT \"id\" FROM \"File\" WHERE \"id\" = $1"
        } else {
            "SELECT id FROM File WHERE id = ?"
        })
        .bind(id)
        .fetch_optional(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
        if file.is_some() {
            file_ids.push(id.clone());
            continue;
        }
        let folder = sqlx::query(if cfg!(feature = "postgres") {
            "SELECT \"id\", \"isTrashed\" FROM \"Folder\" WHERE \"id\" = $1"
        } else {
            "SELECT id, isTrashed FROM Folder WHERE id = ?"
        })
        .bind(id)
        .fetch_optional(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
        if let Some(f) = folder {
            if !f.get::<bool, _>("isTrashed") {
                folder_ids_owned.push(id.clone());
            }
        }
    }

    // File — owner + editor; aturan target (lihat modul docs).
    let mut moveable: Vec<String> = Vec::new();
    for id in &file_ids {
        let row = sqlx::query(if cfg!(feature = "postgres") {
            "SELECT \"ownerId\", \"isTrashed\" FROM \"File\" WHERE \"id\" = $1"
        } else {
            "SELECT ownerId, isTrashed FROM File WHERE id = ?"
        })
        .bind(id)
        .fetch_optional(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
        let Some(row) = row else { continue };
        if row.get::<bool, _>("isTrashed") {
            continue; // trashed tak bisa dipindah
        }
        if !permission::can_edit_file(&state, &user.id, id)
            .await
            .map_err(ApiError::Sqlx)?
        {
            continue;
        }
        let owner: String = row.get("ownerId");
        if owner != user.id {
            // File orang lain — target wajib pohon owner yang sama.
            let Some(target_id) = target else { continue };
            let t = sqlx::query(if cfg!(feature = "postgres") {
                "SELECT \"ownerId\" FROM \"Folder\" WHERE \"id\" = $1"
            } else {
                "SELECT ownerId FROM Folder WHERE id = ?"
            })
            .bind(target_id)
            .fetch_optional(&state.db)
            .await
            .map_err(ApiError::Sqlx)?;
            match t {
                Some(t) if t.get::<String, _>("ownerId") == owner => {}
                _ => continue,
            }
        } else if let Some(target_id) = target {
            // File sendiri — target harus owner/edit.
            let p = permission::folder_permission(&state, &user.id, Some(target_id))
                .await
                .map_err(ApiError::Sqlx)?;
            if !matches!(
                p,
                Some(permission::Permission::Owner) | Some(permission::Permission::Edit)
            ) {
                continue;
            }
        }
        moveable.push(id.clone());
    }

    if !moveable.is_empty() {
        let json = serde_json::to_string(&moveable).unwrap_or_else(|_| "[]".into());
        sqlx::query(if cfg!(feature = "postgres") {
            "UPDATE \"File\" SET \"folderId\" = $1 \
             WHERE \"id\" IN (SELECT json_array_elements_text($2::json))"
        } else {
            "UPDATE File SET folderId = ? \
             WHERE id IN (SELECT value FROM json_each(?))"
        })
        .bind(target)
        .bind(&json)
        .execute(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
    }

    // Folder — owner saja; cek self/subfolder dulu (urutan identik lama).
    if !folder_ids_owned.is_empty() {
        if let Some(t) = target {
            if folder_ids_owned.iter().any(|f| f == t) {
                return Err(ApiError::bad_request("Cannot move a folder into itself"));
            }
            for id in &folder_ids_owned {
                if is_folder_descendant(&state, t, id)
                    .await
                    .map_err(ApiError::Sqlx)?
                {
                    return Err(ApiError::bad_request(
                        "Cannot move a folder into its own subfolder",
                    ));
                }
            }
        }
        let json = serde_json::to_string(&folder_ids_owned).unwrap_or_else(|_| "[]".into());
        sqlx::query(if cfg!(feature = "postgres") {
            "UPDATE \"Folder\" SET \"parentId\" = $1 \
             WHERE \"id\" IN (SELECT json_array_elements_text($2::json)) AND \"ownerId\" = $3"
        } else {
            "UPDATE Folder SET parentId = ? \
             WHERE id IN (SELECT value FROM json_each(?)) AND ownerId = ?"
        })
        .bind(target)
        .bind(&json)
        .bind(&user.id)
        .execute(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
    }

    let moved = moveable.len() + folder_ids_owned.len();
    Ok(Json(json!({
        "success": true,
        "data": { "moved": moved, "targetFolderId": target }
    })))
}

#[derive(Debug, Deserialize)]
pub struct ShareBody {
    ids: Option<Vec<String>>,
    email: Option<String>,
    permission: Option<String>,
}

/// `POST /api/files/bulk-share`.
#[utoipa::path(
    post,
    path = "/api/files/bulk-share",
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
pub async fn bulk_share(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Json(body): Json<ShareBody>,
) -> ApiResult<Json<Value>> {
    let ids = match body.ids.filter(|v| !v.is_empty()) {
        Some(v) => v,
        None => return Err(ApiError::bad_request("No items provided")),
    };
    let email = match body.email.filter(|e| !e.is_empty()) {
        Some(e) => e,
        None => return Err(ApiError::bad_request("Email is required")),
    };

    let target = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"id\", \"email\", \"fullName\" FROM \"User\" WHERE \"email\" = $1"
    } else {
        "SELECT id, email, fullName FROM User WHERE email = ?"
    })
    .bind(&email)
    .fetch_optional(&state.db)
    .await
    .map_err(ApiError::Sqlx)?
    .ok_or_else(|| ApiError::not_found("User not found"))?;
    let target_id: String = target.get("id");
    if target_id == user.id {
        return Err(ApiError::bad_request("Cannot share with yourself"));
    }
    let permission_str = body.permission.as_deref().unwrap_or("view");

    let mut shared_count = 0i64;
    for id in &ids {
        // File — hanya milik user.
        let file = sqlx::query(if cfg!(feature = "postgres") {
            "SELECT \"id\" FROM \"File\" WHERE \"id\" = $1 AND \"ownerId\" = $2"
        } else {
            "SELECT id FROM File WHERE id = ? AND ownerId = ?"
        })
        .bind(id)
        .bind(&user.id)
        .fetch_optional(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
        if file.is_some() {
            shared_count +=
                upsert_email_share(&state, "file", id, &user.id, &target_id, permission_str)
                    .await?;
            continue;
        }
        // Folder — hanya milik user.
        let folder = sqlx::query(if cfg!(feature = "postgres") {
            "SELECT \"id\" FROM \"Folder\" WHERE \"id\" = $1 AND \"ownerId\" = $2"
        } else {
            "SELECT id FROM Folder WHERE id = ? AND ownerId = ?"
        })
        .bind(id)
        .bind(&user.id)
        .fetch_optional(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
        if folder.is_some() {
            shared_count +=
                upsert_email_share(&state, "folder", id, &user.id, &target_id, permission_str)
                    .await?;
        }
    }

    Ok(Json(json!({
        "success": true,
        "data": {
            "shared": shared_count,
            "targetUser": {
                "email": target.get::<String, _>("email"),
                "fullName": target.get::<String, _>("fullName"),
            }
        }
    })))
}

/// Bagian loop bulk-share: share baru → 1, re-aktivasi → 0, sudah aktif → 0.
async fn upsert_email_share(
    state: &AppState,
    shareable_type: &str,
    shareable_id: &str,
    shared_by: &str,
    shared_with: &str,
    permission_str: &str,
) -> Result<i64, ApiError> {
    let existing = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"id\", \"recipientRemovedAt\" FROM \"Share\" \
         WHERE \"shareableType\" = $1 AND \"shareableId\" = $2 AND \"sharedWithId\" = $3 \
         LIMIT 1"
    } else {
        "SELECT id, recipientRemovedAt FROM Share \
         WHERE shareableType = ? AND shareableId = ? AND sharedWithId = ? \
         LIMIT 1"
    })
    .bind(shareable_type)
    .bind(shareable_id)
    .bind(shared_with)
    .fetch_optional(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;

    match existing {
        None => {
            let now = crate::db::prisma_now();
            sqlx::query(if cfg!(feature = "postgres") {
                "INSERT INTO \"Share\" (\"id\", \"shareableType\", \"shareableId\", \"sharedById\", \"sharedWithId\", \
                 \"permission\", \"createdAt\", \"updatedAt\") VALUES ($1, $2, $3, $4, $5, $6, $7::timestamptz, $8::timestamptz)"
            } else {
                "INSERT INTO Share (id, shareableType, shareableId, sharedById, sharedWithId, \
                 permission, createdAt, updatedAt) VALUES (?, ?, ?, ?, ?, ?, ?, ?)"
            })
            .bind(util::new_id())
            .bind(shareable_type)
            .bind(shareable_id)
            .bind(shared_by)
            .bind(shared_with)
            .bind(permission_str)
            .bind(&now)
            .bind(&now)
            .execute(&state.db)
            .await
            .map_err(ApiError::Sqlx)?;
            Ok(1)
        }
        Some(row) if row.get::<Option<String>, _>("recipientRemovedAt").is_some() => {
            // Penerima pernah menghapus → re-aktivasi, tak dihitung.
            sqlx::query(if cfg!(feature = "postgres") {
                "UPDATE \"Share\" SET \"recipientRemovedAt\" = NULL WHERE \"id\" = $1"
            } else {
                "UPDATE Share SET recipientRemovedAt = NULL WHERE id = ?"
            })
            .bind(row.get::<String, _>("id"))
            .execute(&state.db)
            .await
            .map_err(ApiError::Sqlx)?;
            Ok(0)
        }
        Some(_) => Ok(0), // sudah ada & aktif — diabaikan
    }
}
