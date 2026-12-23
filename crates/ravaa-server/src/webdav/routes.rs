//! Handler semua metode WebDAV — dispatch berdasarkan HTTP method.
//!
//! Semua rute di-mount di `lib.rs::build_app()`:
//! - `GET|POST|... /webdav` → `dispatch_root`
//! - `ANY /webdav/{*path}` → `dispatch`
//!
//! Setelah autentikasi Basic/Bearer, path di-resolve ke baris
//! `Folder`/`File` di SQLite, lalu operasi dieksekusi memakai
//! utilitas `storage.rs` yang sama dengan rute `/api/files/*`.

use axum::{
    body::Body,
    extract::{Path, State},
    http::{header, HeaderMap, HeaderValue, Method, StatusCode},
    response::{IntoResponse, Response},
};
use futures::StreamExt;
use sqlx::Row;
use std::path::Path as StdPath;

use crate::auth::AuthUser;
use crate::files::{lifecycle, storage};
use crate::state::AppState;

use super::{auth, path, xml};

// ── Depth ────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Depth {
    Zero,
    One,
    Infinity,
}

fn parse_depth(headers: &HeaderMap) -> Depth {
    match headers.get("Depth").and_then(|v| v.to_str().ok()) {
        Some("0") => Depth::Zero,
        Some("1") => Depth::One,
        // RFC 4918: default PROPFIND = infinity; batasi rekursi di bawah.
        _ => Depth::Infinity,
    }
}

const MAX_RECURSIVE_DEPTH: i32 = 10;

// ── Helpers ──────────────────────────────────────────────────────────────

fn xml_response(status: StatusCode, body: String) -> Response {
    (
        status,
        [(header::CONTENT_TYPE, "application/xml; charset=utf-8")],
        body,
    )
        .into_response()
}

fn status_response(status: StatusCode, msg: &str) -> Response {
    (status, msg.to_string()).into_response()
}

fn no_content() -> Response {
    StatusCode::NO_CONTENT.into_response()
}

fn method_not_allowed() -> Response {
    status_response(StatusCode::METHOD_NOT_ALLOWED, "Method Not Allowed")
}

