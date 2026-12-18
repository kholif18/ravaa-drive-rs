//! Versi file — mirror `app/api/files/[fileId]/versions/*`.
//!
//! - `GET /api/files/{fileId}/versions` — `canEditFile` dulu (403), file +
//!   semua versi (`createdAt DESC`, tanpa limit), `canDeleteVersions` =
//!   pemilik;
//! - `POST /api/files/{fileId}/versions/{versionId}` — restore: pindahkan
//!   byte versi ke path aktif (lokasi versi), byte lama → baris versi
//!   baru, hapus baris versi lama, update File (`contentHash = NULL`),
//!   `pruneOldVersions` (max 10) — semua dalam satu transaksi; lalu
//!   re-index konten. Total byte tak berubah → kuota tak dihitung ulang;
//! - **Penyimpangan sadar**: FE (lama & Rust) memanggil
//!   `POST /versions/{versionId}/restore` yang TIDAK ADA di repo lama
//!   (tombol restore lama = 404). Kedua path dipetakan ke handler yang
//!   sama agar fitur berfungsi; path asli lama tetap disediakan;
//! - `DELETE /api/files/{fileId}/versions/{versionId}` — pemilik saja
//!   (tanpa `canEditFile`), hapus baris + bytes;
//! - `GET .../download` — `canEditFile`, nama `<base>-<tanggal-UTC>.<ext>`
//!   (quirk `lastIndexOf(".") > 0`), mime versi,
//!   `Cache-Control: private, no-store`;
//! - semua error internal → 500 `"Internal server error"`.

use axum::extract::{Extension, Path, State};
use axum::http::{header, HeaderValue};
use axum::response::Response;
use serde_json::{json, Value};
use sqlx::Row;

use crate::auth::AuthUser;
use crate::db::parse_dt;
use crate::error::{ApiError, ApiResult};
use crate::files::content_index::{self, FileIndexInput};
use crate::files::lifecycle;
use crate::files::permission::can_edit_file;
use crate::files::routes::bytes::{encode_uri_component_char, mime_value, stream};
#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
use crate::files::serialize::dt_to_iso;
#[cfg(feature = "postgres")]
use crate::files::serialize::pg_dt_str;
use crate::files::serialize::{file_json, version_json};
use crate::files::storage;
use crate::state::AppState;

/// `GET /api/files/{fileId}/versions`.
#[utoipa::path(
    get,
    path = "/api/files/{fileId}/versions",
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
) -> ApiResult<Json> {
    if !can_edit_file(&state, &user.id, &file_id)
        .await
        .map_err(ApiError::Sqlx)?
    {
        return Err(ApiError::forbidden("Access denied"));
    }

    // Promise.all lama — dua query independen.
    let file = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"id\", \"name\", \"fileSize\", \"mimeType\", \"updatedAt\", \"ownerId\" FROM \"File\" WHERE \"id\" = $1"
    } else {
        "SELECT id, name, fileSize, mimeType, updatedAt, ownerId FROM File WHERE id = ?"
    })
    .bind(&file_id)
    .fetch_optional(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;
    let versions = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT * FROM \"FileVersion\" WHERE \"fileId\" = $1 ORDER BY \"createdAt\" DESC"
    } else {
        "SELECT * FROM FileVersion WHERE fileId = ? ORDER BY createdAt DESC"
    })
    .bind(&file_id)
    .fetch_all(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;

    let Some(file) = file else {
        return Err(ApiError::not_found("File not found"));
    };

    #[cfg(all(feature = "sqlite", not(feature = "postgres")))]
    let updated_iso = dt_to_iso(&file.get::<String, _>("updatedAt"));
    #[cfg(feature = "postgres")]
    let updated_iso = pg_dt_str(file.get::<chrono::DateTime<chrono::Utc>, _>("updatedAt"));
    let current = json!({
        "id": file.get::<String, _>("id"),
        "name": file.get::<String, _>("name"),
        "fileSize": file.get::<i64, _>("fileSize").to_string(),
        "mimeType": file.get::<String, _>("mimeType"),
        "updatedAt": updated_iso,
        "ownerId": file.get::<String, _>("ownerId"),
    });
    let can_delete = file.get::<String, _>("ownerId") == user.id;
    let versions: Vec<Value> = versions.iter().map(version_json).collect();

    Ok(axum::Json(json!({
        "success": true,
        "data": {
            "current": current,
            "versions": versions,
            "canDeleteVersions": can_delete,
        }
    })))
}

