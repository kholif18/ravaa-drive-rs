//! `GET /api/folders/{folderId}/download` — mirror
//! `app/api/folders/[folderId]/download/route.ts`.
//!
//! Seluruh subpohon folder (file non-trashed) di-stream sebagai arsip ZIP
//! level 9 — tak pernah menampung arsip penuh di memori (channel
//! unbounded + `ZipWriter::new_stream`, pola `bulk_download`).
//!
//! Quirk yang dipertahankan:
//! - akses: sesi wajib (401), folder ada & tidak di-trash (404),
//!   `getFolderPermission === null` → 403 `"Access denied"` (view-only
//!   BOLEH — hanya perlu izin apa pun);
//! - urutan entri: file per level dulu, baru subfolder rekursif;
//! - `safeZipName`: karakter `\/:*?"<>|` → `_`, nama khusus titik
//!   (`^\.+$`) → `_`, kosong → `_` (entry zip), path = rantai nama;
//! - nama respons: non-cetak ASCII → `_`, terlarang → `_`, kosong →
//!   `"folder"`, + `.zip`; `filename*=UTF-8''` memakai nama asli
//!   percent-encode ala `encodeURIComponent`;
//! - file hilang di disk → entri dilewati + warn (deviasi minor: lama
//!   `archive.on("error")` menghancurkan stream — kita lewati agar
//!   unduhan yang ada tetap utuh).

use axum::{
    body::Body,
    extract::{Extension, Path, State},
    http::{header, StatusCode},
    response::Response,
};
use sqlx::Row;
use std::path::PathBuf;

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::files::routes::bulk_download::{ChannelWriter, RxStream};
use crate::files::{permission, storage};
use crate::state::AppState;

#[derive(Debug)]
struct ZipEntry {
    full: PathBuf,
    zip_name: String,
}

/// `safeZipName` — bersihkan nama agar tak bisa keluar dari root zip atau
/// membingungkan extractor.
fn safe_zip_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| match c {
            '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c => c,
        })
        .collect();
    // replace(/^\.+$/, "_") — hanya titik (1+) diganti; kosong → "_".
    if cleaned.is_empty() || cleaned.chars().all(|c| c == '.') {
        "_".to_string()
    } else {
        cleaned
    }
}

/// Kumpulkan entri rekursif: file level ini dulu, lalu subfolder (urutan
/// loop route lama).
async fn collect_files(
    state: &AppState,
    folder_id: &str,
    base_path: &str,
    entries: &mut Vec<ZipEntry>,
    spool_dir: &std::path::Path,
    temps: &mut Vec<PathBuf>,
) -> ApiResult<()> {
    let folders = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"id\", \"name\" FROM \"Folder\" WHERE \"parentId\" = $1"
    } else {
        "SELECT id, name FROM Folder WHERE parentId = ?"
    })
    .bind(folder_id)
    .fetch_all(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;
    let files = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"filePath\", \"storageLocation\", \"name\" FROM \"File\" \
         WHERE \"folderId\" = $1 AND \"isTrashed\" = false"
    } else {
        "SELECT filePath, storageLocation, name FROM File \
         WHERE folderId = ? AND isTrashed = 0"
    })
    .bind(folder_id)
    .fetch_all(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;

    for f in &files {
        let fp: String = f.get("filePath");
        let loc: Option<String> = f.get("storageLocation");
        let name: String = f.get("name");
        match storage::zip_local_path(state, loc.as_deref(), &fp, spool_dir, temps).await {
            Ok(full) => entries.push(ZipEntry {
                full,
                zip_name: format!("{base_path}/{}", safe_zip_name(&name)),
            }),
            Err(e) => {
                tracing::warn!(file = %name, "folder zip: resolve gagal: {e}");
            }
        }
    }
    for sub in &folders {
        let sid: String = sub.get("id");
        let sname: String = sub.get("name");
        let child_base = format!("{base_path}/{}", safe_zip_name(&sname));
        Box::pin(collect_files(
            state,
            &sid,
            &child_base,
            entries,
            spool_dir,
            temps,
        ))
        .await?;
    }
    Ok(())
}

