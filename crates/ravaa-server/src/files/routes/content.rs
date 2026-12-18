//! `PUT /api/files/{fileId}/content` — mirror `app/api/files/[fileId]/content/route.ts`.
//!
//! Simpan teks (≤ 1 MB) dengan: guard izin (owner/editor ATAU share-token
//! "edit"), concurrency guard `updatedAt`, kuota delta, backup bytes lama
//! jadi FileVersion (path unik — versi tidak boleh menunjuk path aktif),
//! tulis atomik, prune maks 10 versi, rollback filesystem bila transaksi
//! DB gagal.

use axum::{
    body::Bytes,
    extract::{Path, Query, State},
    http::HeaderMap,
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::Row;

use crate::auth;
use crate::db::parse_dt;
use crate::error::{ApiError, ApiResult};
use crate::files::lifecycle::prune_old_versions;
use crate::files::permission::can_edit_file;
use crate::files::serialize::file_json;
#[cfg(feature = "postgres")]
use crate::files::serialize::pg_dt_str;
use crate::files::storage;
use crate::state::AppState;
use crate::util::new_id;

/// `MAX_TEXT_BYTES` route lama.
const MAX_TEXT_BYTES: usize = 1024 * 1024;

#[derive(Debug, Deserialize)]
pub struct ContentQuery {
    pub token: Option<String>,
}

#[utoipa::path(
    put,
    path = "/api/files/{fileId}/content",
    tag = "files",
    security(("ravaa_session" = [])),
    request_body = Value,
    responses(
        (status = 200, description = "Berhasil", body = Value),
        (status = 400, description = "Permintaan tidak valid", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
        (status = 403, description = "Ditolak: bukan pemilik/admin", body = Value),
        (status = 404, description = "Tidak ditemukan", body = Value),
    )
)]
pub async fn put(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(file_id): Path<String>,
    Query(q): Query<ContentQuery>,
    body_bytes: Bytes,
) -> ApiResult<Json<Value>> {
    // `request.json()` lama: body bukan JSON valid → throw → catch → 500.
    let body: Value = serde_json::from_slice(&body_bytes).map_err(|e| {
        tracing::error!(error = %e, "content: bad json");
        ApiError::internal_leaky("Internal server error")
    })?;
    let content = match body.get("content") {
        Some(Value::String(s)) => s.clone(),
        _ => {
            return Err(ApiError::bad_request("Content must be a string"));
        }
    };

    let byte_length = content.len(); // Rust String = UTF-8 bytes
    if byte_length > MAX_TEXT_BYTES {
        return Err(ApiError::payload_too_large(
            "Ukuran file melebihi batas 1 MB.",
        ));
    }

    // File harus ada (urutan lama: validasi body dulu, baru lookup file).
    let file_row = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT * FROM \"File\" WHERE \"id\" = $1"
    } else {
        "SELECT * FROM File WHERE id = ?"
    })
    .bind(&file_id)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "content: file lookup");
        ApiError::internal_leaky("Internal server error")
    })?;
    let Some(file_row) = file_row else {
        return Err(ApiError::not_found("File not found"));
    };

    // Izin: owner/editor via sesi, ATAU share token "edit" (tanpa cek
    // revokedAt — quirk identik route lama).
    let session = auth::user_from_headers(&state, &headers).await;
    let mut can_edit = match &session {
        Some(u) => can_edit_file(&state, &u.id, &file_id)
            .await
            .map_err(ApiError::Sqlx)?,
        None => false,
    };
    if !can_edit {
        if let Some(t) = q.token.as_deref().filter(|t| !t.is_empty()) {
            can_edit = can_edit_with_token(&state, t, &file_id)
                .await
                .map_err(ApiError::Sqlx)?;
        }
    }
    if !can_edit {
        return Err(ApiError::forbidden(
            "Anda tidak memiliki izin untuk mengedit file ini.",
        ));
    }

    // Concurrency guard: bila klien menyertakan updatedAt saat membuka file,
    // tolak bila file berubah sejak saat itu.
    if let Some(client_raw) = body.get("updatedAt").and_then(|v| v.as_str()) {
        if !client_raw.is_empty() {
            // updatedAt: TEXT di SQLite, TIMESTAMPTZ di PostgreSQL.
            #[cfg(not(feature = "postgres"))]
            let db_updated: String = file_row.get("updatedAt");
            #[cfg(feature = "postgres")]
            let db_updated: String = {
                let dt: chrono::DateTime<chrono::Utc> = file_row.get("updatedAt");
                pg_dt_str(dt)
            };
            if let (Some(client_ms), Some(db_ms)) = (
                parse_dt(client_raw).map(|d| d.timestamp_millis()),
                parse_dt(&db_updated).map(|d| d.timestamp_millis()),
            ) {
                if client_ms != db_ms {
                    return Err(ApiError::conflict(
                        "File telah berubah sejak Anda membukanya. Muat ulang file terlebih dahulu.",
                    ));
                }
            }
        }
    }

    // Kuota: hanya delta (newSize - oldSize) yang dihitung. Quirk: pemanggilan
    // `getServerAuth()` KEDUA — tanpa sesi (jalur token saja) → owner null →
    // cek kuota dilewati, persis route lama.
    let old_size: i64 = file_row.get("fileSize");
    let delta = byte_length as i64 - old_size;
    if delta > 0 {
        if let Some(u) = &session {
            let owner = sqlx::query(if cfg!(feature = "postgres") {
                "SELECT \"storageUsed\", \"storageLimit\" FROM \"User\" WHERE \"id\" = $1"
            } else {
                "SELECT storageUsed, storageLimit FROM User WHERE id = ?"
            })
            .bind(&u.id)
            .fetch_optional(&state.db)
            .await
            .map_err(|e| {
                tracing::error!(error = %e, "content: quota lookup");
                ApiError::internal_leaky("Internal server error")
            })?;
            if let Some(o) = owner {
                let used: i64 = o.get("storageUsed");
                let limit: i64 = o.get("storageLimit");
                if used + delta > limit {
                    return Err(ApiError::bad_request("Storage limit exceeded"));
                }
            }
        }
    }

    // Baca bytes SEBELUM menyentuh apa pun — bahan FileVersion + rollback.
    let file_path: String = file_row.get("filePath");
    let storage_location: Option<String> = file_row.get("storageLocation");
    let full_old = storage::resolve_full_path(&state, storage_location.as_deref(), &file_path)
        .await
        .map_err(|e| {
            tracing::error!(error = %e, "content: resolve path");
            ApiError::internal_leaky("File data is missing on disk")
        })?;
    let old_bytes = tokio::fs::read(&full_old).await.map_err(|e| {
        tracing::error!(error = %e, "content: read old bytes");
        ApiError::internal_leaky("File data is missing on disk")
    })?;

    // Versi harus di path SENDIRI — file aktif ditulis in-place, jadi versi
    // yang menunjuk path yang sama akan ikut berubah diam-diam.
    let owner_id: String = file_row.get("ownerId");
    let folder_id: Option<String> = file_row.get("folderId");
    let name: String = file_row.get("name");
    let version_rel = storage::generate_stored_path(
        &state,
        &owner_id,
        folder_id.as_deref(),
        &name,
        storage_location.as_deref(),
    )
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "content: version path");
        ApiError::internal_leaky("Internal server error")
    })?;
    let full_version =
        storage::resolve_full_path(&state, storage_location.as_deref(), &version_rel)
            .await
            .map_err(|e| {
                tracing::error!(error = %e, "content: resolve version path");
                ApiError::internal_leaky("Internal server error")
            })?;
    if let Err(e) = storage::write_file_atomic(&full_version, &old_bytes).await {
        tracing::error!(error = %e, "content: write version bytes");
        return Err(ApiError::internal_leaky("Internal server error"));
    }

    // Transaksi: insert versi → tulis bytes baru in-place → update baris
    // (fileSize/contentHash, @updatedAt bump) → prune maks 10 versi.
    // Waktu: String ISO (`prisma_now`) untuk kedua backend — SQL PG memakai
    // cast `$n::timestamptz` sehingga bind text diterima.
    let now = crate::db::prisma_now();
    let mut tx = state.db.begin().await.map_err(ApiError::Sqlx)?;
    let tx_result: Result<(), sqlx::Error> = async {
        sqlx::query(if cfg!(feature = "postgres") {
            "INSERT INTO \"FileVersion\" (\"id\", \"fileId\", \"filePath\", \"storageLocation\", \"fileSize\", \"mimeType\", \"createdAt\") \
             VALUES ($1, $2, $3, $4, $5, $6, $7::timestamptz)"
        } else {
            "INSERT INTO FileVersion (id, fileId, filePath, storageLocation, fileSize, mimeType, createdAt) \
             VALUES (?, ?, ?, ?, ?, ?, ?)"
        })
        .bind(new_id())
        .bind(&file_id)
        .bind(&version_rel)
        .bind(&storage_location)
        .bind(old_size)
        .bind(file_row.get::<String, _>("mimeType"))
        .bind(now.as_str())
        .execute(&mut *tx)
        .await?;

        // Bytes baru ditulis in-place (temp + rename) — di lama operasi fs
        // ini juga berada di dalam callback transaksi (tapi tetap non-atomik
        // terhadap DB; urutan dipertahankan).
        let full_new =
            storage::resolve_full_path(&state, storage_location.as_deref(), &file_path)
                .await
                .map_err(|e| sqlx::Error::Protocol(format!("resolve: {e}")))?;
        storage::write_file_atomic(&full_new, content.as_bytes())
            .await
            .map_err(|e| sqlx::Error::Protocol(format!("write: {e}")))?;

        sqlx::query(if cfg!(feature = "postgres") {
            "UPDATE \"File\" SET \"fileSize\" = $1, \"contentHash\" = NULL, \"updatedAt\" = $2::timestamptz WHERE \"id\" = $3"
        } else {
            "UPDATE File SET fileSize = ?, contentHash = NULL, updatedAt = ? WHERE id = ?"
        })
        .bind(byte_length as i64)
        .bind(now)
        .bind(&file_id)
        .execute(&mut *tx)
        .await?;

        prune_old_versions(&state, &mut tx, &file_id).await?;
        Ok(())
    }
    .await;

    if let Err(e) = tx_result {
        // DB gagal setelah bytes terganti → kembalikan bytes lama supaya
        // filesystem dan DB tetap sinkron + hapus salinan versi yatim.
        let _ = tokio::fs::remove_file(&full_version).await;
        if let Err(e2) = storage::write_file_atomic(&full_old, &old_bytes).await {
            // Best effort — bytes di disk boleh baru, DB tetap menunjuk path
            // yang sama sehingga tetap terbaca.
            tracing::warn!(error = %e2, "content: rollback restore failed");
        }
        tracing::error!(error = %e, "content: transaction failed");
        return Err(ApiError::internal_leaky("Internal server error"));
    }
    tx.commit().await.map_err(ApiError::Sqlx)?;

    // `updateUserStorage(ownerId)` — no-op (quirk lama: kolom storageUsed
    // memang tidak pernah dihitung ulang di sini).

    // Balas dengan baris file terbaru (sanitizeBigInt → file_json).
    let updated = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT * FROM \"File\" WHERE \"id\" = $1"
    } else {
        "SELECT * FROM File WHERE id = ?"
    })
    .bind(&file_id)
    .fetch_one(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "content: refetch");
        ApiError::internal_leaky("Internal server error")
    })?;
    Ok(Json(
        json!({ "success": true, "data": { "file": file_json(&updated) } }),
    ))
}