/// Percent-decode tanpa dependensi baru (bytes → UTF-8 lossy).
fn percent_decode_lossy(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
            if let Ok(v) = u8::from_str_radix(hex, 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Parse header `Destination` (URL penuh) → path WebDAV relatif.
/// Contoh: `http://host:2713/webdav/a/b.txt` → `a/b.txt`
fn parse_destination(headers: &HeaderMap) -> Option<String> {
    let dest = headers.get("Destination")?.to_str().ok()?;
    let url = url::Url::parse(dest).ok()?;
    let path = url.path();
    let dav_path = path.strip_prefix("/webdav").unwrap_or(path);
    let dav_path = dav_path.trim_start_matches('/').trim_end_matches('/');
    // Path dari header Destination masih percent-encoded (semua klien
    // WebDAV meng-encode spasi/unicode), sedangkan path request
    // sudah di-decode Axum — samakan agar resolusi parent tujuan
    // menemukan folder yang sama untuk COPY/MOVE.
    Some(percent_decode_lossy(dav_path))
}

/// Parse header `Overwrite` (default `T` per RFC 4918).
fn parse_overwrite(headers: &HeaderMap) -> bool {
    !matches!(
        headers.get("Overwrite").and_then(|v| v.to_str().ok()),
        Some("F")
    )
}

/// Stream body HTTP ke file sementara. Kembalikan ukuran dalam byte.
async fn stream_body_to_file(body: Body, path: &StdPath) -> Result<i64, std::io::Error> {
    let mut file = tokio::fs::File::create(path).await?;
    let mut stream = body.into_data_stream();
    let mut size = 0i64;

    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(std::io::Error::other)?;
        tokio::io::AsyncWriteExt::write_all(&mut file, &chunk).await?;
        size += chunk.len() as i64;
    }
    tokio::io::AsyncWriteExt::flush(&mut file).await?;
    Ok(size)
}

/// Buang (drain) body request yang belum terbaca — dipakai saat
/// autentikasi gagal di awal dispatch. Tanpa ini respons 401 terkirim
/// sementara klien (KIO/Dolphin) masih mengalirkan body PUT besar:
/// koneksi di-reset di tengah jalan dan klien gagal total
/// ("An unexpected error (0)...") alih-alih membaca 401 lalu retry
/// dengan kredensial. File kecil tidak terpengaruh karena body-nya
/// keburu habis terkirim ke buffer socket.
///
/// Sengaja TANPA batas ukuran: body dibuang sebagai stream (memori
/// tetap), dan ukuran keseluruhan sudah dibatasi
/// `RequestBodyLimitLayer` global (10 GiB). Batas drain 64 MiB sempat
/// dicoba (21 Des 2026) — terbukti memutus retry untuk file video
/// ratusan MB yang sah dari klien terpercaya di LAN.
async fn drain_body(body: Body) {
    let mut stream = body.into_data_stream();
    while let Some(chunk) = stream.next().await {
        if chunk.is_err() {
            break;
        }
    }
}

/// ETag standar: `"id-size"` (file) atau `"id"` (folder).
fn make_etag(id: &str, size: Option<i64>) -> String {
    match size {
        Some(s) => format!("\"{id}-{s}\""),
        None => format!("\"{id}\""),
    }
}

// ── Dispatch ─────────────────────────────────────────────────────────────

/// Handler root `/webdav` (tanpa sub-path).
pub async fn dispatch_root(
    State(state): State<AppState>,
    method: Method,
    headers: HeaderMap,
    body: Body,
) -> Response {
    dispatch_inner(state, "", method, headers, body).await
}

/// Handler `/webdav/{*path}` — path sudah di-decode Axum.
pub async fn dispatch(
    State(state): State<AppState>,
    Path(raw_path): Path<String>,
    method: Method,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let path = raw_path.trim_end_matches('/').to_string();
    dispatch_inner(state, &path, method, headers, body).await
}

async fn dispatch_inner(
    state: AppState,
    path: &str,
    method: Method,
    headers: HeaderMap,
    body: Body,
) -> Response {
    // 1. Autentikasi (Basic atau Bearer)
    let user = match auth::authenticate(&state, &headers).await {
        Ok(u) => u,
        Err(resp) => {
            // Drain body dulu (lihat drain_body) agar PUT besar dari
            // klien tanpa kredensial di awal bisa retry dengan auth.
            drain_body(body).await;
            return resp;
        }
    };

    // 2. Dispatch per metode. Body hanya dikonsumsi PUT; metode lain
    // (PROPFIND/MKCOL/LOCK dari Explorer/Office sering membawa body
    // XML) dibuang isinya dulu agar request berikutnya di koneksi
    // persisten yang sama — terutama lewat tunnel HTTP/2 — tidak
    // rusak oleh sisa body yang belum terbaca.
    match method.as_str() {
        "OPTIONS" => {
            drain_body(body).await;
            handle_options(State(state.clone())).await
        }
        "PROPFIND" => {
            drain_body(body).await;
            handle_propfind(&state, &user, path, &headers).await
        }
        "GET" => {
            drain_body(body).await;
            handle_get(&state, &user, path, &headers).await
        }
        "HEAD" => {
            drain_body(body).await;
            handle_head(&state, &user, path).await
        }
        "PUT" => handle_put(&state, &user, path, body).await,
        "DELETE" => {
            drain_body(body).await;
            handle_delete(&state, &user, path).await
        }
        "MKCOL" => {
            drain_body(body).await;
            handle_mkcol(&state, &user, path).await
        }
        "MOVE" => {
            drain_body(body).await;
            handle_move(&state, &user, path, &headers).await
        }
        "COPY" => {
            drain_body(body).await;
            handle_copy(&state, &user, path, &headers).await
        }
        "LOCK" => {
            drain_body(body).await;
            handle_lock(path)
        }
        "UNLOCK" => {
            drain_body(body).await;
            handle_unlock()
        }
        _ => {
            drain_body(body).await;
            method_not_allowed()
        }
    }
}

// ── OPTIONS ──────────────────────────────────────────────────────────────

/// Handler OPTIONS — daftar metode yang didukung + header DAV.
/// Harus public agar bisa di-register via `.options()` di lib.rs
/// (override built-in OPTIONS handler Axum).
pub async fn handle_options(State(_state): State<AppState>) -> Response {
    Response::builder()
        .status(StatusCode::OK)
        .header("DAV", "1, 2")
        .header(
            "Allow",
            "OPTIONS, GET, HEAD, PUT, DELETE, PROPFIND, MKCOL, COPY, MOVE, LOCK, UNLOCK",
        )
        .header("MS-Author-Via", "DAV")
        .header("Accept-Ranges", "bytes")
        .body(Body::empty())
        .unwrap_or_else(|_| StatusCode::OK.into_response())
}

// ── PROPFIND ─────────────────────────────────────────────────────────────

async fn handle_propfind(
    state: &AppState,
    user: &AuthUser,
    path_str: &str,
    headers: &HeaderMap,
) -> Response {
    let depth = parse_depth(headers);

    // Resolusi target
    let target = match path::resolve(state, &user.id, path_str).await {
        Ok(t) => t,
        Err(_) => return status_response(StatusCode::INTERNAL_SERVER_ERROR, "Internal error"),
    };

    let mut resources: Vec<xml::DavResource> = Vec::new();

    // Resource itu sendiri
    match &target {
        path::PathTarget::NotFound => {
            return status_response(StatusCode::NOT_FOUND, "Not Found");
        }
        path::PathTarget::Root => {
            resources.push(xml::DavResource {
                href: "/webdav/".to_string(),
                is_collection: true,
                display_name: "/".to_string(),
                content_length: None,
                last_modified: xml::format_http_date(&chrono::Utc::now().to_rfc3339()),
                etag: format!("\"root-{}\"", user.id),
                content_type: None,
            });
        }
        path::PathTarget::Folder { id, name } => {
            resources.push(xml::DavResource {
                href: xml::encode_href(&format!("/webdav/{path_str}")),
                is_collection: true,
                display_name: name.clone(),
                content_length: None,
                last_modified: xml::format_http_date(&chrono::Utc::now().to_rfc3339()),
                etag: make_etag(id, None),
                content_type: None,
            });
        }
        path::PathTarget::File {
            id,
            name,
            mime_type,
            file_size,
            ..
        } => {
            resources.push(xml::DavResource {
                href: xml::encode_href(&format!("/webdav/{path_str}")),
                is_collection: false,
                display_name: name.clone(),
                content_length: Some(*file_size),
                last_modified: xml::format_http_date(&chrono::Utc::now().to_rfc3339()),
                etag: make_etag(id, Some(*file_size)),
                content_type: Some(mime_type.clone()),
            });
        }
    }

    // Anak-anak (Depth: 1 atau infinity). Untuk FILE tidak ada anak —
    // RFC 4918: Depth 1 pada non-collection berperilaku seperti Depth 0.
    // (Dulu folder_id=None pada file bermakna "root" sehingga Depth:1
    // pada file mengembalikan seluruh listing root — parser davfs2
    // tersandung pada response berlebih itu: ukuran stat rusak dan
    // tulis via mount davfs2 gagal sebelum PUT.)
    let is_file = matches!(target, path::PathTarget::File { .. });
    if depth != Depth::Zero && !is_file {
        let folder_id = match &target {
            path::PathTarget::Root => None,
            path::PathTarget::Folder { id, .. } => Some(id.as_str()),
            _ => None, // tidak tercapai — file sudah disaring di atas
        };

        if depth == Depth::One {
            if let Ok(children) = path::list_children(state, &user.id, folder_id).await {
                for child in children {
                    let child_path = if path_str.is_empty() {
                        child.name.clone()
                    } else {
                        format!("{path_str}/{}", child.name)
                    };
                    resources.push(xml::DavResource {
                        href: xml::encode_href(&format!("/webdav/{child_path}")),
                        is_collection: child.is_folder,
                        display_name: child.name,
                        content_length: child.file_size,
                        last_modified: xml::format_http_date(&child.updated_at),
                        etag: make_etag(&child.id, child.file_size),
                        content_type: child.mime_type,
                    });
                }
            }
        } else {
            // Depth: infinity — rekursi dibatasi MAX_RECURSIVE_DEPTH
            if let Ok(descendants) =
                path::list_recursive(state, &user.id, folder_id, path_str, 0, MAX_RECURSIVE_DEPTH)
                    .await
            {
                for (child_path, child) in descendants {
                    resources.push(xml::DavResource {
                        href: xml::encode_href(&format!("/webdav/{child_path}")),
                        is_collection: child.is_folder,
                        display_name: child.name,
                        content_length: child.file_size,
                        last_modified: xml::format_http_date(&child.updated_at),
                        etag: make_etag(&child.id, child.file_size),
                        content_type: child.mime_type,
                    });
                }
            }
        }
    }

    xml_response(StatusCode::MULTI_STATUS, xml::multistatus_xml(&resources))
}

// ── GET / HEAD ───────────────────────────────────────────────────────────

async fn handle_get(
    state: &AppState,
    user: &AuthUser,
    path_str: &str,
    headers: &HeaderMap,
) -> Response {
    let target = match path::resolve(state, &user.id, path_str).await {
        Ok(t) => t,
        Err(_) => return status_response(StatusCode::INTERNAL_SERVER_ERROR, "Internal error"),
    };

    match target {
        path::PathTarget::File {
            id,
            name: _,
            mime_type,
            file_size,
            file_path,
            storage_location,
        } => {
            // Range request (opsional) — byte dibuka lewat backend di
            // masing-masing cabang (error → 500 "Read error", seperti lama).
            let range = headers
                .get(header::RANGE)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.strip_prefix("bytes="));

            if let Some(spec) = range {
                let mut parts = spec.splitn(2, '-');
                let start: u64 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
                let end: u64 = match parts.next() {
                    Some(p) if !p.is_empty() => p.parse().ok().unwrap_or(0),
                    _ => (file_size.max(1) - 1) as u64,
                };
                let len = end.saturating_sub(start) + 1;
                let byte_stream = match storage::get_stream(
                    state,
                    storage_location.as_deref(),
                    &file_path,
                    start,
                    Some(len),
                )
                .await
                {
                    Ok(s) => s,
                    Err(_) => {
                        return status_response(StatusCode::INTERNAL_SERVER_ERROR, "Read error")
                    }
                };
                let body = Body::from_stream(byte_stream);
                let mut resp = Response::new(body);
                *resp.status_mut() = StatusCode::PARTIAL_CONTENT;
                let h = resp.headers_mut();
                h.insert(header::CONTENT_TYPE, mime_value(&mime_type));
                h.insert(
                    header::CONTENT_RANGE,
                    HeaderValue::from_str(&format!("bytes {start}-{end}/{file_size}"))
                        .unwrap_or_else(|_| HeaderValue::from_static("bytes */*")),
                );
                h.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
                h.insert(
                    header::CONTENT_LENGTH,
                    HeaderValue::from_str(&len.to_string())
                        .unwrap_or_else(|_| HeaderValue::from_static("0")),
                );
                return resp;
            }

            // 200 penuh
            let byte_stream = match storage::get_stream(
                state,
                storage_location.as_deref(),
                &file_path,
                0,
                Some(file_size.max(0) as u64),
            )
            .await
            {
                Ok(s) => s,
                Err(_) => return status_response(StatusCode::INTERNAL_SERVER_ERROR, "Read error"),
            };
            let body = Body::from_stream(byte_stream);
            let mut resp = Response::new(body);
            let h = resp.headers_mut();
            h.insert(header::CONTENT_TYPE, mime_value(&mime_type));
            h.insert(
                header::CONTENT_LENGTH,
                HeaderValue::from_str(&file_size.max(0).to_string())
                    .unwrap_or_else(|_| HeaderValue::from_static("0")),
            );
            h.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
            h.insert(
                header::ETAG,
                HeaderValue::from_str(&make_etag(&id, Some(file_size)))
                    .unwrap_or_else(|_| HeaderValue::from_static("\"\"")),
            );
            resp
        }
        path::PathTarget::Root | path::PathTarget::Folder { .. } => {
            // GET pada collection → 200 dengan HTML sederhana (opsional)
            // Beberapa klien (rclone) mengirim GET untuk test koneksi.
            status_response(StatusCode::OK, "ravaa-drive WebDAV")
        }
        path::PathTarget::NotFound => status_response(StatusCode::NOT_FOUND, "Not Found"),
    }
}

