//! `GET /api/files/{fileId}/download` dan `/raw` — streaming byte file.
//!
//! Akses: sesi (cookie/Bearer/`ravaa_`) **atau** `?token=` share link
//! (password via `?password=` atau cookie `share_<token>` — cookie itu tak
//! pernah di-set server mana pun, tapi tetap dibaca seperti kode lama).
//!
//! Quirk yang dipertahankan:
//! - tanpa sesi & tanpa token → 401 (peran middleware lama);
//! - akses gagal → **403** `Access denied` (404 hanya mungkin saat race
//!   setelah checkAccess lolos);
//! - `download`: tanpa Range/ETag/Cache-Control, `Content-Disposition`
//!   memakai `encodeURIComponent(nama)`;
//! - `raw`: ETag `"<id>-<size>"`, mime teks tidak di-cache,
//!   `If-None-Match` → 304 **hanya** dengan header `Cache-Control`,
//!   Range satu bagian → 206.

use axum::{
    body::Body,
    extract::{Path, Query, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use sqlx::Row;

use crate::error::{ApiError, ApiResult};
use crate::files::{permission, share_link};
use crate::state::AppState;

#[derive(Debug, Default, Deserialize)]
pub struct BytesQuery {
    pub token: Option<String>,
    pub password: Option<String>,
}

/// Password share: `?password=` → cookie `share_<token>` → None.
pub(crate) fn cookie_password(headers: &HeaderMap, token: &str) -> Option<String> {
    let cookie_header = headers.get(header::COOKIE)?.to_str().ok()?;
    let key = format!("share_{token}=");
    for part in cookie_header.split(';') {
        let part = part.trim();
        if let Some(v) = part.strip_prefix(&key) {
            if !v.is_empty() {
                return Some(v.to_string());
            }
        }
    }
    None
}

/// `checkAccess` — urutan identik kode lama: owner → token link → share
/// sesi → tolak. File hilang / token invalid → `false` (semua → 403).
async fn check_access(
    state: &AppState,
    headers: &HeaderMap,
    file_id: &str,
    q: &BytesQuery,
    for_download: bool,
) -> bool {
    let file = match sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"ownerId\", \"folderId\", \"isTrashed\" FROM \"File\" WHERE \"id\" = $1"
    } else {
        "SELECT ownerId, folderId, isTrashed FROM File WHERE id = ?"
    })
    .bind(file_id)
    .fetch_optional(&state.db)
    .await
    {
        Ok(Some(r)) => r,
        _ => return false,
    };

    // 1. pemilik (sesi)
    let session = crate::auth::user_from_headers(state, headers).await;
    if let Some(user) = &session {
        if file.get::<String, _>("ownerId") == user.id {
            return true;
        }
    }

    // DIPERBAIKI (bug versi lama): file yang di-trash — atau terkubur di
    // dalam folder yang di-trash — tersembunyi dari SEMUA jalur share di
    // bawah ini (link maupun sesi penerima). Pemilik tetap lolos di atas.
    if file.get::<bool, _>("isTrashed") {
        return false;
    }
    if let Some(folder) = file.get::<Option<String>, _>("folderId") {
        if permission::folder_hidden_by_trash(state, &folder).await {
            return false;
        }
    }

    // 2. token link — kegagalan jatuh ke cek share sesi (bukan blokir)
    if let Some(token) = q.token.as_deref().filter(|t| !t.is_empty()) {
        let password = q
            .password
            .clone()
            .or_else(|| cookie_password(headers, token));
        if let Ok(access) = share_link::validate_link_access(
            state,
            Some(token),
            password.as_deref(),
            /* increment */ for_download, // download: iya; raw: tidak
        )
        .await
        {
            // download wajib allowDownload; raw bebas (quirk)
            if for_download && !access.share.allow_download {
                // jatuh ke cek sesi
            } else {
                let share = &access.share;
                if share.shareable_type == "file" && share.shareable_id == file_id {
                    return true;
                }
                if share.shareable_type == "folder" {
                    if let Some(folder) = file.get::<Option<String>, _>("folderId") {
                        if folder == share.shareable_id
                            || is_descendant(state, &folder, &share.shareable_id).await
                        {
                            return true;
                        }
                    }
                }
            }
        }
    }

    // 3. share sesi: file langsung ATAU folder (leluhur) terbagikan
    if let Some(user) = &session {
        let direct = sqlx::query(if cfg!(feature = "postgres") {
            "SELECT \"id\" FROM \"Share\" \
             WHERE \"shareableType\" = 'file' AND \"shareableId\" = $1 AND \"sharedWithId\" = $2 \
               AND \"recipientRemovedAt\" IS NULL LIMIT 1"
        } else {
            "SELECT id FROM Share \
             WHERE shareableType = 'file' AND shareableId = ? AND sharedWithId = ? \
               AND recipientRemovedAt IS NULL LIMIT 1"
        })
        .bind(file_id)
        .bind(&user.id)
        .fetch_optional(&state.db)
        .await
        .unwrap_or(None);
        if direct.is_some() {
            return true;
        }
        if let Some(folder) = file.get::<Option<String>, _>("folderId") {
            if permission::folder_or_ancestor_shared(state, &folder, &user.id)
                .await
                .unwrap_or(false)
            {
                return true;
            }
        }
    }

    false
}

