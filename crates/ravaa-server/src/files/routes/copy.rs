//! `POST /api/files/copy` — mirror `app/api/files/copy/route.ts`
//! (+ util `lib/copy.ts`).
//!
//! Quirk yang dipertahankan:
//! - item non-milik / trashed di-skip, bukan error; bila tak ada yang bisa
//!   disalin → 400 `"No copyable items found"`;
//! - kuota: `storageUsed + totalSalinan > storageLimit` → 400
//!   `"Storage limit exceeded"` (kolom `User.storageUsed` — yang memang
//!   stale/no-op di app lama);
//! - nama salinan `"nama - Copy.ext"` / `"nama - Copy (1).ext"` (dedupe
//!   per folder, folder TANPA filter isTrashed — ikut kode lama);
//! - salinan mendarat di **lokasi storage paling lega saat ini** (bukan
//!   lokasi asal) — `getBestStorageLocation()`;
//! - `contentHash` di-reuse (deteksi duplikat tak perlu hash ulang);
//! - folder disalin rekursif: file non-trashed, anak folder ikut walau
//!   trashed (tanpa filter — ikut kode lama);
//! - `updateUserStorage` lama no-op → tak dipanggil;
//! - error internal → 500 `"Internal server error"`.

use axum::extract::{Extension, Json, State};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::Row;

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::files::{content_index, storage};
use crate::state::AppState;

#[derive(Debug, Deserialize)]
pub struct CopyItem {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
}

#[derive(Debug, Deserialize)]
pub struct CopyBody {
    ids: Option<Vec<CopyItem>>,
}

/// `splitName(name)` — potong di titik terakhir bila `dot > 0`.
fn split_name(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(dot) if dot > 0 => (&name[..dot], &name[dot..]),
        _ => (name, ""),
    }
}