/// `canEditWithToken(token, fileId)` — share harus `permission = "edit"`,
/// belum expired, target = file ini ATAU folder yang (ber)isi file ini.
/// `revokedAt` TIDAK dicek (quirk identik route lama).
async fn can_edit_with_token(
    state: &AppState,
    token: &str,
    file_id: &str,
) -> Result<bool, sqlx::Error> {
    let row = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"permission\", \"shareableType\", \"shareableId\", \"expiresAt\" FROM \"Share\" WHERE \"shareToken\" = $1"
    } else {
        "SELECT permission, shareableType, shareableId, expiresAt FROM Share WHERE shareToken = ?"
    })
    .bind(token)
    .fetch_optional(&state.db)
    .await?;
    let Some(r) = row else {
        return Ok(false);
    };
    if r.get::<String, _>("permission") != "edit" {
        return Ok(false);
    }
    // expiresAt: TEXT di SQLite, TIMESTAMPTZ di PostgreSQL.
    #[cfg(not(feature = "postgres"))]
    let exp: Option<String> = r.get("expiresAt");
    #[cfg(feature = "postgres")]
    let exp: Option<String> = r
        .get::<Option<chrono::DateTime<chrono::Utc>>, _>("expiresAt")
        .map(pg_dt_str);
    if let Some(exp) = exp {
        if let Some(exp_dt) = parse_dt(&exp) {
            if exp_dt < chrono::Utc::now() {
                return Ok(false);
            }
        }
    }
    let st: String = r.get("shareableType");
    let sid: String = r.get("shareableId");
    if st == "file" && sid == file_id {
        return Ok(true);
    }
    if st == "folder" {
        return is_file_inside_folder(state, file_id, &sid).await;
    }
    Ok(false)
}