/// `isFolderDescendant(folder, ancestor)` — naik ke akar, cap 100.
pub(crate) async fn is_descendant(state: &AppState, folder: &str, ancestor: &str) -> bool {
    let mut current = Some(folder.to_string());
    let mut depth = 0;
    while let Some(id) = current {
        if depth > 100 {
            return false;
        }
        if id == ancestor {
            return true;
        }
        let row = sqlx::query(if cfg!(feature = "postgres") {
            "SELECT \"parentId\" FROM \"Folder\" WHERE \"id\" = $1"
        } else {
            "SELECT parentId FROM Folder WHERE id = ?"
        })
        .bind(&id)
        .fetch_optional(&state.db)
        .await
        .ok()
        .flatten();
        current = row.and_then(|r| r.get::<Option<String>, _>("parentId"));
        depth += 1;
    }
    false
}

/// Gerbang auth: tanpa sesi & tanpa `?token=` → 401 (peran middleware lama).
fn auth_gate(headers: &HeaderMap, q: &BytesQuery) -> ApiResult<()> {
    let has_session = crate::auth::extract_token_from_headers(headers).is_some();
    let has_token = q.token.as_deref().is_some_and(|t| !t.is_empty());
    if !has_session && !has_token {
        return Err(ApiError::unauthorized("Unauthorized"));
    }
    Ok(())
}

async fn load_file(state: &AppState, file_id: &str) -> ApiResult<(String, String, i64)> {
    let row = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"name\", \"mimeType\", \"fileSize\" FROM \"File\" WHERE \"id\" = $1"
    } else {
        "SELECT name, mimeType, fileSize FROM File WHERE id = ?"
    })
    .bind(file_id)
    .fetch_optional(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;
    let Some(row) = row else {
        return Err(ApiError::not_found("File not found"));
    };
    Ok((row.get("name"), row.get("mimeType"), row.get("fileSize")))
}

fn server_error() -> Response {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        axum::Json(serde_json::json!({ "success": false, "error": "Internal server error" })),
    )
        .into_response()
}

/// Buka handle byte file (lokasi default bila `storageLocation` null).
async fn open_bytes(state: &AppState, file_id: &str) -> Result<tokio::fs::File, Response> {
    let row = match sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"filePath\", \"storageLocation\" FROM \"File\" WHERE \"id\" = $1"
    } else {
        "SELECT filePath, storageLocation FROM File WHERE id = ?"
    })
    .bind(file_id)
    .fetch_optional(&state.db)
    .await
    {
        Ok(Some(r)) => r,
        _ => return Err(server_error()),
    };
    let rel: String = row.get("filePath");
    let loc: Option<String> = row.get("storageLocation");
    let full = match crate::files::storage::resolve_full_path(state, loc.as_deref(), &rel).await {
        Ok(p) => p,
        Err(_) => return Err(server_error()),
    };
    match tokio::fs::File::open(&full).await {
        Ok(f) => Ok(f),
        Err(_) => Err(server_error()),
    }
}

/// Stream byte: seek lalu baca sampai `len` byte (bila Some).
pub(crate) async fn stream(file: tokio::fs::File, offset: u64, len: Option<u64>) -> Body {
    use tokio::io::AsyncSeekExt;
    use tokio_util::io::ReaderStream;

    let mut file = file;
    if file.seek(std::io::SeekFrom::Start(offset)).await.is_err() {
        return Body::empty();
    }
    let reader = ReaderStream::new(file);
    let limit = len.unwrap_or(u64::MAX);

    let limited = futures::stream::unfold((reader, limit), |(mut r, rem)| async move {
        if rem == 0 {
            return None;
        }
        use futures::StreamExt;
        match r.next().await {
            Some(Ok(chunk)) => {
                let take = (chunk.len() as u64).min(rem) as usize;
                let out = chunk.slice(..take);
                Some((Ok::<_, std::io::Error>(out), (r, rem - take as u64)))
            }
            Some(Err(e)) => Some((Err(e), (r, rem))),
            None => None,
        }
    });
    Body::from_stream(limited)
}

/// `GET /api/files/{fileId}/download` — lampiran (tanpa Range/ETag).
#[utoipa::path(
    get,
    path = "/api/files/{fileId}/download",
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
    headers: HeaderMap,
    Path(file_id): Path<String>,
    Query(q): Query<BytesQuery>,
) -> ApiResult<Response> {
    auth_gate(&headers, &q)?;
    if !check_access(&state, &headers, &file_id, &q, true).await {
        return Err(ApiError::forbidden("Access denied"));
    }

    let (name, mime, size) = load_file(&state, &file_id).await?;
    let file = open_bytes(&state, &file_id)
        .await
        .map_err(|_| ApiError::internal("read"))?;

    // Content-Disposition: filename="<encodeURIComponent(nama)>"
    let enc: String = name.chars().map(encode_uri_component_char).collect();

    let body = stream(file, 0, Some(size.max(0) as u64)).await;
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
        HeaderValue::from_str(&size.max(0).to_string())
            .unwrap_or_else(|_| HeaderValue::from_static("0")),
    );
    Ok(resp)
}

