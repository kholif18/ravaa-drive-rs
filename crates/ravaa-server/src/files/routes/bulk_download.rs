//! `POST /api/files/bulk-download` — mirror `app/api/files/bulk-download/route.ts`.
//!
//! Quirk yang dipertahankan:
//! - klasifikasi id: file menang atas folder;
//! - akses: file via `canViewFile`, folder via `getFolderPermission !== null`
//!   (root terpilih + seluruh keturunannya); kosong → 404
//!   `"No accessible items"`;
//! - file yang sudah berada di dalam folder terpilih TIDAK ditambahkan
//!   ulang (dicek rantai parent, cap 100);
//! - dedupe entry per `filePath` (file ganda tak masuk dua kali);
//! - `safeName` — karakter `\/:*?"<>|` → `_`;
//! - path dalam zip = rantai nama folder dari root terpilih ke file
//!   (`Docs/2024/report.pdf`); file langsung → nama saja;
//! - tanpa file bisa diunduh → 404 `"No downloadable files"`;
//! - nama file respons `ravaa-drive-YYYY-MM-DD.zip` (tanggal UTC ala
//!   `toISOString().slice(0,10)`), `Content-Type: application/zip`;
//! - kompresi level 9 (archiver lama `zlib: { level: 9 }`);
//! - streaming (tak pernah menampung seluruh arsip di memori);
//! - error internal → 500 `"Failed to download items"`.

use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::PathBuf;
use std::pin::Pin;
use std::task::{Context, Poll};

use axum::body::Body;
use axum::extract::{Extension, Json, State};
use axum::http::{header, StatusCode};
use axum::response::Response;
use bytes::Bytes;
use futures::Stream;
use serde::Deserialize;
use sqlx::Row;

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::files::{permission, storage};
use crate::state::AppState;

#[derive(Debug, Deserialize)]
pub struct BulkDownloadBody {
    ids: Option<Vec<String>>,
}

#[derive(Debug, Clone)]
struct FolderInfo {
    name: String,
    parent_id: Option<String>,
}

#[derive(Debug, Clone)]
struct ZipEntry {
    /// Path fisik penuh (sudah di-resolve ke root lokasi).
    full: PathBuf,
    /// Path di dalam zip.
    zip_name: String,
}

/// Karakter ilegal di nama entri zip → `_` (regex lama).
fn safe_name(name: &str) -> String {
    name.chars()
        .map(|c| match c {
            '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c => c,
        })
        .collect()
}

/// Apakah `folder_id` (atau leluhurnya) termasuk folder terpilih.
fn is_within_selected(
    folder_id: Option<&str>,
    folder_info: &HashMap<String, FolderInfo>,
    roots: &HashSet<String>,
) -> bool {
    let mut current = folder_id.map(String::from);
    let mut depth = 0;
    while let Some(id) = current {
        if depth >= 100 {
            break;
        }
        if roots.contains(&id) {
            return true;
        }
        let Some(info) = folder_info.get(&id) else {
            break;
        };
        current = info.parent_id.clone();
        depth += 1;
    }
    false
}

/// Path zip untuk file di dalam pohon folder terpilih, mis.
/// `"Docs/2024/report.pdf"`. `None` bila rantai tak mencapai root.
fn folder_zip_path(
    folder_id: &str,
    file_name: &str,
    folder_info: &HashMap<String, FolderInfo>,
    roots: &HashSet<String>,
) -> Option<String> {
    let mut parts = vec![safe_name(file_name)];
    let mut current = Some(folder_id.to_string());
    let mut depth = 0;
    while let Some(id) = current {
        if depth >= 100 {
            return None;
        }
        let info = folder_info.get(&id)?;
        parts.insert(0, safe_name(&info.name));
        if roots.contains(&id) {
            return Some(parts.join("/"));
        }
        current = info.parent_id.clone();
        depth += 1;
    }
    None
}

/// Sink `std::io::Write` → channel unbounded (dipakai task blocking ZIP).
pub(crate) struct ChannelWriter {
    pub(crate) tx: Option<tokio::sync::mpsc::UnboundedSender<std::io::Result<Bytes>>>,
}

impl Write for ChannelWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self.tx.as_ref() {
            Some(tx) => {
                if tx.send(Ok(Bytes::copy_from_slice(buf))).is_err() {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::BrokenPipe,
                        "client gone",
                    ));
                }
                Ok(buf.len())
            }
            None => Err(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "closed",
            )),
        }
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Stream wrapper: `UnboundedReceiver` → `Stream<Item = io::Result<Bytes>>`.
pub(crate) struct RxStream {
    pub(crate) rx: tokio::sync::mpsc::UnboundedReceiver<std::io::Result<Bytes>>,
}

