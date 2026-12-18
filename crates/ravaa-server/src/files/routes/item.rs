//! `GET|PATCH|DELETE /api/files/{fileId}` — detail, edit (rename/star/trash/
//! move), dan hapus permanen.

use axum::{
    extract::{Path, State},
    Extension, Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::Row;

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::files::{content_index, lifecycle, permission, serialize};
use crate::state::AppState;

/// `GET /api/files/{fileId}` — owner / share file langsung / share folder.
#[utoipa::path(
    get,
    path = "/api/files/{fileId}",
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
    Path(file_id): Path<String>,
) -> ApiResult<Json<Value>> {
    let row = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"ownerId\", \"folderId\" FROM \"File\" WHERE \"id\" = $1"
    } else {
        "SELECT ownerId, folderId FROM File WHERE id = ?"
    })
    .bind(&file_id)
    .fetch_optional(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;
    let Some(row) = row else {
        return Err(ApiError::not_found("File not found"));
    };

    // Akses: pemilik, share file langsung, atau share folder (leluhur).
    let owner_id: String = row.get("ownerId");
    let mut access = owner_id == user.id;
    if !access {
        let direct = sqlx::query(if cfg!(feature = "postgres") {
            "SELECT id FROM \"Share\" WHERE \"shareableType\" = 'file' AND \"shareableId\" = $1 AND \"sharedWithId\" = $2 AND \"recipientRemovedAt\" IS NULL LIMIT 1"
        } else {
            "SELECT id FROM Share WHERE shareableType = 'file' AND shareableId = ? AND sharedWithId = ? AND recipientRemovedAt IS NULL LIMIT 1"
        })
        .bind(&file_id)
        .bind(&user.id)
        .fetch_optional(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
        access = direct.is_some();
    }
    if !access {
        let folder: Option<String> = row.get("folderId");
        access = match folder {
            Some(fid) => {
                let share_exists = sqlx::query(if cfg!(feature = "postgres") {
                    "SELECT id FROM \"Share\" WHERE \"shareableType\" = 'folder' AND \"shareableId\" = $1 AND \"sharedWithId\" = $2 AND \"recipientRemovedAt\" IS NULL LIMIT 1"
                } else {
                    "SELECT id FROM Share WHERE shareableType = 'folder' AND shareableId = ? AND sharedWithId = ? AND recipientRemovedAt IS NULL LIMIT 1"
                })
                .bind(&fid)
                .bind(&user.id)
                .fetch_optional(&state.db)
                .await
                .map_err(ApiError::Sqlx)?
                .is_some();
                share_exists
                    || permission::folder_or_ancestor_shared(&state, &fid, &user.id)
                        .await
                        .map_err(ApiError::Sqlx)?
            }
            // Tanpa folder & tanpa share langsung → 403 (bukan 404).
            None => false,
        };
    }
    if !access {
        return Err(ApiError::forbidden("Access denied"));
    }

    let full = fetch_file_row(&state, &file_id)
        .await?
        .ok_or_else(|| ApiError::not_found("File not found"))?;
    let can_edit = permission::can_edit_file(&state, &user.id, &file_id)
        .await
        .map_err(ApiError::Sqlx)?;

    Ok(Json(json!({
        "success": true,
        "data": { "file": full, "canEdit": can_edit }
    })))
}

#[derive(Debug, Default, Deserialize)]
pub struct PatchBody {
    pub name: Option<String>,
    #[serde(rename = "isStarred")]
    pub is_starred: Option<bool>,
    #[serde(rename = "isTrashed")]
    pub is_trashed: Option<bool>,
    #[serde(rename = "folderId")]
    pub folder_id: Option<Option<String>>,
}

/// `PATCH /api/files/{fileId}` — hanya field yang dikirim yang diterapkan.
#[utoipa::path(
    patch,
    path = "/api/files/{fileId}",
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
    Path(file_id): Path<String>,
    Json(body): Json<PatchBody>,
) -> ApiResult<Json<Value>> {
    let row = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"ownerId\" FROM \"File\" WHERE \"id\" = $1"
    } else {
        "SELECT ownerId FROM File WHERE id = ?"
    })
    .bind(&file_id)
    .fetch_optional(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;
    if row.is_none() {
        return Err(ApiError::not_found("File not found"));
    }
    let can_edit = permission::can_edit_file(&state, &user.id, &file_id)
        .await
        .map_err(ApiError::Sqlx)?;
    if !can_edit {
        return Err(ApiError::forbidden("Access denied"));
    }

    // Terapkan field yang ada (SET dinamis; urutan = urutan body di bawah).
    // Placeholder & identifier dibangun per-backend: `?` + kolom telanjang
    // (SQLite) vs `$n` + kolom ter-quote (PostgreSQL).
    let pg = cfg!(feature = "postgres");
    let mut binds: Vec<(&str, String)> = Vec::new(); // (kind, value) — bangun SQL manual
    let mut sql = String::from(if pg {
        "UPDATE \"File\" SET "
    } else {
        "UPDATE File SET "
    });
    let mut first = true;
    let mut n = 0usize;
    fn push(sql: &mut String, first: &mut bool, clause: &str) {
        if !*first {
            sql.push_str(", ");
        }
        *first = false;
        sql.push_str(clause);
    }
    // Placeholder berikutnya ($1, $2, … di PG; ? di SQLite).
    let mut next = || {
        n += 1;
        if pg {
            format!("${n}")
        } else {
            "?".to_string()
        }
    };
    if let Some(name) = &body.name {
        let ph = next();
        let clause = if pg {
            format!("\"name\" = {ph}")
        } else {
            format!("name = {ph}")
        };
        push(&mut sql, &mut first, &clause);
        binds.push(("name", name.clone()));
    }
    if let Some(star) = body.is_starred {
        let ph = next();
        let clause = if pg {
            format!("\"isStarred\" = {ph}")
        } else {
            format!("isStarred = {ph}")
        };
        push(&mut sql, &mut first, &clause);
        binds.push(("star", if star { "1" } else { "0" }.to_string()));
    }
    if let Some(trash) = body.is_trashed {
        let ph = next();
        let clause = if pg {
            format!("\"isTrashed\" = {ph}")
        } else {
            format!("isTrashed = {ph}")
        };
        push(&mut sql, &mut first, &clause);
        binds.push(("trash", if trash { "1" } else { "0" }.to_string()));
    }
    if let Some(folder) = &body.folder_id {
        let ph = next();
        let clause = if pg {
            format!("\"folderId\" = {ph}")
        } else {
            format!("folderId = {ph}")
        };
        push(&mut sql, &mut first, &clause);
        binds.push(("folder", folder.clone().unwrap_or_default()));
    }
    if first {
        // Tidak ada field → tetap kembalikan baris seperti lama (update kosong
        // Prisma tetap menyentuh updatedAt; kita ikuti: tanpa UPDATE sama sekali).
        let full = fetch_file_row(&state, &file_id)
            .await?
            .ok_or_else(|| ApiError::not_found("File not found"))?;
        return Ok(Json(json!({ "success": true, "data": { "file": full } })));
    }
    // updatedAt ikut diperbarui (@updatedAt Prisma).
    {
        let ph = next();
        let clause = if pg {
            format!("\"updatedAt\" = {ph}::timestamptz")
        } else {
            format!("updatedAt = {ph}")
        };
        push(&mut sql, &mut first, &clause);
    }
    {
        let ph = next();
        let clause = if pg {
            format!(" WHERE \"id\" = {ph}")
        } else {
            format!(" WHERE id = {ph}")
        };
        sql.push_str(&clause);
    }

    let mut q = sqlx::query(&sql);
    for (kind, val) in &binds {
        q = match *kind {
            "star" | "trash" => q.bind(val == "1"),
            "folder" => {
                if val.is_empty() {
                    q.bind(Option::<String>::None)
                } else {
                    q.bind(val)
                }
            }
            _ => q.bind(val),
        };
    }
    if pg {
        q = q.bind(chrono::Utc::now());
    } else {
        q = q.bind(crate::db::prisma_now());
    }
    q = q.bind(&file_id);
    q.execute(&state.db).await.map_err(ApiError::Sqlx)?;

    // Efek samping indeks konten — ikut kode lama (tanpa activity log).
    if body.is_trashed == Some(true) {
        content_index::remove_file_content_index(&state, &file_id).await;
    } else if body.is_trashed == Some(false) || body.name.is_some() {
        if let Some(full_row) = fetch_file_row_raw(&state, &file_id).await? {
            let fp: String = full_row.get("filePath");
            let nm: String = full_row.get("name");
            let mt: String = full_row.get("mimeType");
            let sz: i64 = full_row.get("fileSize");
            let input = content_index::FileIndexInput {
                id: &file_id,
                file_path: &fp,
                name: &nm,
                mime_type: &mt,
                file_size: sz,
            };
            let _ = content_index::index_file_content(&state, &input).await;
        }
    }

    let full = fetch_file_row(&state, &file_id)
        .await?
        .ok_or_else(|| ApiError::not_found("File not found"))?;
    Ok(Json(json!({ "success": true, "data": { "file": full } })))
}

