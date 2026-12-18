//! `POST /api/files/upload` — upload multipart satu kali.
//!
//! Quirk yang dipertahankan:
//! - `409 conflict.name` memakai **nama mentah** (berkomentar `/`), bukan
//!   leaf yang sudah dibersihkan;
//! - branch `overwrite` mengembalikan `versioned: true` tapi **tanpa**
//!   `logActivity`; branch keep-both & file baru mencatat activity;
//! - kuota dibaca dari sesi (bukan pemilik folder) — persis lama;
//! - `mimeType = file.type || "application/octet-stream"`.

use axum::{
    extract::{Multipart, Query, State},
    http::HeaderMap,
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::Row;

use crate::activity::{self, ActivityEvent};
use crate::error::{ApiError, ApiResult};
use crate::files::{content_index, lifecycle, naming, routes::resolve_actor, serialize, storage};
use crate::state::AppState;

#[derive(Debug, Default, Deserialize)]
pub struct UploadQuery {
    pub token: Option<String>,
    #[serde(rename = "folderId")]
    pub folder_id: Option<String>,
    pub mode: Option<String>,
}

/// Stream satu field multipart ke file sementara; kembalikan (nama mentah,
/// content-type, path sementara, ukuran).
pub(crate) async fn spool_to_temp(
    state: &AppState,
    field: &mut axum::extract::multipart::Field<'_>,
) -> Result<(String, Option<String>, std::path::PathBuf, i64), ApiError> {
    let raw_name = field
        .file_name()
        .map(|s| s.to_string())
        .unwrap_or_else(|| "file".to_string());
    let content_type = field.content_type().map(|s| s.to_string());

    let dir = &state.config.upload_dir;
    tokio::fs::create_dir_all(dir)
        .await
        .map_err(|e| ApiError::internal(format!("mkdir upload: {e}")))?;
    let temp = dir.join(format!(
        ".up-{}-{}",
        std::process::id(),
        crate::util::new_id()
    ));

    #[cfg(unix)]
    let mut file = {
        tokio::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temp)
            .await
            .map_err(|e| ApiError::internal(format!("open temp: {e}")))?
    };
    #[cfg(not(unix))]
    let mut file = tokio::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)
        .await
        .map_err(|e| ApiError::internal(format!("open temp: {e}")))?;

    let mut size: i64 = 0;
    while let Some(chunk) = field
        .chunk()
        .await
        .map_err(|e| ApiError::internal(format!("multipart: {e}")))?
    {
        size += chunk.len() as i64;
        tokio::io::AsyncWriteExt::write_all(&mut file, &chunk)
            .await
            .map_err(|e| ApiError::internal(format!("write temp: {e}")))?;
    }
    // Flush dulu — tulisan `tokio::fs::File` buffered; rename berikutnya
    // membawa inode yang sama tapi pembaca segera bisa melihat data parsial.
    tokio::io::AsyncWriteExt::flush(&mut file)
        .await
        .map_err(|e| ApiError::internal(format!("flush temp: {e}")))?;
    drop(file);
    Ok((raw_name, content_type, temp, size))
}

/// Pindahkan temp → tujuan; fallback copy bila lintas perangkat (EXDEV).
pub(crate) async fn move_or_copy(
    src: &std::path::Path,
    dst: &std::path::Path,
) -> Result<(), ApiError> {
    match tokio::fs::rename(src, dst).await {
        Ok(()) => Ok(()),
        Err(_) => {
            tokio::fs::copy(src, dst)
                .await
                .map_err(|e| ApiError::internal(format!("copy final: {e}")))?;
            let _ = tokio::fs::remove_file(src).await;
            Ok(())
        }
    }
}