impl Stream for RxStream {
    type Item = std::io::Result<Bytes>;
    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.rx.poll_recv(cx)
    }
}

/// `POST /api/files/bulk-download`.
#[utoipa::path(
    post,
    path = "/api/files/bulk-download",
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
pub async fn bulk_download(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Json(body): Json<BulkDownloadBody>,
) -> ApiResult<Response> {
    let ids = match body.ids.filter(|v| !v.is_empty()) {
        Some(v) => v,
        None => return Err(ApiError::bad_request("No items provided")),
    };

    // ── 1. Klasifikasi (file menang) ───────────────────────────────────
    let mut file_ids: Vec<String> = Vec::new();
    let mut folder_ids: Vec<String> = Vec::new();
    for id in &ids {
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

    // ── 2. Hanya yang boleh dilihat ────────────────────────────────────
    let mut accessible: Vec<String> = Vec::new();
    for id in &file_ids {
        if permission::can_view_file(&state, &user.id, id)
            .await
            .map_err(ApiError::Sqlx)?
        {
            accessible.push(id.clone());
        }
    }
    let mut roots: HashSet<String> = HashSet::new();
    for id in &folder_ids {
        let p = permission::folder_permission(&state, &user.id, Some(id))
            .await
            .map_err(ApiError::Sqlx)?;
        if p.is_some() {
            roots.insert(id.clone());
        }
    }
    if accessible.is_empty() && roots.is_empty() {
        return Err(ApiError::not_found("No accessible items"));
    }

    // ── 3. Expand pohon folder (BFS) + folderInfo ──────────────────────
    let mut folder_info: HashMap<String, FolderInfo> = HashMap::new();
    let mut frontier: Vec<String> = roots.iter().cloned().collect();
    while !frontier.is_empty() {
        let json = serde_json::to_string(&frontier).unwrap_or_else(|_| "[]".into());
        let children = sqlx::query(if cfg!(feature = "postgres") {
            "SELECT \"id\", \"name\", \"parentId\" FROM \"Folder\" \
             WHERE \"parentId\" IN (SELECT json_array_elements_text($1::json))"
        } else {
            "SELECT id, name, parentId FROM Folder \
             WHERE parentId IN (SELECT value FROM json_each(?))"
        })
        .bind(&json)
        .fetch_all(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
        frontier.clear();
        for c in &children {
            let cid: String = c.get("id");
            if roots.contains(&cid) {
                continue;
            }
            roots.insert(cid.clone());
            folder_info.insert(
                cid.clone(),
                FolderInfo {
                    name: c.get::<String, _>("name"),
                    parent_id: c.get::<Option<String>, _>("parentId"),
                },
            );
            frontier.push(cid);
        }
    }
    // Root awal juga masuk folderInfo (untuk path zip).
    if !roots.is_empty() {
        let json = serde_json::to_string(&roots.iter().cloned().collect::<Vec<_>>())
            .unwrap_or_else(|_| "[]".into());
        let all = sqlx::query(if cfg!(feature = "postgres") {
            "SELECT \"id\", \"name\", \"parentId\" FROM \"Folder\" \
             WHERE \"id\" IN (SELECT json_array_elements_text($1::json))"
        } else {
            "SELECT id, name, parentId FROM Folder \
             WHERE id IN (SELECT value FROM json_each(?))"
        })
        .bind(&json)
        .fetch_all(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
        for f in &all {
            let fid: String = f.get("id");
            folder_info.insert(
                fid,
                FolderInfo {
                    name: f.get::<String, _>("name"),
                    parent_id: f.get::<Option<String>, _>("parentId"),
                },
            );
        }
    }

    // ── 4. Kumpulkan entri ─────────────────────────────────────────────
    let mut entries: Vec<ZipEntry> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    // Spool temp untuk objek backend non-disk (S3) — dibersihkan setelah
    // ZIP selesai; backend lokal tidak pernah mengisinya.
    let spool_dir = state.config.upload_dir.join(".zip-tmp");
    let mut temps: Vec<std::path::PathBuf> = Vec::new();

    // 4a. File terpilih langsung — kecuali sudah dalam pohon terpilih.
    if !accessible.is_empty() {
        let json = serde_json::to_string(&accessible).unwrap_or_else(|_| "[]".into());
        let rows = sqlx::query(if cfg!(feature = "postgres") {
            "SELECT \"id\", \"name\", \"filePath\", \"storageLocation\", \"folderId\" FROM \"File\" \
             WHERE \"id\" IN (SELECT json_array_elements_text($1::json)) AND \"isTrashed\" = false"
        } else {
            "SELECT id, name, filePath, storageLocation, folderId FROM File \
             WHERE id IN (SELECT value FROM json_each(?)) AND isTrashed = 0"
        })
        .bind(&json)
        .fetch_all(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
        for r in &rows {
            let folder: Option<String> = r.get("folderId");
            if let Some(f) = folder.as_deref() {
                if is_within_selected(Some(f), &folder_info, &roots) {
                    continue;
                }
            }
            let fp: String = r.get("filePath");
            if !seen.insert(fp.clone()) {
                continue;
            }
            let name: String = r.get("name");
            let loc: Option<String> = r.get("storageLocation");
            let full =
                match storage::zip_local_path(&state, loc.as_deref(), &fp, &spool_dir, &mut temps)
                    .await
                {
                    Ok(p) => p,
                    Err(e) => {
                        tracing::error!(error = %e, "bulk zip: spool gagal");
                        for t in &temps {
                            let _ = tokio::fs::remove_file(t).await;
                        }
                        return Err(ApiError::internal_leaky("Failed to download items"));
                    }
                };
            entries.push(ZipEntry {
                full,
                zip_name: safe_name(&name),
            });
        }
    }

    // 4b. File di dalam pohon folder terpilih (dengan path zip).
    if !roots.is_empty() {
        let root_vec: Vec<String> = roots.iter().cloned().collect();
        let json = serde_json::to_string(&root_vec).unwrap_or_else(|_| "[]".into());
        let rows = sqlx::query(if cfg!(feature = "postgres") {
            "SELECT \"name\", \"filePath\", \"storageLocation\", \"folderId\" FROM \"File\" \
             WHERE \"folderId\" IN (SELECT json_array_elements_text($1::json)) AND \"isTrashed\" = false"
        } else {
            "SELECT name, filePath, storageLocation, folderId FROM File \
             WHERE folderId IN (SELECT value FROM json_each(?)) AND isTrashed = 0"
        })
        .bind(&json)
        .fetch_all(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
        for r in &rows {
            let folder: String = r.get("folderId");
            let Some(zip_name) =
                folder_zip_path(&folder, &r.get::<String, _>("name"), &folder_info, &roots)
            else {
                continue;
            };
            let fp: String = r.get("filePath");
            if !seen.insert(fp.clone()) {
                continue;
            }
            let loc: Option<String> = r.get("storageLocation");
            let full =
                match storage::zip_local_path(&state, loc.as_deref(), &fp, &spool_dir, &mut temps)
                    .await
                {
                    Ok(p) => p,
                    Err(e) => {
                        tracing::error!(error = %e, "bulk zip: spool gagal");
                        for t in &temps {
                            let _ = tokio::fs::remove_file(t).await;
                        }
                        return Err(ApiError::internal_leaky("Failed to download items"));
                    }
                };
            entries.push(ZipEntry { full, zip_name });
        }
    }

    if entries.is_empty() {
        return Err(ApiError::not_found("No downloadable files"));
    }

    // ── 5. Stream ZIP (level 9, tanpa buffer penuh) ────────────────────
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<std::io::Result<Bytes>>();
    let writer = ChannelWriter { tx: Some(tx) };
    tokio::task::spawn_blocking(move || {
        // Mode stream: tanpa Seek penuh (StreamWriter menutupinya), tanpa
        // abort_file (selalu error di mode stream) — buka file dulu, baru
        // mulai entri. Blok berlabel agar spool temp selalu dibersihkan.
        'zip: {
            let mut zw = zip::ZipWriter::new_stream(writer);
            let opts = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated)
                .compression_level(Some(9));
            for e in &entries {
                let mut f = match std::fs::File::open(&e.full) {
                    Ok(f) => f,
                    Err(err) => {
                        tracing::warn!(path = %e.full.display(), "zip: buka gagal: {err}");
                        continue; // entri dilewati (tak ada header entri yang ditulis)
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

    let date = chrono::Utc::now().format("%Y-%m-%d");
    let filename = format!("ravaa-drive-{date}.zip");
    let resp = Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/zip")
        .header(
            header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"{filename}\""),
        )
        .body(Body::from_stream(RxStream { rx }))
        .expect("response zip");
    Ok(resp)
}