async fn handle_head(state: &AppState, user: &AuthUser, path_str: &str) -> Response {
    let target = match path::resolve(state, &user.id, path_str).await {
        Ok(t) => t,
        Err(_) => return status_response(StatusCode::INTERNAL_SERVER_ERROR, "Internal error"),
    };

    match target {
        path::PathTarget::File {
            mime_type,
            file_size,
            ..
        } => {
            let mut resp = Response::new(Body::empty());
            let h = resp.headers_mut();
            h.insert(header::CONTENT_TYPE, mime_value(&mime_type));
            h.insert(
                header::CONTENT_LENGTH,
                HeaderValue::from_str(&file_size.max(0).to_string())
                    .unwrap_or_else(|_| HeaderValue::from_static("0")),
            );
            h.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
            resp
        }
        path::PathTarget::Root | path::PathTarget::Folder { .. } => no_content(),
        path::PathTarget::NotFound => status_response(StatusCode::NOT_FOUND, "Not Found"),
    }
}

fn mime_value(mime: &str) -> HeaderValue {
    HeaderValue::from_str(mime)
        .unwrap_or_else(|_| HeaderValue::from_static("application/octet-stream"))
}

// ── PUT ──────────────────────────────────────────────────────────────────

async fn handle_put(state: &AppState, user: &AuthUser, path_str: &str, body: Body) -> Response {
    // 1. Resolusi parent + leaf name
    let (parent_id, leaf) = match path::resolve_parent(state, &user.id, path_str).await {
        Ok(v) => v,
        Err(sqlx::Error::RowNotFound) => {
            return status_response(StatusCode::CONFLICT, "Parent collection does not exist");
        }
        Err(_) => return status_response(StatusCode::INTERNAL_SERVER_ERROR, "Internal error"),
    };
    if leaf.is_empty() {
        return status_response(StatusCode::BAD_REQUEST, "Invalid path");
    }

    // 2. Cek apakah parent valid (folder ada & bisa diakses)
    if let Some(ref pid) = parent_id {
        let perm = crate::files::permission::folder_permission(state, &user.id, Some(pid)).await;
        match perm {
            Ok(Some(crate::files::permission::Permission::View)) => {
                return status_response(StatusCode::FORBIDDEN, "Forbidden");
            }
            Ok(None) => {
                return status_response(StatusCode::CONFLICT, "Parent not found");
            }
            _ => {}
        }
    }

    // 3. Cek file yang sudah ada
    let existing = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"id\", \"fileSize\" FROM \"File\" \
         WHERE \"name\" = $1 AND \"folderId\" IS NOT DISTINCT FROM $2 AND \"ownerId\" = $3 AND \"isTrashed\" = false LIMIT 1"
    } else {
        "SELECT id, fileSize FROM File \
         WHERE name = ? AND folderId IS ? AND ownerId = ? AND isTrashed = 0 LIMIT 1"
    })
    .bind(&leaf)
    .bind(parent_id.as_deref())
    .bind(&user.id)
    .fetch_optional(&state.db)
    .await;

    let existing_row = match existing {
        Ok(r) => r,
        Err(_) => {
            return status_response(StatusCode::INTERNAL_SERVER_ERROR, "Internal error");
        }
    };

    // 4. Stream body ke file sementara
    let temp_dir = &state.config.upload_dir;
    let _ = tokio::fs::create_dir_all(temp_dir).await;
    let temp_path = temp_dir.join(format!(
        ".dav-{}-{}",
        std::process::id(),
        crate::util::new_id()
    ));

    let size = match stream_body_to_file(body, &temp_path).await {
        Ok(s) => s,
        Err(_) => {
            let _ = tokio::fs::remove_file(&temp_path).await;
            return status_response(StatusCode::INTERNAL_SERVER_ERROR, "Write error");
        }
    };

    // 5. Kuota
    let existing_size: i64 = existing_row
        .as_ref()
        .and_then(|r| r.get::<i64, _>("fileSize").into())
        .unwrap_or(0);
    let projected = user.storage_used - existing_size + size;
    if projected > user.storage_limit {
        let _ = tokio::fs::remove_file(&temp_path).await;
        return status_response(StatusCode::INSUFFICIENT_STORAGE, "Storage limit exceeded");
    }

    // 6. Lokasi tujuan
    let (loc_id, _root) = storage::get_best_storage_location(state).await;
    let rel_path = match storage::generate_stored_path(
        state,
        &user.id,
        parent_id.as_deref(),
        &leaf,
        loc_id.as_deref(),
    )
    .await
    {
        Ok(p) => p,
        Err(e) => {
            let _ = tokio::fs::remove_file(&temp_path).await;
            return status_response(StatusCode::INTERNAL_SERVER_ERROR, &e);
        }
    };
    if let Err(e) = storage::put_from_path(state, loc_id.as_deref(), &rel_path, &temp_path).await {
        let _ = tokio::fs::remove_file(&temp_path).await;
        return status_response(StatusCode::INTERNAL_SERVER_ERROR, &format!("move: {e}"));
    }

    // MIME type: tebak dari ekstensi
    let mime = mime_guess::from_path(&leaf)
        .first_or_octet_stream()
        .to_string();
    let now = crate::db::prisma_now();

    // 7a. Overwrite — transaksi: versi lama → update baris
    if let Some(ref row) = existing_row {
        let file_id: String = row.get("id");
        let tx_result: Result<(), ()> = async {
            let mut tx = state.db.begin().await.map_err(|_| ())?;

            // Simpan versi lama
            let old = sqlx::query(if cfg!(feature = "postgres") {
                "SELECT \"filePath\", \"storageLocation\", \"fileSize\", \"mimeType\" FROM \"File\" WHERE \"id\" = $1"
            } else {
                "SELECT filePath, storageLocation, fileSize, mimeType FROM File WHERE id = ?"
            })
            .bind(&file_id)
            .fetch_one(&mut *tx)
            .await
            .map_err(|_| ())?;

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
            .map_err(|_| ())?;

            // Update file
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
            .bind(size)
            .bind(&now)
            .bind(&file_id)
            .execute(&mut *tx)
            .await
            .map_err(|_| ())?;

            lifecycle::prune_old_versions(state, &mut tx, &file_id)
                .await
                .map_err(|_| ())?;

            tx.commit().await.map_err(|_| ())
        }
        .await;

        if tx_result.is_err() {
            storage::delete_file_bytes(state, &rel_path, loc_id.as_deref()).await;
            return status_response(StatusCode::INTERNAL_SERVER_ERROR, "Transaction failed");
        }

        // Activity log
        crate::activity::log(
            state,
            crate::activity::ActivityEvent {
                user_id: user.id.clone(),
                action: "upload".into(),
                target_type: "file".into(),
                target_id: Some(file_id.clone()),
                target_name: Some(leaf.clone()),
                details: None,
            },
        );

        // 204 — overwrite (+ETag: davfs2/neon membutuhkannya untuk
        // memperbarui cache lokal; tanpa itu close() dilaporkan EIO
        // walau isi sukses tertulis — RFC 4918 §9.7.1 SHOULD).
        let mut resp = Response::new(Body::empty());
        *resp.status_mut() = StatusCode::NO_CONTENT;
        resp.headers_mut().insert(
            header::ETAG,
            HeaderValue::from_str(&make_etag(&file_id, Some(size)))
                .unwrap_or_else(|_| HeaderValue::from_static("\"\"")),
        );
        return resp;
    }

    // 7b. File baru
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
    .bind(&leaf)
    .bind(parent_id.as_deref())
    .bind(&user.id)
    .bind(&rel_path)
    .bind(loc_id.as_deref())
    .bind(&mime)
    .bind(size)
    .bind(&now)
    .bind(&now)
    .execute(&state.db)
    .await;

    if insert.is_err() {
        storage::delete_file_bytes(state, &rel_path, loc_id.as_deref()).await;
        return status_response(StatusCode::INTERNAL_SERVER_ERROR, "Insert failed");
    }

    // Activity log
    crate::activity::log(
        state,
        crate::activity::ActivityEvent {
            user_id: user.id.clone(),
            action: "upload".into(),
            target_type: "file".into(),
            target_id: Some(id.clone()),
            target_name: Some(leaf.clone()),
            details: None,
        },
    );

    // 201 Created (+ETag — lihat catatan 204 di atas)
    let mut resp = Response::new(Body::empty());
    *resp.status_mut() = StatusCode::CREATED;
    resp.headers_mut().insert(
        header::LOCATION,
        HeaderValue::from_str(&format!("/webdav/{path_str}"))
            .unwrap_or_else(|_| HeaderValue::from_static("/")),
    );
    resp.headers_mut().insert(
        header::ETAG,
        HeaderValue::from_str(&make_etag(&id, Some(size)))
            .unwrap_or_else(|_| HeaderValue::from_static("\"\"")),
    );
    resp
}