/// Apakah `file_id` berada di dalam subpohon `folder_id` (naik ke parent).
/// Dipakai juga oleh rute WOPI (share-folder → file di dalamnya).
pub(crate) async fn is_file_inside_folder(
    state: &AppState,
    file_id: &str,
    folder_id: &str,
) -> Result<bool, sqlx::Error> {
    let file = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"folderId\" FROM \"File\" WHERE \"id\" = $1"
    } else {
        "SELECT folderId FROM File WHERE id = ?"
    })
    .bind(file_id)
    .fetch_optional(&state.db)
    .await?;
    let Some(file) = file else {
        return Ok(false);
    };
    let Some(first) = file.get::<Option<String>, _>("folderId") else {
        return Ok(false);
    };
    let mut current = Some(first);
    while let Some(cur) = current {
        if cur == folder_id {
            return Ok(true);
        }
        let parent = sqlx::query(if cfg!(feature = "postgres") {
            "SELECT \"parentId\" FROM \"Folder\" WHERE \"id\" = $1"
        } else {
            "SELECT parentId FROM Folder WHERE id = ?"
        })
        .bind(&cur)
        .fetch_optional(&state.db)
        .await?;
        current = parent.and_then(|p| p.get::<Option<String>, _>("parentId"));
    }
    Ok(false)
}