/// Satu karakter → bentuk encodeURIComponent (unreserved dipertahankan).
pub(crate) fn encode_uri_component_char(c: char) -> String {
    match c {
        'A'..='Z'
        | 'a'..='z'
        | '0'..='9'
        | '-'
        | '_'
        | '.'
        | '~'
        | '!'
        | '*'
        | '\''
        | '('
        | ')' => c.to_string(),
        _ => {
            let mut buf = [0u8; 4];
            let s = c.encode_utf8(&mut buf);
            s.bytes()
                .map(|b| format!("%{b:02X}"))
                .collect::<Vec<_>>()
                .join("")
        }
    }
}

/// `GET /api/files/{fileId}/raw` — tampilan inline (ETag/304/Range).
#[utoipa::path(
    get,
    path = "/api/files/{fileId}/raw",
    tag = "files",
    security(("ravaa_session" = [])),
    responses(
        (status = 200, description = "Berhasil", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
        (status = 404, description = "Tidak ditemukan", body = Value),
    )
)]
pub async fn raw(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(file_id): Path<String>,
    Query(q): Query<BytesQuery>,
) -> ApiResult<Response> {
    auth_gate(&headers, &q)?;
    if !check_access(&state, &headers, &file_id, &q, false).await {
        return Err(ApiError::forbidden("Access denied"));
    }

    let (_name, mime, size) = load_file(&state, &file_id).await?;
    let etag = format!("\"{file_id}-{size}\"");
    let is_text =
        mime.starts_with("text/") || mime == "application/json" || mime == "application/javascript";
    let cache_control = if is_text {
        "no-store, no-cache, must-revalidate, proxy-revalidate"
    } else {
        "public, max-age=31536000, immutable"
    };

    // If-None-Match cocok → 304 HANYA dengan Cache-Control (tanpa ETag).
    if let Some(inm) = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
    {
        if inm == etag {
            let mut resp = Response::new(Body::empty());
            *resp.status_mut() = StatusCode::NOT_MODIFIED;
            resp.headers_mut().insert(
                header::CACHE_CONTROL,
                HeaderValue::from_static(cache_control),
            );
            return Ok(resp);
        }
    }

    // Range tunggal: bytes=start[-end] (tanpa validasi ketat — ikut lama)
    let range = headers
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("bytes="));

    let file = open_bytes(&state, &file_id)
        .await
        .map_err(|_| ApiError::internal("read"))?;

    if let Some(spec) = range {
        let mut parts = spec.splitn(2, '-');
        let start: u64 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
        let end: u64 = match parts.next() {
            Some(p) if !p.is_empty() => p.parse().ok().unwrap_or(0),
            _ => (size.max(1) - 1) as u64,
        };
        let len = end.saturating_sub(start) + 1;
        let body = stream(file, start, Some(len)).await;
        let mut resp = Response::new(body);
        *resp.status_mut() = StatusCode::PARTIAL_CONTENT;
        let h = resp.headers_mut();
        h.insert(header::CONTENT_TYPE, mime_value(&mime));
        h.insert(
            header::CONTENT_RANGE,
            HeaderValue::from_str(&format!("bytes {start}-{end}/{size}"))
                .unwrap_or_else(|_| HeaderValue::from_static("bytes */*")),
        );
        h.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
        h.insert(
            header::CONTENT_LENGTH,
            HeaderValue::from_str(&len.to_string())
                .unwrap_or_else(|_| HeaderValue::from_static("0")),
        );
        h.insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static(cache_control),
        );
        h.insert(
            header::ETAG,
            HeaderValue::from_str(&etag).unwrap_or_else(|_| HeaderValue::from_static("\"\"")),
        );
        return Ok(resp);
    }

    // 200 penuh
    let body = stream(file, 0, Some(size.max(0) as u64)).await;
    let mut resp = Response::new(body);
    let h = resp.headers_mut();
    h.insert(header::CONTENT_TYPE, mime_value(&mime));
    h.insert(
        header::CONTENT_LENGTH,
        HeaderValue::from_str(&size.max(0).to_string())
            .unwrap_or_else(|_| HeaderValue::from_static("0")),
    );
    h.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(cache_control),
    );
    h.insert(
        header::ETAG,
        HeaderValue::from_str(&etag).unwrap_or_else(|_| HeaderValue::from_static("\"\"")),
    );
    Ok(resp)
}

pub(crate) fn mime_value(mime: &str) -> HeaderValue {
    HeaderValue::from_str(mime)
        .unwrap_or_else(|_| HeaderValue::from_static("application/octet-stream"))
}