// ── DELETE ───────────────────────────────────────────────────────────────

async fn handle_delete(state: &AppState, user: &AuthUser, path_str: &str) -> Response {
    let target = match path::resolve(state, &user.id, path_str).await {
        Ok(t) => t,
        Err(_) => return status_response(StatusCode::INTERNAL_SERVER_ERROR, "Internal error"),
    };

    match target {
        path::PathTarget::File { id, .. } => {
            // Soft delete
            let result = sqlx::query(if cfg!(feature = "postgres") {
                "UPDATE \"File\" SET \"isTrashed\" = true, \"updatedAt\" = $1::timestamptz WHERE \"id\" = $2 AND \"ownerId\" = $3"
            } else {
                "UPDATE File SET isTrashed = 1, updatedAt = ? WHERE id = ? AND ownerId = ?"
            })
            .bind(crate::db::prisma_now())
            .bind(&id)
            .bind(&user.id)
            .execute(&state.db)
            .await;

            match result {
                Ok(r) if r.rows_affected() > 0 => {
                    crate::activity::log(
                        state,
                        crate::activity::ActivityEvent {
                            user_id: user.id.clone(),
                            action: "delete".into(),
                            target_type: "file".into(),
                            target_id: Some(id.clone()),
                            target_name: None,
                            details: None,
                        },
                    );
                    no_content()
                }
                _ => status_response(StatusCode::NOT_FOUND, "Not Found"),
            }
        }
        path::PathTarget::Folder { id, .. } => {
            // Soft delete folder (anak-anak tersembunyi oleh flag masing-masing)
            let result = sqlx::query(if cfg!(feature = "postgres") {
                "UPDATE \"Folder\" SET \"isTrashed\" = true, \"updatedAt\" = $1::timestamptz WHERE \"id\" = $2 AND \"ownerId\" = $3"
            } else {
                "UPDATE Folder SET isTrashed = 1, updatedAt = ? WHERE id = ? AND ownerId = ?"
            })
            .bind(crate::db::prisma_now())
            .bind(&id)
            .bind(&user.id)
            .execute(&state.db)
            .await;

            match result {
                Ok(r) if r.rows_affected() > 0 => no_content(),
                _ => status_response(StatusCode::NOT_FOUND, "Not Found"),
            }
        }
        path::PathTarget::Root => status_response(StatusCode::FORBIDDEN, "Cannot delete root"),
        path::PathTarget::NotFound => status_response(StatusCode::NOT_FOUND, "Not Found"),
    }
}

