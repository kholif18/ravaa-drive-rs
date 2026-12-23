//! `POST /api/files/upload-folder` — mirror `app/api/files/upload-folder/route.ts`.
//!
//! Upload batch folder drag-and-drop: satu request membawa banyak file +
//! path relatifnya (`files[]` + `paths[]`), pohon folder tujuan dibuat
//! otomatis (`findOrCreateFolder` per segmen), dan konflik nama ditangani
//! sekali untuk seluruh batch lewat `mode`:
//! - tanpa mode → 409 `conflict.name` (nama **leaf**, bukan mentah —
//!   berbeda dari route upload single yang memakai nama mentah);
//! - `overwrite` → byte lama jadi `FileVersion` (max 10), baris diupdate;
//! - `keep-both` → nama unik `name (1).ext`, file baru tanpa versi;
//! - `skip` → konflik dilewati (0 byte ditulis, delta 0).
//!
//! Quirk yang dipertahankan:
//! - `getServerAuth()` KEDUA untuk kuota → tanpa sesi (termasuk jalur
//!   `?token=` anonymous) → 404 `"User not found"`;
//! - kuota dihitung dari **sesi** user (bukan pemilik tree) — delta
//!   pre-pass; folder tujuan bisa tercipta walau batch akhirnya 409/400
//!   (side-effect `ensureFolderStructure` di pre-pass);
//! - `updateUserStorage(ownerId)` = no-op (kolom tak dihitung ulang);
//! - **tanpa** `logActivity` (route upload single mencatat, ini tidak);
//! - `mimeType = file.type || "application/octet-stream"`;
//! - `contentHash = NULL` saat overwrite.