/// Restore — dipetakan ke dua path (lihat doc comment modul).
#[utoipa::path(
    post,
    path = "/api/files/{fileId}/versions/{versionId}/restore",
    tag = "files",
    security(("ravaa_session" = [])),
    responses(
        (status = 200, description = "Berhasil", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
        (status = 404, description = "Tidak ditemukan", body = Value),
    )
)]
pub async fn restore(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path((file_id, version_id)): Path<(String, String)>,
) -> ApiResult<Json> {
    if !can_edit_file(&state, &user.id, &file_id)
        .await
        .map_err(ApiError::Sqlx)?
    {
        return Err(ApiError::forbidden("Access denied"));
    }

    // Promise.all lama.
    let file = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT * FROM \"File\" WHERE \"id\" = $1"
    } else {
        "SELECT * FROM File WHERE id = ?"
    })
    .bind(&file_id)
    .fetch_optional(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;
    let version = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT * FROM \"FileVersion\" WHERE \"id\" = $1"
    } else {
        "SELECT * FROM FileVersion WHERE id = ?"
    })
    .bind(&version_id)
    .fetch_optional(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;

    let (Some(file), Some(version)) = (file, version) else {
        return Err(ApiError::not_found("Version not found"));
    };
    if version.get::<String, _>("fileId") != file_id {
        return Err(ApiError::not_found("Version not found"));
    }

    let owner: String = file.get("ownerId");
    let folder: Option<String> = file.get("folderId");
    let name: String = file.get("name");
    let cur_path: String = file.get("filePath");
    let cur_loc: Option<String> = file.get("storageLocation");
    let cur_size: i64 = file.get("fileSize");
    let cur_mime: String = file.get("mimeType");

    let v_path: String = version.get("filePath");
    let v_loc: Option<String> = version.get("storageLocation");
    let v_size: i64 = version.get("fileSize");
    let v_mime: String = version.get("mimeType");

    // Path baru untuk byte versi — lokasi versi (rename atomik; lintas
    // disk = copy+unlink, identik `moveFileBytes`).
    let new_path =
        storage::generate_stored_path(&state, &owner, folder.as_deref(), &name, v_loc.as_deref())
            .await
            .map_err(|e| {
                tracing::error!(error = %e, "restore path");
                ApiError::internal_leaky("Internal server error")
            })?;
    storage::move_file_bytes(
        &state,
        &v_path,
        &new_path,
        v_loc.as_deref(),
        v_loc.as_deref(),
    )
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "restore move");
        ApiError::internal_leaky("Internal server error")
    })?;

    // Transaksi: versi baru (bytes lama) → hapus versi lama → update File
    // → prune (max 10).
    let now = crate::db::prisma_now();
    let updated = {
        let mut tx = state.db.begin().await.map_err(ApiError::Sqlx)?;
        sqlx::query(if cfg!(feature = "postgres") {
            "INSERT INTO \"FileVersion\" (\"id\", \"fileId\", \"filePath\", \"storageLocation\", \"fileSize\", \"mimeType\", \"createdAt\") \
             VALUES ($1, $2, $3, $4, $5, $6, $7::timestamptz)"
        } else {
            "INSERT INTO FileVersion (id, fileId, filePath, storageLocation, fileSize, mimeType, createdAt) \
             VALUES (?, ?, ?, ?, ?, ?, ?)"
        })
        .bind(crate::util::new_id())
        .bind(&file_id)
        .bind(&cur_path)
        .bind(&cur_loc)
        .bind(cur_size)
        .bind(&cur_mime)
        .bind(&now)
        .execute(&mut *tx)
        .await
        .map_err(|e| {
            tracing::error!(error = %e, "restore version row");
            ApiError::internal_leaky("Internal server error")
        })?;

        sqlx::query(if cfg!(feature = "postgres") {
            "DELETE FROM \"FileVersion\" WHERE \"id\" = $1"
        } else {
            "DELETE FROM FileVersion WHERE id = ?"
        })
        .bind(&version_id)
        .execute(&mut *tx)
        .await
        .map_err(ApiError::Sqlx)?;

        sqlx::query(if cfg!(feature = "postgres") {
            "UPDATE \"File\" SET \"filePath\" = $1, \"storageLocation\" = $2, \"fileSize\" = $3, \"mimeType\" = $4, \
             \"contentHash\" = NULL, \"updatedAt\" = $5::timestamptz WHERE \"id\" = $6"
        } else {
            "UPDATE File SET filePath = ?, storageLocation = ?, fileSize = ?, mimeType = ?, \
             contentHash = NULL, updatedAt = ? WHERE id = ?"
        })
        .bind(&new_path)
        .bind(&v_loc)
        .bind(v_size)
        .bind(&v_mime)
        .bind(&now)
        .bind(&file_id)
        .execute(&mut *tx)
        .await
        .map_err(ApiError::Sqlx)?;

        lifecycle::prune_old_versions(&state, &mut tx, &file_id)
            .await
            .map_err(ApiError::Sqlx)?;

        let rec = sqlx::query(if cfg!(feature = "postgres") {
            "SELECT * FROM \"File\" WHERE \"id\" = $1"
        } else {
            "SELECT * FROM File WHERE id = ?"
        })
        .bind(&file_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(ApiError::Sqlx)?;
        tx.commit().await.map_err(ApiError::Sqlx)?;
        rec
    };

    // Byte berubah — segarkan indeks pencarian.
    content_index::index_file_content(
        &state,
        &FileIndexInput {
            id: &file_id,
            file_path: &new_path,
            name: &name,
            mime_type: &v_mime,
            file_size: v_size,
        },
    )
    .await;

    Ok(axum::Json(
        json!({ "success": true, "data": { "file": file_json(&updated) } }),
    ))
}