// ── MKCOL ────────────────────────────────────────────────────────────────

async fn handle_mkcol(state: &AppState, user: &AuthUser, path_str: &str) -> Response {
    let (parent_id, leaf) = match path::resolve_parent(state, &user.id, path_str).await {
        Ok(v) => v,
        Err(sqlx::Error::RowNotFound) => {
            return status_response(StatusCode::CONFLICT, "Parent collection does not exist");
        }
        Err(_) => return status_response(StatusCode::INTERNAL_SERVER_ERROR, "Internal error"),
    };
    if leaf.is_empty() {
        return status_response(StatusCode::BAD_REQUEST, "Invalid path");
    }

    // Cek parent permission
    if let Some(ref pid) = parent_id {
        let perm = crate::files::permission::folder_permission(state, &user.id, Some(pid)).await;
        match perm {
            Ok(Some(crate::files::permission::Permission::View)) => {
                return status_response(StatusCode::FORBIDDEN, "Forbidden");
            }
            Ok(None) => {
                return status_response(StatusCode::CONFLICT, "Parent not found");
            }
            _ => {}
        }
    }

    // Cek duplikat (folder ATAU file dengan nama sama)
    let dup_folder = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"id\" FROM \"Folder\" WHERE \"name\" = $1 AND \"parentId\" IS NOT DISTINCT FROM $2 AND \"ownerId\" = $3 AND \"isTrashed\" = false LIMIT 1"
    } else {
        "SELECT id FROM Folder WHERE name = ? AND parentId IS ? AND ownerId = ? AND isTrashed = 0 LIMIT 1"
    })
    .bind(&leaf)
    .bind(parent_id.as_deref())
    .bind(&user.id)
    .fetch_optional(&state.db)
    .await;

    let dup_file = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"id\" FROM \"File\" WHERE \"name\" = $1 AND \"folderId\" IS NOT DISTINCT FROM $2 AND \"ownerId\" = $3 AND \"isTrashed\" = false LIMIT 1"
    } else {
        "SELECT id FROM File WHERE name = ? AND folderId IS ? AND ownerId = ? AND isTrashed = 0 LIMIT 1"
    })
    .bind(&leaf)
    .bind(parent_id.as_deref())
    .bind(&user.id)
    .fetch_optional(&state.db)
    .await;

    if matches!(dup_folder, Ok(Some(_))) || matches!(dup_file, Ok(Some(_))) {
        // RFC 4918: MKCOL pada resource yang sudah ada → 405
        return method_not_allowed();
    }

    let id = crate::util::new_id();
    let now = crate::db::prisma_now();
    let result = sqlx::query(if cfg!(feature = "postgres") {
        "INSERT INTO \"Folder\" (\"id\", \"name\", \"parentId\", \"ownerId\", \"isTrashed\", \"createdAt\", \"updatedAt\") \
         VALUES ($1, $2, $3, $4, false, $5::timestamptz, $6::timestamptz)"
    } else {
        "INSERT INTO Folder (id, name, parentId, ownerId, isTrashed, createdAt, updatedAt) \
         VALUES (?, ?, ?, ?, 0, ?, ?)"
    })
    .bind(&id)
    .bind(&leaf)
    .bind(parent_id.as_deref())
    .bind(&user.id)
    .bind(&now)
    .bind(&now)
    .execute(&state.db)
    .await;

    match result {
        Ok(_) => {
            let mut resp = Response::new(Body::empty());
            *resp.status_mut() = StatusCode::CREATED;
            resp.headers_mut().insert(
                header::LOCATION,
                HeaderValue::from_str(&format!("/webdav/{path_str}"))
                    .unwrap_or_else(|_| HeaderValue::from_static("/")),
            );
            resp
        }
        Err(_) => status_response(StatusCode::INTERNAL_SERVER_ERROR, "Insert failed"),
    }
}