use axum::{
    extract::{Multipart, Query, State},
    http::HeaderMap,
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::Row;
use std::path::PathBuf;

use crate::error::{ApiError, ApiResult};
use crate::files::routes::{resolve_actor, upload::spool_to_temp};
use crate::files::{content_index, lifecycle, naming, serialize, storage};
use crate::state::AppState;

#[derive(Debug, Default, Deserialize)]
pub struct UploadFolderQuery {
    pub token: Option<String>,
}

/// `findOrCreateFolder(name, parentId, ownerId)` — ambil bila sudah ada,
/// buat bila belum.
async fn find_or_create_folder(
    state: &AppState,
    name: &str,
    parent_id: Option<&str>,
    owner_id: &str,
) -> ApiResult<String> {
    let existing = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"id\" FROM \"Folder\" WHERE \"name\" = $1 AND \"parentId\" IS NOT DISTINCT FROM $2 AND \"ownerId\" = $3 AND \"isTrashed\" = false LIMIT 1"
    } else {
        "SELECT id FROM Folder WHERE name = ? AND parentId IS ? AND ownerId = ? AND isTrashed = 0 LIMIT 1"
    })
    .bind(name)
    .bind(parent_id)
    .bind(owner_id)
    .fetch_optional(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;
    if let Some(r) = existing {
        return Ok(r.get::<String, _>("id"));
    }

    let id = crate::util::new_id();
    let now = crate::db::prisma_now();
    sqlx::query(if cfg!(feature = "postgres") {
        "INSERT INTO \"Folder\" (\"id\", \"name\", \"parentId\", \"ownerId\", \"isTrashed\", \"createdAt\", \"updatedAt\") \
         VALUES ($1, $2, $3, $4, false, $5::timestamptz, $6::timestamptz)"
    } else {
        "INSERT INTO Folder (id, name, parentId, ownerId, isTrashed, createdAt, updatedAt) \
         VALUES (?, ?, ?, ?, 0, ?, ?)"
    })
    .bind(&id)
    .bind(name)
    .bind(parent_id)
    .bind(owner_id)
    .bind(&now)
    .bind(&now)
    .execute(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;
    Ok(id)
}

/// `ensureFolderStructure(relativePath, rootFolderId, ownerId)` — bangun
/// rantai folder dari segmen path (tanpa elemen terakhir = nama file).
/// `relativePath` tanpa `/` → langsung root.
async fn ensure_folder_structure(
    state: &AppState,
    relative_path: &str,
    root_folder_id: Option<&str>,
    owner_id: &str,
) -> ApiResult<Option<String>> {
    let parts: Vec<&str> = relative_path.split('/').collect();
    let folder_parts = &parts[..parts.len().saturating_sub(1)];
    if folder_parts.is_empty() {
        return Ok(root_folder_id.map(str::to_string));
    }

    let mut current = root_folder_id.map(str::to_string);
    for part in folder_parts {
        if part.is_empty() {
            continue;
        }
        let next = find_or_create_folder(state, part, current.as_deref(), owner_id).await?;
        current = Some(next);
    }
    Ok(current)
}

/// Leaf dari path: segmen terakhir non-kosong; fallback ke nama file mentah
/// (`relativePath.split("/").pop() || file.name.split("/").pop() ||
/// file.name`).
fn leaf_name(relative_path: &str, raw_name: &str) -> String {
    relative_path
        .rsplit('/')
        .find(|s| !s.is_empty())
        .or_else(|| raw_name.rsplit('/').find(|s| !s.is_empty()))
        .unwrap_or(raw_name)
        .to_string()
}

#[utoipa::path(
    post,
    path = "/api/files/upload-folder",
    tag = "files",
    security(("ravaa_session" = [])),
    responses(
        (status = 200, description = "Berhasil", body = Value),
        (status = 400, description = "Permintaan tidak valid", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
        (status = 403, description = "Ditolak: bukan pemilik/admin", body = Value),
    )
)]
pub async fn post(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<UploadFolderQuery>,
    mut multipart: Multipart,
) -> ApiResult<Json<Value>> {
    // ── 1. Parse — file di-stream ke temp (hemat RAM, pola upload.rs) ──
    let mut files: Vec<(String, Option<String>, PathBuf, i64)> = Vec::new();
    let mut paths: Vec<String> = Vec::new();
    let mut dirs: Vec<String> = Vec::new();
    let mut root_folder: Option<String> = None;
    let mut mode: Option<String> = None;

    while let Some(mut field) = multipart
        .next_field()
        .await
        .map_err(|e| ApiError::bad_request(format!("multipart: {e}")))?
    {
        let name = field.name().map(|s| s.to_string()).unwrap_or_default();
        match name.as_str() {
            "files" => {
                let info = spool_to_temp(&state, &mut field).await?;
                files.push(info);
            }
            "paths" => {
                if let Ok(t) = field.text().await {
                    paths.push(t);
                }
            }
            "rootFolderId" => {
                if let Ok(t) = field.text().await {
                    if !t.is_empty() && t != "null" {
                        root_folder = Some(t);
                    }
                }
            }
            "mode" => {
                if let Ok(t) = field.text().await {
                    if !t.is_empty() {
                        mode = Some(t);
                    }
                }
            }
            // Direktori kosong yang ikut ter-drag: JSON array path relatif.
            "dirs" => {
                if let Ok(t) = field.text().await {
                    if let Ok(mut v) = serde_json::from_str::<Vec<String>>(&t) {
                        dirs.append(&mut v);
                    }
                }
            }
            _ => {}
        }
    }

    let cleanup_all = |files: &[(String, Option<String>, PathBuf, i64)]| {
        let temps: Vec<PathBuf> = files.iter().map(|f| f.2.clone()).collect();
        tokio::spawn(async move {
            for t in temps {
                let _ = tokio::fs::remove_file(t).await;
            }
        });
    };

    if files.is_empty() && dirs.is_empty() {
        return Err(ApiError::bad_request("No files provided"));
    }

    // ── 2. Izin — token share ATAU sesi (mirror getOwnerUserId) ────────
    let actor = resolve_actor(
        &state,
        &headers,
        q.token.as_deref(),
        root_folder.as_deref(),
        "You don't have permission to upload to this folder",
    )
    .await;
    let actor = match actor {
        Ok(a) => a,
        Err(e) => {
            cleanup_all(&files);
            return Err(e);
        }
    };
    let owner_id = actor.owner_id;

    // ── 3. Kuota — getServerAuth() KEDUA; null → 404 (quirk) ───────────
    let quota_user = match crate::auth::user_from_headers(&state, &headers).await {
        Some(u) => u,
        None => {
            cleanup_all(&files);
            return Err(ApiError::not_found("User not found"));
        }
    };

    // Direktori kosong dibuat lebih dulu (placeholder `__dir__` sebagai
    // segmen terakhir agar ensure_folder_structure membuat rantainya
    // penuh termasuk direktori itu sendiri). Idempoten per batch.
    for dir in &dirs {
        let dir = dir.trim_matches('/');
        if dir.is_empty() {
            continue;
        }
        let probe = format!("{dir}/__dir__");
        ensure_folder_structure(&state, &probe, root_folder.as_deref(), &owner_id)
            .await
            .inspect_err(|_| {
                cleanup_all(&files);
            })?;
    }

    // ── 4. Pre-pass: ensureFolderStructure + deteksi konflik + delta ────
    // (folder tujuan bisa tercipta walau batch akhirnya ditolak — quirk)
    let mut storage_delta: i64 = 0;
    for (i, (raw_name, _, _, size)) in files.iter().enumerate() {
        let rel = paths
            .get(i)
            .filter(|p| !p.is_empty())
            .cloned()
            .unwrap_or_else(|| raw_name.clone());
        let target = ensure_folder_structure(&state, &rel, root_folder.as_deref(), &owner_id)
            .await
            .inspect_err(|_| {
                cleanup_all(&files);
            })?;
        let leaf = leaf_name(&rel, raw_name);

        let existing = sqlx::query(if cfg!(feature = "postgres") {
            "SELECT \"id\", \"fileSize\" FROM \"File\" \
             WHERE \"name\" = $1 AND \"folderId\" IS NOT DISTINCT FROM $2 AND \"ownerId\" = $3 AND \"isTrashed\" = false LIMIT 1"
        } else {
            "SELECT id, fileSize FROM File \
             WHERE name = ? AND folderId IS ? AND ownerId = ? AND isTrashed = 0 LIMIT 1"
        })
        .bind(&leaf)
        .bind(target.as_deref())
        .bind(&owner_id)
        .fetch_optional(&state.db)
        .await
        .inspect_err(|_| {
            cleanup_all(&files);
        })?;

        if existing.is_some() && mode.is_none() {
            cleanup_all(&files);
            return Err(ApiError::ConflictExtra(
                "File already exists".into(),
                json!({ "conflict": { "name": leaf } }),
            ));
        }

        storage_delta += match (&existing, mode.as_deref()) {
            (Some(_), Some("keep-both")) => *size,
            (Some(_), Some("skip")) => 0,
            (Some(r), _) => *size - r.get::<i64, _>("fileSize"),
            (None, _) => *size,
        };
    }

    if quota_user.storage_used + storage_delta > quota_user.storage_limit {
        cleanup_all(&files);
        return Err(ApiError::bad_request("Storage limit exceeded"));
    }

    // ── 5. Eksekusi kedua ──────────────────────────────────────────────
    let mut created: Vec<Value> = Vec::new();
    for (i, (raw_name, content_type, temp_path, file_size)) in files.into_iter().enumerate() {
        let cleanup_one = |p: PathBuf| {
            tokio::spawn(async move {
                let _ = tokio::fs::remove_file(p).await;
            });
        };

        let rel = paths
            .get(i)
            .filter(|p| !p.is_empty())
            .cloned()
            .unwrap_or_else(|| raw_name.clone());
        let target = ensure_folder_structure(&state, &rel, root_folder.as_deref(), &owner_id)
            .await
            .inspect_err(|_| {
                cleanup_one(temp_path.clone());
            })?;
        let leaf = leaf_name(&rel, &raw_name);

        let existing = sqlx::query(if cfg!(feature = "postgres") {
            "SELECT \"id\", \"filePath\", \"storageLocation\", \"mimeType\", \"fileSize\" FROM \"File\" \
             WHERE \"name\" = $1 AND \"folderId\" IS NOT DISTINCT FROM $2 AND \"ownerId\" = $3 AND \"isTrashed\" = false LIMIT 1"
        } else {
            "SELECT id, filePath, storageLocation, mimeType, fileSize FROM File \
             WHERE name = ? AND folderId IS ? AND ownerId = ? AND isTrashed = 0 LIMIT 1"
        })
        .bind(&leaf)
        .bind(target.as_deref())
        .bind(&owner_id)
        .fetch_optional(&state.db)
        .await
        .inspect_err(|_| {
            cleanup_one(temp_path.clone());
        })?;

        // skip: konflik ditinggalkan apa adanya (0 byte ditulis).
        if existing.is_some() && mode.as_deref() == Some("skip") {
            cleanup_one(temp_path);
            continue;
        }

        // Lokasi tujuan (free terbesar) + path final.
        let (loc_id, _root) = storage::get_best_storage_location(&state).await;
        let final_name = if existing.is_some() && mode.as_deref() == Some("keep-both") {
            naming::generate_unique_file_name(&state, &leaf, target.as_deref(), &owner_id)
                .await
                .inspect_err(|_| {
                    cleanup_one(temp_path.clone());
                })?
        } else {
            leaf.clone()
        };
        let rel_path = storage::generate_stored_path(
            &state,
            &owner_id,
            target.as_deref(),
            &final_name,
            loc_id.as_deref(),
        )
        .await
        .map_err(|e| {
            cleanup_one(temp_path.clone());
            ApiError::internal(e)
        })?;
        if let Err(e) =
            storage::put_from_path(&state, loc_id.as_deref(), &rel_path, &temp_path).await
        {
            cleanup_one(temp_path.clone());
            return Err(ApiError::internal(format!("move final: {e}")));
        }

        let mime = content_type
            .filter(|m| !m.is_empty())
            .unwrap_or_else(|| "application/octet-stream".to_string());
        let now = crate::db::prisma_now();

        let row = if let Some(ex) = existing {
            let ex_id: String = ex.get("id");
            if mode.as_deref() == Some("keep-both") {
                // Nama unik — file baru tanpa versi.
                drop(ex);
                let id = crate::util::new_id();
                sqlx::query(if cfg!(feature = "postgres") {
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
                .bind(target.as_deref())
                .bind(&owner_id)
                .bind(&rel_path)
                .bind(loc_id.as_deref())
                .bind(&mime)
                .bind(file_size)
                .bind(&now)
                .bind(&now)
                .execute(&state.db)
                .await
                .map_err(|e| {
                    // Cleanup byte baru di jalur gagal (best-effort;
                    // spawn karena closure map_err sinkron).
                    let st = state.clone();
                    let rel_c = rel_path.clone();
                    let loc_c = loc_id.clone();
                    tokio::spawn(async move {
                        storage::delete_file_bytes(&st, &rel_c, loc_c.as_deref()).await;
                    });
                    cleanup_one(temp_path.clone());
                    ApiError::Sqlx(e)
                })?;
                Some(id)
            } else {
                // overwrite — byte LAMA jadi versi (path sendiri), baris
                // diupdate in-place, prune maks 10.
                let tx_result: Result<(), ApiError> = async {
                    let mut tx = state.db.begin().await.map_err(ApiError::Sqlx)?;
                    sqlx::query(if cfg!(feature = "postgres") {
                        "INSERT INTO \"FileVersion\" (\"id\", \"fileId\", \"filePath\", \"storageLocation\", \"fileSize\", \"mimeType\", \"createdAt\") \
                         VALUES ($1, $2, $3, $4, $5, $6, $7::timestamptz)"
                    } else {
                        "INSERT INTO FileVersion (id, fileId, filePath, storageLocation, fileSize, mimeType, createdAt) \
                         VALUES (?, ?, ?, ?, ?, ?, ?)"
                    })
                    .bind(crate::util::new_id())
                    .bind(&ex_id)
                    .bind(ex.get::<String, _>("filePath"))
                    .bind(ex.get::<Option<String>, _>("storageLocation"))
                    .bind(ex.get::<i64, _>("fileSize"))
                    .bind(ex.get::<String, _>("mimeType"))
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
                    .bind(&ex_id)
                    .execute(&mut *tx)
                    .await
                    .map_err(ApiError::Sqlx)?;

                    lifecycle::prune_old_versions(&state, &mut tx, &ex_id)
                        .await
                        .map_err(ApiError::Sqlx)?;
                    tx.commit().await.map_err(ApiError::Sqlx)?;
                    Ok(())
                }
                .await;

                if let Err(e) = tx_result {
                    storage::delete_file_bytes(&state, &rel_path, loc_id.as_deref()).await;
                    cleanup_one(temp_path.clone());
                    return Err(e);
                }
                Some(ex_id)
            }
        } else {
            let id = crate::util::new_id();
            sqlx::query(if cfg!(feature = "postgres") {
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
            .bind(target.as_deref())
            .bind(&owner_id)
            .bind(&rel_path)
            .bind(loc_id.as_deref())
            .bind(&mime)
            .bind(file_size)
            .bind(&now)
            .bind(&now)
            .execute(&state.db)
            .await
            .map_err(|e| {
                let st = state.clone();
                let rel_c = rel_path.clone();
                let loc_c = loc_id.clone();
                tokio::spawn(async move {
                    storage::delete_file_bytes(&st, &rel_c, loc_c.as_deref()).await;
                });
                cleanup_one(temp_path.clone());
                ApiError::Sqlx(e)
            })?;
            Some(id)
        };

        // Indeks konten (fire-and-forget) — tanpa activity (quirk lama).
        if let Some(id) = &row {
            if let Ok(Some(r)) = super::item::fetch_file_row_raw(&state, id).await {
                let fp: String = r.get("filePath");
                let nm: String = r.get("name");
                let mt: String = r.get("mimeType");
                let sz: i64 = r.get("fileSize");
                let _ = content_index::index_file_content(
                    &state,
                    &content_index::FileIndexInput {
                        id,
                        file_path: &fp,
                        name: &nm,
                        mime_type: &mt,
                        file_size: sz,
                    },
                )
                .await;
            }
            if let Ok(Some(r)) = super::item::fetch_file_row_raw(&state, id).await {
                created.push(serialize::file_json(&r));
            }
        }
    }

    // `updateUserStorage(ownerId)` — no-op (quirk: kolom tak dihitung ulang).

    Ok(Json(json!({
        "success": true,
        "data": { "filesCount": created.len(), "files": created }
    })))
}