/// `DELETE /api/files/{fileId}` — **hanya pemilik**; hapus permanen.
/// Respons: `{ "success": true }` saja (tanpa data/message — unik di antara
/// rute sukses lain, ikut kode lama).
#[utoipa::path(
    delete,
    path = "/api/files/{fileId}",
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
    Path(file_id): Path<String>,
) -> ApiResult<Json<Value>> {
    let row = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"ownerId\", \"filePath\", \"storageLocation\" FROM \"File\" WHERE \"id\" = $1"
    } else {
        "SELECT ownerId, filePath, storageLocation FROM File WHERE id = ?"
    })
    .bind(&file_id)
    .fetch_optional(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;
    let Some(row) = row else {
        return Err(ApiError::not_found("File not found"));
    };
    if row.get::<String, _>("ownerId") != user.id {
        return Err(ApiError::forbidden("Access denied"));
    }

    let file_path: String = row.get("filePath");
    let location: Option<String> = row.get("storageLocation");

    content_index::remove_file_content_index(&state, &file_id).await;
    lifecycle::delete_file_and_versions(&state, &file_id, &file_path, location.as_deref()).await;
    // FileVersion cascade via FK.
    sqlx::query(if cfg!(feature = "postgres") {
        "DELETE FROM \"File\" WHERE \"id\" = $1"
    } else {
        "DELETE FROM File WHERE id = ?"
    })
    .bind(&file_id)
    .execute(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;

    Ok(Json(json!({ "success": true })))
}

/// Baris File lengkap (JSON serialisasi Prisma) — helper bersama rute files.
pub async fn fetch_file_row(state: &AppState, file_id: &str) -> Result<Option<Value>, ApiError> {
    let row = fetch_file_row_raw(state, file_id).await?;
    Ok(row.as_ref().map(serialize::file_json))
}

#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
pub async fn fetch_file_row_raw(
    state: &AppState,
    file_id: &str,
) -> Result<Option<sqlx::sqlite::SqliteRow>, ApiError> {
    sqlx::query(
        "SELECT id, name, folderId, ownerId, filePath, storageLocation, mimeType, fileSize, \
                isStarred, isTrashed, contentHash, createdAt, updatedAt \
         FROM File WHERE id = ?",
    )
    .bind(file_id)
    .fetch_optional(&state.db)
    .await
    .map_err(ApiError::Sqlx)
}

#[cfg(feature = "postgres")]
pub async fn fetch_file_row_raw(
    state: &AppState,
    file_id: &str,
) -> Result<Option<sqlx::postgres::PgRow>, ApiError> {
    sqlx::query(
        "SELECT \"id\", \"name\", \"folderId\", \"ownerId\", \"filePath\", \"storageLocation\", \"mimeType\", \"fileSize\", \
                \"isStarred\", \"isTrashed\", \"contentHash\", \"createdAt\", \"updatedAt\" \
         FROM \"File\" WHERE \"id\" = $1",
    )
    .bind(file_id)
    .fetch_optional(&state.db)
    .await
    .map_err(ApiError::Sqlx)
}