// ── MOVE ─────────────────────────────────────────────────────────────────

async fn handle_move(
    state: &AppState,
    user: &AuthUser,
    path_str: &str,
    headers: &HeaderMap,
) -> Response {
    let dest_path = match parse_destination(headers) {
        Some(d) => d,
        None => return status_response(StatusCode::BAD_REQUEST, "Missing Destination header"),
    };
    let overwrite = parse_overwrite(headers);

    let target = match path::resolve(state, &user.id, path_str).await {
        Ok(t) => t,
        Err(_) => return status_response(StatusCode::INTERNAL_SERVER_ERROR, "Internal error"),
    };

    // Resolusi parent tujuan
    let (dest_parent, dest_leaf) = match path::resolve_parent(state, &user.id, &dest_path).await {
        Ok(v) => v,
        Err(sqlx::Error::RowNotFound) => {
            return status_response(
                StatusCode::CONFLICT,
                "Destination collection does not exist",
            );
        }
        Err(_) => return status_response(StatusCode::INTERNAL_SERVER_ERROR, "Internal error"),
    };
    if dest_leaf.is_empty() {
        return status_response(StatusCode::BAD_REQUEST, "Invalid destination");
    }

    // Cek apakah tujuan sudah ada
    let dest_exists_folder = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"id\" FROM \"Folder\" WHERE \"name\" = $1 AND \"parentId\" IS NOT DISTINCT FROM $2 AND \"ownerId\" = $3 AND \"isTrashed\" = false LIMIT 1"
    } else {
        "SELECT id FROM Folder WHERE name = ? AND parentId IS ? AND ownerId = ? AND isTrashed = 0 LIMIT 1"
    })
    .bind(&dest_leaf)
    .bind(dest_parent.as_deref())
    .bind(&user.id)
    .fetch_optional(&state.db)
    .await;

    let dest_exists_file = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"id\" FROM \"File\" WHERE \"name\" = $1 AND \"folderId\" IS NOT DISTINCT FROM $2 AND \"ownerId\" = $3 AND \"isTrashed\" = false LIMIT 1"
    } else {
        "SELECT id FROM File WHERE name = ? AND folderId IS ? AND ownerId = ? AND isTrashed = 0 LIMIT 1"
    })
    .bind(&dest_leaf)
    .bind(dest_parent.as_deref())
    .bind(&user.id)
    .fetch_optional(&state.db)
    .await;

    let dest_exists =
        matches!(dest_exists_folder, Ok(Some(_))) || matches!(dest_exists_file, Ok(Some(_)));

    if dest_exists && !overwrite {
        return status_response(StatusCode::PRECONDITION_FAILED, "Destination exists");
    }

    let now = crate::db::prisma_now();

    match target {
        path::PathTarget::File {
            id,
            file_path,
            storage_location,
            ..
        } => {
            // Jika tujuan ada & overwrite → hapus tujuan lama dulu
            if dest_exists {
                if let Ok(Some(row)) = dest_exists_file {
                    let old_id: String = row.get("id");
                    let _ = sqlx::query(if cfg!(feature = "postgres") {
                        "DELETE FROM \"File\" WHERE \"id\" = $1"
                    } else {
                        "DELETE FROM File WHERE id = ?"
                    })
                    .bind(&old_id)
                    .execute(&state.db)
                    .await;
                }
            }

            // Update nama + parent
            let result = sqlx::query(if cfg!(feature = "postgres") {
                "UPDATE \"File\" SET \"name\" = $1, \"folderId\" = $2, \"updatedAt\" = $3::timestamptz WHERE \"id\" = $4 AND \"ownerId\" = $5"
            } else {
                "UPDATE File SET name = ?, folderId = ?, updatedAt = ? WHERE id = ? AND ownerId = ?"
            })
            .bind(&dest_leaf)
            .bind(dest_parent.as_deref())
            .bind(&now)
            .bind(&id)
            .bind(&user.id)
            .execute(&state.db)
            .await;

            match result {
                Ok(r) if r.rows_affected() > 0 => {
                    let _ = (file_path, storage_location); // tidak perlu pindah bytes
                    if dest_exists {
                        no_content() // 204 — overwrite
                    } else {
                        let mut resp = Response::new(Body::empty());
                        *resp.status_mut() = StatusCode::CREATED;
                        resp
                    }
                }
                _ => status_response(StatusCode::NOT_FOUND, "Not Found"),
            }
        }
        path::PathTarget::Folder { id, .. } => {
            if dest_exists {
                if let Ok(Some(row)) = dest_exists_folder {
                    let old_id: String = row.get("id");
                    let _ = sqlx::query(if cfg!(feature = "postgres") {
                        "DELETE FROM \"Folder\" WHERE \"id\" = $1"
                    } else {
                        "DELETE FROM Folder WHERE id = ?"
                    })
                    .bind(&old_id)
                    .execute(&state.db)
                    .await;
                }
            }

            let result = sqlx::query(if cfg!(feature = "postgres") {
                "UPDATE \"Folder\" SET \"name\" = $1, \"parentId\" = $2, \"updatedAt\" = $3::timestamptz WHERE \"id\" = $4 AND \"ownerId\" = $5"
            } else {
                "UPDATE Folder SET name = ?, parentId = ?, updatedAt = ? WHERE id = ? AND ownerId = ?"
            })
            .bind(&dest_leaf)
            .bind(dest_parent.as_deref())
            .bind(&now)
            .bind(&id)
            .bind(&user.id)
            .execute(&state.db)
            .await;

            match result {
                Ok(r) if r.rows_affected() > 0 => {
                    if dest_exists {
                        no_content()
                    } else {
                        let mut resp = Response::new(Body::empty());
                        *resp.status_mut() = StatusCode::CREATED;
                        resp
                    }
                }
                _ => status_response(StatusCode::NOT_FOUND, "Not Found"),
            }
        }
        path::PathTarget::Root => status_response(StatusCode::FORBIDDEN, "Cannot move root"),
        path::PathTarget::NotFound => status_response(StatusCode::NOT_FOUND, "Not Found"),
    }
}