/// Hapus permanen satu versi — pemilik saja.
#[utoipa::path(
    delete,
    path = "/api/files/{fileId}/versions/{versionId}",
    tag = "files",
    security(("ravaa_session" = [])),
    responses(
        (status = 200, description = "Berhasil", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
        (status = 404, description = "Tidak ditemukan", body = Value),
    )
)]
pub async fn delete_version(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path((file_id, version_id)): Path<(String, String)>,
) -> ApiResult<Json> {
    let file = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"ownerId\" FROM \"File\" WHERE \"id\" = $1"
    } else {
        "SELECT ownerId FROM File WHERE id = ?"
    })
    .bind(&file_id)
    .fetch_optional(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;
    let Some(file) = file else {
        return Err(ApiError::not_found("File not found"));
    };
    if file.get::<String, _>("ownerId") != user.id {
        return Err(ApiError::forbidden("Access denied"));
    }

    let version = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"filePath\", \"storageLocation\" FROM \"FileVersion\" WHERE \"id\" = $1 AND \"fileId\" = $2"
    } else {
        "SELECT filePath, storageLocation FROM FileVersion WHERE id = ? AND fileId = ?"
    })
    .bind(&version_id)
    .bind(&file_id)
    .fetch_optional(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;
    let Some(version) = version else {
        return Err(ApiError::not_found("Version not found"));
    };

    sqlx::query(if cfg!(feature = "postgres") {
        "DELETE FROM \"FileVersion\" WHERE \"id\" = $1"
    } else {
        "DELETE FROM FileVersion WHERE id = ?"
    })
    .bind(&version_id)
    .execute(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;
    let rel: String = version.get("filePath");
    let loc: Option<String> = version.get("storageLocation");
    storage::delete_file_bytes(&state, &rel, loc.as_deref()).await;

    Ok(axum::Json(
        json!({ "success": true, "data": { "deleted": true } }),
    ))
}

/// `GET .../versions/{versionId}/download`.
#[utoipa::path(
    get,
    path = "/api/files/{fileId}/versions/{versionId}/download",
    tag = "files",
    security(("ravaa_session" = [])),
    responses(
        (status = 200, description = "Berhasil", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
        (status = 404, description = "Tidak ditemukan", body = Value),
    )
)]
pub async fn download(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path((file_id, version_id)): Path<(String, String)>,
) -> ApiResult<Response> {
    if !can_edit_file(&state, &user.id, &file_id)
        .await
        .map_err(ApiError::Sqlx)?
    {
        return Err(ApiError::forbidden("Access denied"));
    }

    let file = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"name\" FROM \"File\" WHERE \"id\" = $1"
    } else {
        "SELECT name FROM File WHERE id = ?"
    })
    .bind(&file_id)
    .fetch_optional(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;
    let version = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"filePath\", \"storageLocation\", \"mimeType\", \"createdAt\" FROM \"FileVersion\" \
         WHERE \"id\" = $1 AND \"fileId\" = $2"
    } else {
        "SELECT filePath, storageLocation, mimeType, createdAt FROM FileVersion \
         WHERE id = ? AND fileId = ?"
    })
    .bind(&version_id)
    .bind(&file_id)
    .fetch_optional(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;
    let (Some(file), Some(version)) = (file, version) else {
        return Err(ApiError::not_found("Version not found"));
    };

    let name: String = file.get("name");
    let rel: String = version.get("filePath");
    let loc: Option<String> = version.get("storageLocation");
    let mime: String = version.get("mimeType");
    #[cfg(all(feature = "sqlite", not(feature = "postgres")))]
    let created: String = version.get("createdAt");
    #[cfg(feature = "postgres")]
    let created: String = {
        let dt: chrono::DateTime<chrono::Utc> = version.get("createdAt");
        pg_dt_str(dt)
    };

    let full = storage::resolve_full_path(&state, loc.as_deref(), &rel)
        .await
        .map_err(|e| {
            tracing::error!(error = %e, "version download path");
            ApiError::internal_leaky("Internal server error")
        })?;
    let meta = tokio::fs::metadata(&full).await.map_err(|e| {
        tracing::error!(path = %full.display(), "version download stat: {e}");
        ApiError::internal_leaky("Internal server error")
    })?;

    // Nama versi: file + petunjuk tanggal (UTC ala `toISOString()`),
    // quirk potong `lastIndexOf(".") > 0`.
    let date_suffix = match parse_dt(&created) {
        Some(dt) => dt.format("%Y-%m-%d").to_string(),
        None => created.get(..10).unwrap_or("").to_string(),
    };
    let (base, ext) = match name.rfind('.') {
        Some(dot) if dot > 0 => (&name[..dot], &name[dot..]),
        _ => (name.as_str(), ""),
    };
    let download_name = format!("{base}-{date_suffix}{ext}");
    let enc: String = download_name
        .chars()
        .map(encode_uri_component_char)
        .collect();

    let file_handle = tokio::fs::File::open(&full).await.map_err(|e| {
        tracing::error!(path = %full.display(), "version download open: {e}");
        ApiError::internal_leaky("Internal server error")
    })?;
    let size = meta.len();
    let body = stream(file_handle, 0, Some(size)).await;
    let mut resp = Response::new(body);
    let h = resp.headers_mut();
    h.insert(header::CONTENT_TYPE, mime_value(&mime));
    h.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_str(&format!("attachment; filename=\"{enc}\""))
            .unwrap_or_else(|_| HeaderValue::from_static("attachment")),
    );
    h.insert(
        header::CONTENT_LENGTH,
        HeaderValue::from_str(&size.to_string()).unwrap_or_else(|_| HeaderValue::from_static("0")),
    );
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    Ok(resp)
}

/// Alias tipe jawaban JSON (ringkas).
type Json = axum::Json<Value>;