/// `generateCopyFileName(name, folderId, ownerId)` — loop sampe bebas.
async fn generate_copy_file_name(
    state: &AppState,
    name: &str,
    folder_id: Option<&str>,
    owner_id: &str,
) -> Result<String, ApiError> {
    let (base, ext) = split_name(name);
    let mut candidate = format!("{base} - Copy{ext}");
    let mut i = 1;
    loop {
        let row = sqlx::query(if cfg!(feature = "postgres") {
            "SELECT \"id\" FROM \"File\" \
             WHERE \"name\" = $1 AND \"folderId\" IS NOT DISTINCT FROM $2 AND \"ownerId\" = $3 AND \"isTrashed\" = false \
             LIMIT 1"
        } else {
            "SELECT id FROM File \
             WHERE name = ? AND folderId IS ? AND ownerId = ? AND isTrashed = 0 \
             LIMIT 1"
        })
        .bind(&candidate)
        .bind(folder_id)
        .bind(owner_id)
        .fetch_optional(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
        if row.is_none() {
            return Ok(candidate);
        }
        candidate = format!("{base} - Copy ({i}){ext}");
        i += 1;
    }
}

/// `generateCopyFolderName(name, parentId, ownerId)` — loop sampe bebas.
/// Quirk: TANPA filter isTrashed (folder trash saingan ikut dihitung).
async fn generate_copy_folder_name(
    state: &AppState,
    name: &str,
    parent_id: Option<&str>,
    owner_id: &str,
) -> Result<String, ApiError> {
    let mut candidate = format!("{name} - Copy");
    let mut i = 1;
    loop {
        let row = sqlx::query(if cfg!(feature = "postgres") {
            "SELECT \"id\" FROM \"Folder\" \
             WHERE \"name\" = $1 AND \"parentId\" IS NOT DISTINCT FROM $2 AND \"ownerId\" = $3 \
             LIMIT 1"
        } else {
            "SELECT id FROM Folder \
             WHERE name = ? AND parentId IS ? AND ownerId = ? \
             LIMIT 1"
        })
        .bind(&candidate)
        .bind(parent_id)
        .bind(owner_id)
        .fetch_optional(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
        if row.is_none() {
            return Ok(candidate);
        }
        candidate = format!("{name} - Copy ({i})");
        i += 1;
    }
}

/// `copyFileIntoFolder(file, targetFolderId)` — byte + baris + indeks.
/// File columns: 0=id, 1=name, 2=folderId, 3=ownerId, 4=filePath, 5=storageLocation, 6=mimeType, 7=fileSize, 8=isStarred, 9=isTrashed, 10=contentHash, 11=createdAt, 12=updatedAt
#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
async fn copy_file_into_folder(
    state: &AppState,
    row: &sqlx::sqlite::SqliteRow,
    target_folder: Option<&str>,
) -> Result<(), ApiError> {
    let name: String = row.try_get(1usize).ok().unwrap_or_default();
    let owner: String = row.try_get(3usize).ok().unwrap_or_default();
    let src_path: String = row.try_get(4usize).ok().unwrap_or_default();
    let src_loc: Option<String> = row.try_get(5usize).ok().flatten();
    let mime: String = row.try_get(6usize).ok().unwrap_or_default();
    let size: i64 = row.try_get(7usize).ok().unwrap_or(0);
    let hash: Option<String> = row.try_get(10usize).ok().flatten();
    copy_file_into_folder_impl(
        state,
        name,
        owner,
        src_path,
        src_loc,
        mime,
        size,
        hash,
        target_folder,
    )
    .await
}

#[cfg(feature = "postgres")]
async fn copy_file_into_folder(
    state: &AppState,
    row: &sqlx::postgres::PgRow,
    target_folder: Option<&str>,
) -> Result<(), ApiError> {
    let name: String = row.try_get(1usize).ok().unwrap_or_default();
    let owner: String = row.try_get(3usize).ok().unwrap_or_default();
    let src_path: String = row.try_get(4usize).ok().unwrap_or_default();
    let src_loc: Option<String> = row.try_get(5usize).ok().flatten();
    let mime: String = row.try_get(6usize).ok().unwrap_or_default();
    let size: i64 = row.try_get(7usize).ok().unwrap_or(0);
    let hash: Option<String> = row.try_get(10usize).ok().flatten();
    copy_file_into_folder_impl(
        state,
        name,
        owner,
        src_path,
        src_loc,
        mime,
        size,
        hash,
        target_folder,
    )
    .await
}

#[allow(clippy::too_many_arguments)] // parameter byte-copy memang banyak
async fn copy_file_into_folder_impl(
    state: &AppState,
    name: String,
    owner: String,
    src_path: String,
    src_loc: Option<String>,
    mime: String,
    size: i64,
    hash: Option<String>,
    target_folder: Option<&str>,
) -> Result<(), ApiError> {
    let copy_name = generate_copy_file_name(state, &name, target_folder, &owner).await?;
    let (target_loc, _) = storage::get_best_storage_location(state).await;
    let copy_path = storage::generate_stored_path(
        state,
        &owner,
        target_folder,
        &copy_name,
        target_loc.as_deref(),
    )
    .await
    .map_err(|e| ApiError::internal_leaky(format!("Internal server error: {e}")))?;

    // Salin byte: resolve masing-masing root (lokasi asal bisa berbeda).
    let from = storage::resolve_full_path(state, src_loc.as_deref(), &src_path)
        .await
        .map_err(|_| ApiError::internal_leaky("Internal server error"))?;
    let to = storage::resolve_full_path(state, target_loc.as_deref(), &copy_path)
        .await
        .map_err(|_| ApiError::internal_leaky("Internal server error"))?;
    if let Some(parent) = to.parent() {
        let _ = storage::mkdir_0700(parent);
    }
    tokio::fs::copy(&from, &to).await.map_err(|e| {
        tracing::error!(error = %e, "copy bytes");
        ApiError::internal_leaky("Internal server error")
    })?;

    let now = crate::db::prisma_now();
    let copy_id = crate::util::new_id();
    sqlx::query(if cfg!(feature = "postgres") {
        "INSERT INTO \"File\" (\"id\", \"name\", \"folderId\", \"ownerId\", \"filePath\", \"storageLocation\", \
         \"mimeType\", \"fileSize\", \"isStarred\", \"isTrashed\", \"contentHash\", \"createdAt\", \"updatedAt\") \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, false, false, $9, $10::timestamptz, $11::timestamptz)"
    } else {
        "INSERT INTO File (id, name, folderId, ownerId, filePath, storageLocation, \
         mimeType, fileSize, isStarred, isTrashed, contentHash, createdAt, updatedAt) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, 0, 0, ?, ?, ?)"
    })
    .bind(&copy_id)
    .bind(&copy_name)
    .bind(target_folder)
    .bind(&owner)
    .bind(&copy_path)
    .bind(target_loc.as_deref())
    .bind(&mime)
    .bind(size)
    .bind(&hash)
    .bind(&now)
    .bind(&now)
    .execute(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;

    content_index::index_file_content(
        state,
        &content_index::FileIndexInput {
            id: &copy_id,
            file_path: &copy_path,
            name: &copy_name,
            mime_type: &mime,
            file_size: size,
        },
    )
    .await;
    Ok(())
}

/// `sumFolderSize(folderId)` — rekursif, file aktif saja; anak folder tanpa
/// filter trashed (ikut kode lama).
async fn sum_folder_size(state: &AppState, folder_id: &str) -> Result<i64, ApiError> {
    let sum: i64 = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT COALESCE(SUM(\"fileSize\"), 0)::bigint AS s FROM \"File\" \
         WHERE \"folderId\" = $1 AND \"isTrashed\" = false"
    } else {
        "SELECT COALESCE(SUM(fileSize), 0) AS s FROM File \
         WHERE folderId = ? AND isTrashed = 0"
    })
    .bind(folder_id)
    .fetch_one(&state.db)
    .await
    .map_err(ApiError::Sqlx)?
    .get("s");
    let children = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"id\" FROM \"Folder\" WHERE \"parentId\" = $1"
    } else {
        "SELECT id FROM Folder WHERE parentId = ?"
    })
    .bind(folder_id)
    .fetch_all(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;
    let mut total = sum;
    for c in &children {
        let cid: String = c.get("id");
        total += Box::pin(sum_folder_size(state, &cid)).await?;
    }
    Ok(total)
}

/// `copyFolderTree(sourceId, newParentId, ownerId)` — rekursif.
async fn copy_folder_tree(
    state: &AppState,
    source_id: &str,
    new_parent: Option<&str>,
    owner_id: &str,
) -> Result<(), ApiError> {
    let source = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"id\", \"name\" FROM \"Folder\" WHERE \"id\" = $1"
    } else {
        "SELECT id, name FROM Folder WHERE id = ?"
    })
    .bind(source_id)
    .fetch_optional(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;
    let Some(source) = source else { return Ok(()) };
    let source_name: String = source.get("name");

    let copy_name = generate_copy_folder_name(state, &source_name, new_parent, owner_id).await?;
    let now = crate::db::prisma_now();
    let new_id = crate::util::new_id();
    sqlx::query(if cfg!(feature = "postgres") {
        "INSERT INTO \"Folder\" (\"id\", \"name\", \"parentId\", \"ownerId\", \"isTrashed\", \"createdAt\", \"updatedAt\") \
         VALUES ($1, $2, $3, $4, false, $5::timestamptz, $6::timestamptz)"
    } else {
        "INSERT INTO Folder (id, name, parentId, ownerId, isTrashed, createdAt, updatedAt) \
         VALUES (?, ?, ?, ?, 0, ?, ?)"
    })
    .bind(&new_id)
    .bind(&copy_name)
    .bind(new_parent)
    .bind(owner_id)
    .bind(&now)
    .bind(&now)
    .execute(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;

    // File non-trashed milik folder sumber.
    let files = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT * FROM \"File\" WHERE \"folderId\" = $1 AND \"isTrashed\" = false"
    } else {
        "SELECT * FROM File WHERE folderId = ? AND isTrashed = 0"
    })
    .bind(source_id)
    .fetch_all(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;
    for f in &files {
        copy_file_into_folder(state, f, Some(&new_id)).await?;
    }

    // Anak folder — quirk lama: tanpa filter isTrashed.
    let children = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"id\" FROM \"Folder\" WHERE \"parentId\" = $1"
    } else {
        "SELECT id FROM Folder WHERE parentId = ?"
    })
    .bind(source_id)
    .fetch_all(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;
    for c in &children {
        let cid: String = c.get("id");
        Box::pin(copy_folder_tree(state, &cid, Some(&new_id), owner_id)).await?;
    }
    Ok(())
}