// ── COPY ─────────────────────────────────────────────────────────────────

async fn handle_copy(
    state: &AppState,
    user: &AuthUser,
    path_str: &str,
    headers: &HeaderMap,
) -> Response {
    let dest_path = match parse_destination(headers) {
        Some(d) => d,
        None => return status_response(StatusCode::BAD_REQUEST, "Missing Destination header"),
    };
    let overwrite = parse_overwrite(headers);

    let target = match path::resolve(state, &user.id, path_str).await {
        Ok(t) => t,
        Err(_) => return status_response(StatusCode::INTERNAL_SERVER_ERROR, "Internal error"),
    };

    let (dest_parent, dest_leaf) = match path::resolve_parent(state, &user.id, &dest_path).await {
        Ok(v) => v,
        Err(sqlx::Error::RowNotFound) => {
            return status_response(
                StatusCode::CONFLICT,
                "Destination collection does not exist",
            );
        }
        Err(_) => return status_response(StatusCode::INTERNAL_SERVER_ERROR, "Internal error"),
    };
    if dest_leaf.is_empty() {
        return status_response(StatusCode::BAD_REQUEST, "Invalid destination");
    }

    // Cek tujuan
    let dest_exists_file = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"id\" FROM \"File\" WHERE \"name\" = $1 AND \"folderId\" IS NOT DISTINCT FROM $2 AND \"ownerId\" = $3 AND \"isTrashed\" = false LIMIT 1"
    } else {
        "SELECT id FROM File WHERE name = ? AND folderId IS ? AND ownerId = ? AND isTrashed = 0 LIMIT 1"
    })
    .bind(&dest_leaf)
    .bind(dest_parent.as_deref())
    .bind(&user.id)
    .fetch_optional(&state.db)
    .await;

    let dest_exists = matches!(dest_exists_file, Ok(Some(_)));
    if dest_exists && !overwrite {
        return status_response(StatusCode::PRECONDITION_FAILED, "Destination exists");
    }

    match target {
        path::PathTarget::File {
            file_path,
            storage_location,
            file_size,
            mime_type,
            ..
        } => {
            // Hapus tujuan lama bila overwrite
            if dest_exists {
                if let Ok(Some(row)) = dest_exists_file {
                    let old_id: String = row.get("id");
                    let _ = sqlx::query(if cfg!(feature = "postgres") {
                        "DELETE FROM \"File\" WHERE \"id\" = $1"
                    } else {
                        "DELETE FROM File WHERE id = ?"
                    })
                    .bind(&old_id)
                    .execute(&state.db)
                    .await;
                }
            }

            // Copy bytes lewat backend (lokasi asal/tujuan bisa berbeda)
            let (loc_id, _root) = storage::get_best_storage_location(state).await;
            let rel_dest = match storage::generate_stored_path(
                state,
                &user.id,
                dest_parent.as_deref(),
                &dest_leaf,
                loc_id.as_deref(),
            )
            .await
            {
                Ok(p) => p,
                Err(e) => return status_response(StatusCode::INTERNAL_SERVER_ERROR, &e),
            };
            if let Err(e) = storage::copy_bytes(
                state,
                storage_location.as_deref(),
                &file_path,
                loc_id.as_deref(),
                &rel_dest,
            )
            .await
            {
                return status_response(StatusCode::INTERNAL_SERVER_ERROR, &format!("copy: {e}"));
            }

            // Insert baris baru
            let id = crate::util::new_id();
            let now = crate::db::prisma_now();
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
            .bind(&dest_leaf)
            .bind(dest_parent.as_deref())
            .bind(&user.id)
            .bind(&rel_dest)
            .bind(loc_id.as_deref())
            .bind(&mime_type)
            .bind(file_size)
            .bind(&now)
            .bind(&now)
            .execute(&state.db)
            .await;

            if insert.is_err() {
                storage::delete_file_bytes(state, &rel_dest, loc_id.as_deref()).await;
                return status_response(StatusCode::INTERNAL_SERVER_ERROR, "Insert failed");
            }

            if dest_exists {
                no_content()
            } else {
                let mut resp = Response::new(Body::empty());
                *resp.status_mut() = StatusCode::CREATED;
                resp
            }
        }
        path::PathTarget::Folder { .. } => {
            // Copy folder — copy rekursif (sederhana: hanya folder itu sendiri,
            // file di dalamnya tidak dicopy untuk initial implementation)
            let id = crate::util::new_id();
            let now = crate::db::prisma_now();
            let insert = sqlx::query(if cfg!(feature = "postgres") {
                "INSERT INTO \"Folder\" (\"id\", \"name\", \"parentId\", \"ownerId\", \"isTrashed\", \"createdAt\", \"updatedAt\") \
                 VALUES ($1, $2, $3, $4, false, $5::timestamptz, $6::timestamptz)"
            } else {
                "INSERT INTO Folder (id, name, parentId, ownerId, isTrashed, createdAt, updatedAt) \
                 VALUES (?, ?, ?, ?, 0, ?, ?)"
            })
            .bind(&id)
            .bind(&dest_leaf)
            .bind(dest_parent.as_deref())
            .bind(&user.id)
            .bind(&now)
            .bind(&now)
            .execute(&state.db)
            .await;

            match insert {
                Ok(_) => {
                    let mut resp = Response::new(Body::empty());
                    *resp.status_mut() = StatusCode::CREATED;
                    resp
                }
                Err(_) => status_response(StatusCode::INTERNAL_SERVER_ERROR, "Insert failed"),
            }
        }
        path::PathTarget::Root => status_response(StatusCode::FORBIDDEN, "Cannot copy root"),
        path::PathTarget::NotFound => status_response(StatusCode::NOT_FOUND, "Not Found"),
    }
}