#[utoipa::path(
    post,
    path = "/api/files/upload",
    tag = "files",
    security(("ravaa_session" = [])),
    responses(
        (status = 200, description = "Berhasil", body = Value),
        (status = 400, description = "Permintaan tidak valid", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
        (status = 403, description = "Ditolak: bukan pemilik/admin", body = Value),
        (status = 413, description = "File melebihi kuota/batas ukuran", body = Value),
    )
)]
pub async fn upload(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<UploadQuery>,
    mut multipart: Multipart,
) -> ApiResult<Json<Value>> {
    // 1. parse semua field — file di-stream ke temp (hemat RAM).
    let mut temp_info: Option<(String, Option<String>, std::path::PathBuf, i64)> = None;
    let mut form_folder: Option<String> = None;
    let mut form_mode: Option<String> = None;

    while let Some(mut field) = multipart
        .next_field()
        .await
        .map_err(|e| ApiError::bad_request(format!("multipart: {e}")))?
    {
        let name = field.name().map(|s| s.to_string()).unwrap_or_default();
        if name == "file" {
            temp_info = Some(spool_to_temp(&state, &mut field).await?);
        } else if name == "folderId" {
            form_folder = field
                .text()
                .await
                .ok()
                .filter(|s| !s.is_empty() && s != "null");
        } else if name == "mode" {
            form_mode = field.text().await.ok();
        }
    }

    let Some((raw_name, content_type, temp_path, file_size)) = temp_info else {
        return Err(ApiError::bad_request("No file provided"));
    };
    // leaf: nama setelah "/" terakhir (nama mentah dipertahankan utk 409)
    let name = raw_name.rsplit('/').next().unwrap_or(&raw_name).to_string();

    let folder_id =
        form_folder.or_else(|| q.folder_id.clone().filter(|f| !f.is_empty() && f != "null"));
    let mode = form_mode.as_deref().or(q.mode.as_deref());

    let cleanup_temp = |path: std::path::PathBuf| async move {
        let _ = tokio::fs::remove_file(path).await;
    };

    // 2. izin (token share ATAU sesi) — pesan khas rute upload.
    let actor = resolve_actor(
        &state,
        &headers,
        q.token.as_deref(),
        folder_id.as_deref(),
        "You don't have permission to upload to this folder",
    )
    .await;
    let actor = match actor {
        Ok(a) => a,
        Err(e) => {
            cleanup_temp(temp_path).await;
            return Err(e);
        }
    };

    // 3. kuota — getServerAuth() kedua; null → 404 "User not found".
    let quota_user = match crate::auth::user_from_headers(&state, &headers).await {
        Some(u) => u,
        None => {
            cleanup_temp(temp_path).await;
            return Err(ApiError::not_found("User not found"));
        }
    };

    // 4. deteksi konflik nama (owner + folder, non-trashed)
    let existing = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"id\", \"fileSize\" FROM \"File\" \
         WHERE \"name\" = $1 AND \"folderId\" IS NOT DISTINCT FROM $2 AND \"ownerId\" = $3 AND \"isTrashed\" = false LIMIT 1"
    } else {
        "SELECT id, fileSize FROM File \
         WHERE name = ? AND folderId IS ? AND ownerId = ? AND isTrashed = 0 LIMIT 1"
    })
    .bind(&name)
    .bind(folder_id.as_deref())
    .bind(&actor.owner_id)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| {
        let p = temp_path.clone();
        tokio::spawn(async move {
            let _ = tokio::fs::remove_file(p).await;
        });
        ApiError::Sqlx(e)
    });

    let existing = match existing {
        Ok(r) => r,
        Err(e) => {
            cleanup_temp(temp_path).await;
            return Err(e);
        }
    };

    // 4a. konflik tanpa mode → 409 (conflict.name = NAMA MENTAH, quirks)
    if existing.is_some() && mode.is_none() {
        cleanup_temp(temp_path).await;
        return Err(ApiError::ConflictExtra(
            "File already exists".into(),
            json!({ "conflict": { "name": raw_name } }),
        ));
    }

    let is_overwrite = existing.is_some() && mode == Some("overwrite");
    let existing_size: i64 = existing
        .as_ref()
        .and_then(|r| r.get::<i64, _>("fileSize").into())
        .unwrap_or(0);

    // 4b. kuota (sesi): overwrite → used - lama + baru; lainnya → used + baru
    let projected = if is_overwrite {
        quota_user.storage_used - existing_size + file_size
    } else {
        quota_user.storage_used + file_size
    };
    if projected > quota_user.storage_limit {
        cleanup_temp(temp_path).await;
        return Err(ApiError::bad_request("Storage limit exceeded"));
    }

    // 5. nama final (keep-both → dedup "name (1).ext"; baru → leaf apa adanya)
    let final_name = if existing.is_some() && mode == Some("keep-both") {
        match naming::generate_unique_file_name(
            &state,
            &name,
            folder_id.as_deref(),
            &actor.owner_id,
        )
        .await
        {
            Ok(n) => n,
            Err(e) => {
                cleanup_temp(temp_path).await;
                return Err(ApiError::Sqlx(e));
            }
        }
    } else {
        name.clone()
    };

    // 6. lokasi tujuan (free terbesar) + path final
    let (loc_id, _root) = storage::get_best_storage_location(&state).await;
    let rel_path = match storage::generate_stored_path(
        &state,
        &actor.owner_id,
        folder_id.as_deref(),
        &final_name,
        loc_id.as_deref(),
    )
    .await
    {
        Ok(p) => p,
        Err(e) => {
            cleanup_temp(temp_path).await;
            return Err(ApiError::internal(e));
        }
    };
    let full_path = match storage::resolve_full_path(&state, loc_id.as_deref(), &rel_path).await {
        Ok(p) => p,
        Err(e) => {
            cleanup_temp(temp_path).await;
            return Err(ApiError::internal(e));
        }
    };
    if let Err(e) = move_or_copy(&temp_path, &full_path).await {
        cleanup_temp(temp_path).await;
        return Err(e);
    }

    let mime = content_type
        .clone()
        .filter(|m| !m.is_empty())
        .unwrap_or_else(|| "application/octet-stream".to_string());
    let now = crate::db::prisma_now();

    // 7a. overwrite — transaksi: versi lama → update baris → prune (max 10)
    if is_overwrite {
        let file_id = existing.as_ref().unwrap().get::<String, _>("id");
        let tx_result: Result<(), ApiError> = async {
            let mut tx = state.db.begin().await.map_err(ApiError::Sqlx)?;
            // baris versi = bytes LAMA (filePath lama ikut tersimpan)
            let old = sqlx::query(if cfg!(feature = "postgres") {
                "SELECT \"filePath\", \"storageLocation\", \"fileSize\", \"mimeType\" FROM \"File\" WHERE \"id\" = $1"
            } else {
                "SELECT filePath, storageLocation, fileSize, mimeType FROM File WHERE id = ?"
            })
            .bind(&file_id)
            .fetch_one(&mut *tx)
            .await
            .map_err(ApiError::Sqlx)?;
            sqlx::query(if cfg!(feature = "postgres") {
                "INSERT INTO \"FileVersion\" (\"id\", \"fileId\", \"filePath\", \"storageLocation\", \"fileSize\", \"mimeType\", \"createdAt\") \
                 VALUES ($1, $2, $3, $4, $5, $6, $7::timestamptz)"
            } else {
                "INSERT INTO FileVersion (id, fileId, filePath, storageLocation, fileSize, mimeType, createdAt) \
                 VALUES (?, ?, ?, ?, ?, ?, ?)"
            })
            .bind(crate::util::new_id())
            .bind(&file_id)
            .bind(old.get::<String, _>("filePath"))
            .bind(old.get::<Option<String>, _>("storageLocation"))
            .bind(old.get::<i64, _>("fileSize"))
            .bind(old.get::<String, _>("mimeType"))
            .bind(&now)
            .execute(&mut *tx)
            .await
            .map_err(ApiError::Sqlx)?;

            sqlx::query(if cfg!(feature = "postgres") {
                "UPDATE \"File\" SET \"filePath\" = $1, \"storageLocation\" = $2, \"mimeType\" = $3, \"fileSize\" = $4, \
                 \"contentHash\" = NULL, \"updatedAt\" = $5::timestamptz WHERE \"id\" = $6"
            } else {
                "UPDATE File SET filePath = ?, storageLocation = ?, mimeType = ?, fileSize = ?, \
                 contentHash = NULL, updatedAt = ? WHERE id = ?"
            })
            .bind(&rel_path)
            .bind(loc_id.as_deref())
            .bind(&mime)
            .bind(file_size)
            .bind(&now)
            .bind(&file_id)
            .execute(&mut *tx)
            .await
            .map_err(ApiError::Sqlx)?;

            lifecycle::prune_old_versions(&state, &mut tx, &file_id)
                .await
                .map_err(ApiError::Sqlx)?;
            tx.commit().await.map_err(ApiError::Sqlx)?;
            Ok(())
        }
        .await;

        if let Err(e) = tx_result {
            let _ = tokio::fs::remove_file(&full_path).await;
            return Err(e);
        }

        // indeks konten hasil overwrite (activity TIDAK dicatat — ikut lama)
        if let Ok(Some(row)) = super::item::fetch_file_row_raw(&state, &file_id).await {
            let fp: String = row.get("filePath");
            let nm: String = row.get("name");
            let mt: String = row.get("mimeType");
            let sz: i64 = row.get("fileSize");
            let _ = content_index::index_file_content(
                &state,
                &content_index::FileIndexInput {
                    id: &file_id,
                    file_path: &fp,
                    name: &nm,
                    mime_type: &mt,
                    file_size: sz,
                },
            )
            .await;
        }

        let row = super::item::fetch_file_row_raw(&state, &file_id)
            .await?
            .ok_or_else(|| ApiError::internal("row hilang"))?;
        return Ok(Json(json!({
            "success": true,
            "data": { "file": serialize::file_json(&row), "versioned": true }
        })));
    }

    // 7b. file baru / keep-both
    let id = crate::util::new_id();
    let insert = sqlx::query(if cfg!(feature = "postgres") {
        "INSERT INTO \"File\" (\"id\", \"name\", \"folderId\", \"ownerId\", \"filePath\", \"storageLocation\", \"mimeType\", \
         \"fileSize\", \"isStarred\", \"isTrashed\", \"contentHash\", \"createdAt\", \"updatedAt\") \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, false, false, NULL, $9::timestamptz, $10::timestamptz)"
    } else {
        "INSERT INTO File (id, name, folderId, ownerId, filePath, storageLocation, mimeType, \
         fileSize, isStarred, isTrashed, contentHash, createdAt, updatedAt) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, 0, 0, NULL, ?, ?)"
    })
    .bind(&id)
    .bind(&final_name)
    .bind(folder_id.as_deref())
    .bind(&actor.owner_id)
    .bind(&rel_path)
    .bind(loc_id.as_deref())
    .bind(&mime)
    .bind(file_size)
    .bind(&now)
    .bind(&now)
    .execute(&state.db)
    .await;

    if let Err(e) = insert {
        let _ = tokio::fs::remove_file(&full_path).await;
        return Err(ApiError::Sqlx(e));
    }

    // indeks + activity (branch keep-both & baru saja)
    if let Ok(Some(row)) = super::item::fetch_file_row_raw(&state, &id).await {
        let fp: String = row.get("filePath");
        let nm: String = row.get("name");
        let mt: String = row.get("mimeType");
        let sz: i64 = row.get("fileSize");
        let _ = content_index::index_file_content(
            &state,
            &content_index::FileIndexInput {
                id: &id,
                file_path: &fp,
                name: &nm,
                mime_type: &mt,
                file_size: sz,
            },
        )
        .await;

        activity::log(
            &state,
            ActivityEvent {
                user_id: quota_user.id.clone(),
                action: "upload".into(),
                target_type: "file".into(),
                target_id: Some(id.clone()),
                target_name: Some(final_name.clone()),
                details: None,
            },
        );

        return Ok(Json(json!({
            "success": true,
            "data": { "file": serialize::file_json(&row), "versioned": false }
        })));
    }
    Err(ApiError::internal("row hilang setelah insert"))
}