/// `POST /api/files/copy`.
#[utoipa::path(
    post,
    path = "/api/files/copy",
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
pub async fn copy(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Json(body): Json<CopyBody>,
) -> ApiResult<Json<Value>> {
    let items = match body.ids.filter(|v| !v.is_empty()) {
        Some(v) => v,
        None => return Err(ApiError::bad_request("No items provided")),
    };

    // Kumpulkan item milik user, tak trashed; jumlahkan ukuran.
    #[cfg(all(feature = "sqlite", not(feature = "postgres")))]
    type FileRow = sqlx::sqlite::SqliteRow;
    #[cfg(feature = "postgres")]
    type FileRow = sqlx::postgres::PgRow;

    let mut files: Vec<FileRow> = Vec::new();
    let mut folders: Vec<(String, Option<String>)> = Vec::new();
    let mut copy_size: i64 = 0;
    for item in &items {
        match item.kind.as_str() {
            "file" => {
                let row = sqlx::query(if cfg!(feature = "postgres") {
                    "SELECT * FROM \"File\" WHERE \"id\" = $1 AND \"ownerId\" = $2 AND \"isTrashed\" = false"
                } else {
                    "SELECT * FROM File WHERE id = ? AND ownerId = ? AND isTrashed = 0"
                })
                .bind(&item.id)
                .bind(&user.id)
                .fetch_optional(&state.db)
                .await
                .map_err(ApiError::Sqlx)?;
                if let Some(r) = row {
                    copy_size += r.try_get::<i64, _>(7usize).ok().unwrap_or(0);
                    files.push(r);
                }
            }
            "folder" => {
                let row = sqlx::query(if cfg!(feature = "postgres") {
                    "SELECT \"id\", \"parentId\" FROM \"Folder\" WHERE \"id\" = $1 AND \"ownerId\" = $2 AND \"isTrashed\" = false"
                } else {
                    "SELECT id, parentId FROM Folder WHERE id = ? AND ownerId = ? AND isTrashed = 0"
                })
                .bind(&item.id)
                .bind(&user.id)
                .fetch_optional(&state.db)
                .await
                .map_err(ApiError::Sqlx)?;
                if let Some(r) = row {
                    let fid: String = r.get("id");
                    copy_size += sum_folder_size(&state, &fid).await?;
                    folders.push((fid, r.get::<Option<String>, _>("parentId")));
                }
            }
            _ => {}
        }
    }

    if files.is_empty() && folders.is_empty() {
        return Err(ApiError::bad_request("No copyable items found"));
    }

    // Kuota — kolom storageUsed (stale, ikut app lama).
    let row = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"storageLimit\", \"storageUsed\" FROM \"User\" WHERE \"id\" = $1"
    } else {
        "SELECT storageLimit, storageUsed FROM User WHERE id = ?"
    })
    .bind(&user.id)
    .fetch_one(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;
    let limit: i64 = row.get("storageLimit");
    let used: i64 = row.get("storageUsed");
    if used.saturating_add(copy_size) > limit {
        return Err(ApiError::bad_request("Storage limit exceeded"));
    }

    for f in &files {
        let folder: Option<String> = f.try_get(2usize).ok().flatten();
        copy_file_into_folder(&state, f, folder.as_deref()).await?;
    }
    for (fid, parent) in &folders {
        copy_folder_tree(&state, fid, parent.as_deref(), &user.id).await?;
    }

    Ok(Json(json!({
        "success": true,
        "data": { "copied": files.len() + folders.len() }
    })))
}