// ── LOCK / UNLOCK ────────────────────────────────────────────────────────

/// LOCK — return lock token palsu (kompatibilitas klien).
/// Lock tidak disimpan; cukup untuk membuat Finder/Explorer senang.
fn handle_lock(path: &str) -> Response {
    let token = format!(
        "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
        rand::random::<u32>(),
        rand::random::<u16>(),
        rand::random::<u16>(),
        rand::random::<u16>(),
        rand::random::<u64>() & 0xffff_ffff_ffff,
    );
    let lockroot = if path.is_empty() {
        "/webdav".to_string()
    } else {
        format!("/webdav/{path}")
    };
    let mut resp = xml_response(StatusCode::OK, xml::lock_xml(&token, &lockroot));
    // RFC 4918 §9.10.4: respons LOCK wajib menyertakan header Lock-Token
    // — parser davfs2/neon menentukannya dari header ini; tanpa itu
    // davfs2 menganggap LOCK gagal dan tulis via mount mati dengan
    // EIO sebelum PUT sempat terkirim.
    resp.headers_mut().insert(
        "Lock-Token",
        HeaderValue::from_str(&format!("<opaquelocktoken:{token}>"))
            .unwrap_or_else(|_| HeaderValue::from_static("<opaquelocktoken:0>")),
    );
    resp
}

/// UNLOCK — selalu 204 (lock tidak pernah disimpan).
fn handle_unlock() -> Response {
    no_content()
}