/// `encodeURIComponent` ala JS (untuk `filename*` RFC 5987).
fn encode_uri_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        let c = b as char;
        if c.is_ascii_alphanumeric()
            || matches!(c, '-' | '_' | '.' | '!' | '~' | '*' | '\'' | '(' | ')')
        {
            out.push(c);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Nama file ASCII (header `filename=`): non-cetak → `_`, terlarang → `_`.
fn ascii_zip_name(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            let u = c as u32;
            if (0x20..=0x7E).contains(&u) {
                c
            } else {
                '_'
            }
        })
        .map(|c| match c {
            '\\' | '/' | ':' | '"' | '*' | '?' | '<' | '>' | '|' => '_',
            c => c,
        })
        .collect();
    if s.is_empty() {
        "folder".to_string()
    } else {
        s
    }
}

#[utoipa::path(
    get,
    path = "/api/folders/{folderId}/download",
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
) -> ApiResult<Response> {
    let folder = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"id\", \"name\", \"isTrashed\" FROM \"Folder\" WHERE \"id\" = $1"
    } else {
        "SELECT id, name, isTrashed FROM Folder WHERE id = ?"
    })
    .bind(&folder_id)
    .fetch_optional(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;
    let Some(folder) = folder else {
        return Err(ApiError::not_found("Folder not found"));
    };
    if folder.get::<bool, _>("isTrashed") {
        return Err(ApiError::not_found("Folder not found"));
    }

    let perm = permission::folder_permission(&state, &user.id, Some(&folder_id))
        .await
        .map_err(ApiError::Sqlx)?;
    if perm.is_none() {
        return Err(ApiError::forbidden("Access denied"));
    }

    let folder_name: String = folder.get("name");
    let base = safe_zip_name(&folder_name);
    let mut entries = Vec::new();
    let spool_dir = state.config.upload_dir.join(".zip-tmp");
    let mut temps: Vec<PathBuf> = Vec::new();
    if let Err(e) = collect_files(
        &state,
        &folder_id,
        &base,
        &mut entries,
        &spool_dir,
        &mut temps,
    )
    .await
    {
        for t in &temps {
            let _ = tokio::fs::remove_file(t).await;
        }
        return Err(e);
    }

    // ── Stream ZIP (level 9, tanpa buffer penuh) ───────────────────────
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<std::io::Result<bytes::Bytes>>();
    let writer = ChannelWriter { tx: Some(tx) };
    tokio::task::spawn_blocking(move || {
        // Blok berlabel agar spool temp selalu dibersihkan (pola bulk_download).
        'zip: {
            let mut zw = zip::ZipWriter::new_stream(writer);
            let opts = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated)
                .compression_level(Some(9));
            for e in &entries {
                let mut f = match std::fs::File::open(&e.full) {
                    Ok(f) => f,
                    Err(err) => {
                        tracing::warn!(path = %e.full.display(), "folder zip: buka gagal: {err}");
                        continue;
                    }
                };
                if zw.start_file(&e.zip_name, opts).is_err() {
                    break 'zip; // penerima hilang / nama ganda
                }
                if std::io::copy(&mut f, &mut zw).is_err() {
                    break 'zip; // channel putus (client disconnect)
                }
            }
            let _ = zw.finish();
        }
        for t in &temps {
            let _ = std::fs::remove_file(t);
        }
    });

    let ascii_name = format!("{}.zip", ascii_zip_name(&folder_name));
    let utf8_name = encode_uri_component(&format!("{folder_name}.zip"));
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/zip")
        .header(
            header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"{ascii_name}\"; filename*=UTF-8''{utf8_name}"),
        )
        .body(Body::from_stream(RxStream { rx }))
        .map_err(|e| {
            tracing::error!(error = %e, "folder zip: build response");
            ApiError::internal("Internal server error")
        })
}
