//! `GET /api/files/{fileId}/thumb` — mirror `app/api/files/[fileId]/thumb/route.ts`.
//!
//! Kontrak lama dipertahankan: akses (pemilik / token link / share sesi),
//! ETag `"{id}-{size}-{mtime}"` + 304, SVG disajikan apa adanya, cache WebP
//! 480px di `<uploads>/../thumbs/{fileId}.webp` (invalidasi bila sumber lebih
//! baru), generate gagal → sajikan berkas ASLI, non-image → 400 "Not an image".
//!
//! Ekstensi sesuai permintaan: berkas `video/*` juga dilayani — poster frame
//! diekstrak via ffmpeg (cache sama), sehingga kartu video di grid memakai
//! thumbnail server dengan overlay tombol play (ala Google Drive). Bila ekstraksi
//! gagal → 400 "Not an image" (kontrak route lama untuk video) dan frontend
//! jatuh ke `<video>` seperti perilaku lama.

use super::bytes::{cookie_password, is_descendant};
use crate::auth::{self, AuthUser};
use crate::files::{permission, share_link, storage};
use crate::state::AppState;
use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use sqlx::Row;
use std::collections::HashMap;
use std::num::NonZeroU32;
use std::path::{Path as StdPath, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime};

// Grid kartu render ~200-300px; 480px menutup 2x retina tanpa pemborosan.
const THUMB_SIZE: u32 = 480;
const THUMB_QUALITY: f32 = 78.0;

#[derive(Deserialize)]
pub struct ThumbQuery {
    token: Option<String>,
    password: Option<String>,
}

#[utoipa::path(
    get,
    path = "/api/files/{fileId}/thumb",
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
    headers: HeaderMap,
    Path(file_id): Path<String>,
    Query(q): Query<ThumbQuery>,
) -> Response {
    serve(&state, &headers, &file_id, &q).await
}

/// Balasan teks polos — route lama memakai `new Response("...", {status})`
/// (bukan JSON `{success:false}`). Semua pemanggil memakai literal statis.
/// Ekstensi video yang dikenal — dipakai saat mime DB bukan `video/*`
/// (upload tanpa `Content-Type` → `application/octet-stream`).
fn has_video_ext(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    matches!(
        lower.rsplit('.').next().unwrap_or(""),
        "mp4"
            | "m4v"
            | "mkv"
            | "webm"
            | "mov"
            | "avi"
            | "wmv"
            | "flv"
            | "3gp"
            | "ts"
            | "mpg"
            | "mpeg"
    )
}

fn text(status: StatusCode, msg: &'static str) -> Response {
    (status, msg).into_response()
}

#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
async fn serve(state: &AppState, headers: &HeaderMap, file_id: &str, q: &ThumbQuery) -> Response {
    // JS truthiness: `?token=` (string kosong) dianggap TANPA token.
    let token = q.token.as_deref().filter(|t| !t.is_empty());
    let password = q
        .password
        .clone()
        .or_else(|| token.and_then(|t| cookie_password(headers, t)));

    // `getServerAuth()` dalam try/catch — sesi opsional, kegagalan = anonim.
    let user = auth::user_from_headers(state, headers).await;

    let row = match sqlx::query(
        "SELECT ownerId, folderId, mimeType, name, filePath, storageLocation, isTrashed, fileSize, updatedAt FROM File WHERE id = ?",
    )
    .bind(file_id)
    .fetch_optional(&state.db)
    .await
    {
        Ok(Some(r)) => r,
        Ok(None) => return text(StatusCode::NOT_FOUND, "Not found"),
        Err(e) => {
            tracing::error!(error = %e, "thumb: baca baris File");
            return text(StatusCode::INTERNAL_SERVER_ERROR, "Internal server error");
        }
    };

    // Kontrol akses (anti-enumeration): tanpa sesi & tanpa token → 404;
    // ada sesi/token tapi tanpa akses → 403.
    if !has_thumb_access(
        state,
        &row,
        file_id,
        user.as_ref(),
        token,
        password.as_deref(),
    )
    .await
    {
        if user.is_none() && token.is_none() {
            return text(StatusCode::NOT_FOUND, "Not found");
        }
        return text(StatusCode::FORBIDDEN, "Access denied");
    }

    let mime: String = row.get("mimeType");
    let name: String = row.get("name");
    // Ekstensi video ikut dilayani: upload tanpa `Content-Type` (mis. dari
    // HP) tersimpan `application/octet-stream` meski isinya video — kalau
    // hanya mime, 3 video begitu tak pernah dapat poster.
    if !mime.starts_with("image/") && !mime.starts_with("video/") && !has_video_ext(&name) {
        return text(StatusCode::BAD_REQUEST, "Not an image");
    }

    let rel: String = row.get("filePath");
    let loc: Option<String> = row.get("storageLocation");
    let src = match source_meta(
        state,
        loc.as_deref(),
        &rel,
        row.get::<i64, _>("fileSize"),
        updated_ms(&row),
    )
    .await
    {
        Ok(m) => m,
        Err(e) => {
            tracing::error!(error = %e, "thumb: sumber thumbnail");
            return text(StatusCode::INTERNAL_SERVER_ERROR, "Internal server error");
        }
    };
    let size = src.size;
    let mtime = src.mtime;
    let etag = format!("\"{file_id}-{size}-{}\"", mtime_ms(&mtime));

    if headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        == Some(etag.as_str())
    {
        return StatusCode::NOT_MODIFIED.into_response();
    }

    // SVG = vektor kecil — sajikan "as-is" (lebih baik daripada rasterisasi).
    if mime == "image/svg+xml" {
        return original_response(
            state,
            loc.as_deref(),
            &rel,
            src.local.as_deref(),
            &mime,
            size,
            &etag,
        )
        .await;
    }

    let thumb_path = thumb_dir(state).join(format!("{file_id}.webp"));
    let gen = ensure_thumb(
        state,
        loc.as_deref(),
        &rel,
        src.local.as_deref(),
        &mime,
        &thumb_path,
        mtime,
    )
    .await;

    if let Err(GenerateError::Video) = gen {
        // Video gagal diekstrak (ffmpeg absen/timeout/codec tak didukung) →
        // kembali ke kontrak route lama: non-image → 400 "Not an image".
        return text(StatusCode::BAD_REQUEST, "Not an image");
    }
    if gen.is_ok() {
        if let Ok(bytes) = tokio::fs::read(&thumb_path).await {
            return webp_response(bytes, &etag);
        }
    }

    // Gambar gagal generate (sumber korup/format tak didukung) → streaming
    // berkas ASLI supaya grid tetap jalan (fallback route lama).
    original_response(
        state,
        loc.as_deref(),
        &rel,
        src.local.as_deref(),
        &mime,
        size,
        &etag,
    )
    .await
}

#[cfg(feature = "postgres")]
async fn serve(state: &AppState, headers: &HeaderMap, file_id: &str, q: &ThumbQuery) -> Response {
    // JS truthiness: `?token=` (string kosong) dianggap TANPA token.
    let token = q.token.as_deref().filter(|t| !t.is_empty());
    let password = q
        .password
        .clone()
        .or_else(|| token.and_then(|t| cookie_password(headers, t)));

    // `getServerAuth()` dalam try/catch — sesi opsional, kegagalan = anonim.
    let user = auth::user_from_headers(state, headers).await;

    let row = match sqlx::query(
        "SELECT \"ownerId\", \"folderId\", \"mimeType\", \"name\", \"filePath\", \"storageLocation\", \"isTrashed\", \"fileSize\", \"updatedAt\" FROM \"File\" WHERE \"id\" = $1",
    )
    .bind(file_id)
    .fetch_optional(&state.db)
    .await
    {
        Ok(Some(r)) => r,
        Ok(None) => return text(StatusCode::NOT_FOUND, "Not found"),
        Err(e) => {
            tracing::error!(error = %e, "thumb: baca baris File");
            return text(StatusCode::INTERNAL_SERVER_ERROR, "Internal server error");
        }
    };

    // Kontrol akses (anti-enumeration): tanpa sesi & tanpa token → 404;
    // ada sesi/token tapi tanpa akses → 403.
    if !has_thumb_access(
        state,
        &row,
        file_id,
        user.as_ref(),
        token,
        password.as_deref(),
    )
    .await
    {
        if user.is_none() && token.is_none() {
            return text(StatusCode::NOT_FOUND, "Not found");
        }
        return text(StatusCode::FORBIDDEN, "Access denied");
    }

    let mime: String = row.get("mimeType");
    let name: String = row.get("name");
    // Ekstensi video ikut dilayani: upload tanpa `Content-Type` (mis. dari
    // HP) tersimpan `application/octet-stream` meski isinya video — kalau
    // hanya mime, 3 video begitu tak pernah dapat poster.
    if !mime.starts_with("image/") && !mime.starts_with("video/") && !has_video_ext(&name) {
        return text(StatusCode::BAD_REQUEST, "Not an image");
    }

    let rel: String = row.get("filePath");
    let loc: Option<String> = row.get("storageLocation");
    let src = match source_meta(
        state,
        loc.as_deref(),
        &rel,
        row.get::<i64, _>("fileSize"),
        updated_ms(&row),
    )
    .await
    {
        Ok(m) => m,
        Err(e) => {
            tracing::error!(error = %e, "thumb: sumber thumbnail");
            return text(StatusCode::INTERNAL_SERVER_ERROR, "Internal server error");
        }
    };
    let size = src.size;
    let mtime = src.mtime;
    let etag = format!("\"{file_id}-{size}-{}\"", mtime_ms(&mtime));

    if headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        == Some(etag.as_str())
    {
        return StatusCode::NOT_MODIFIED.into_response();
    }

    // SVG = vektor kecil — sajikan "as-is" (lebih baik daripada rasterisasi).
    if mime == "image/svg+xml" {
        return original_response(
            state,
            loc.as_deref(),
            &rel,
            src.local.as_deref(),
            &mime,
            size,
            &etag,
        )
        .await;
    }

    let thumb_path = thumb_dir(state).join(format!("{file_id}.webp"));
    let gen = ensure_thumb(
        state,
        loc.as_deref(),
        &rel,
        src.local.as_deref(),
        &mime,
        &thumb_path,
        mtime,
    )
    .await;

    if let Err(GenerateError::Video) = gen {
        // Video gagal diekstrak (ffmpeg absen/timeout/codec tak didukung) →
        // kembali ke kontrak route lama: non-image → 400 "Not an image".
        return text(StatusCode::BAD_REQUEST, "Not an image");
    }
    if gen.is_ok() {
        if let Ok(bytes) = tokio::fs::read(&thumb_path).await {
            return webp_response(bytes, &etag);
        }
    }

    // Gambar gagal generate (sumber korup/format tak didukung) → streaming
    // berkas ASLI supaya grid tetap jalan (fallback route lama).
    original_response(
        state,
        loc.as_deref(),
        &rel,
        src.local.as_deref(),
        &mime,
        size,
        &etag,
    )
    .await
}

/// `checkThumbAccess` — urutan identik kode lama: pemilik → token link
/// (file cocok / folder mengandung) → sesi: folder leluhur dibagikan ATAU
/// share file langsung (hanya bila file punya `folderId` — quirk lama).
#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
async fn has_thumb_access(
    state: &AppState,
    row: &sqlx::sqlite::SqliteRow,
    file_id: &str,
    user: Option<&AuthUser>,
    token: Option<&str>,
    password: Option<&str>,
) -> bool {
    let owner: String = row.get("ownerId");
    let folder_id: Option<String> = row.get("folderId");

    if let Some(u) = user {
        if u.id == owner {
            return true;
        }
    }

    // DIPERBAIKI (bug versi lama): file/folder yang di-trash tersembunyi
    // dari semua jalur share di bawah ini (lihat `check_access` bytes.rs).
    if row.get::<bool, _>("isTrashed") {
        return false;
    }
    if let Some(fid) = &folder_id {
        if permission::folder_hidden_by_trash(state, fid).await {
            return false;
        }
    }

    if let Some(t) = token {
        // `validateLinkAccess(token, password, increment = false)`.
        if let Ok(access) = share_link::validate_link_access(state, Some(t), password, false).await
        {
            let share = &access.share;
            if share.shareable_type == "file" && share.shareable_id == file_id {
                return true;
            }
            if share.shareable_type == "folder" {
                if let Some(fid) = &folder_id {
                    if fid == &share.shareable_id {
                        return true;
                    }
                    if is_descendant(state, fid, &share.shareable_id).await {
                        return true;
                    }
                }
            }
        }
    }

    if let (Some(u), Some(fid)) = (user, &folder_id) {
        if permission::folder_or_ancestor_shared(state, fid, &u.id)
            .await
            .unwrap_or(false)
        {
            return true;
        }
        let direct = sqlx::query(
            "SELECT id FROM Share WHERE shareableType = 'file' AND shareableId = ? \
             AND sharedWithId = ? AND recipientRemovedAt IS NULL AND revokedAt IS NULL \
             LIMIT 1",
        )
        .bind(file_id)
        .bind(&u.id)
        .fetch_optional(&state.db)
        .await;
        if let Ok(Some(_)) = direct {
            return true;
        }
    }
    false
}

#[cfg(feature = "postgres")]
async fn has_thumb_access(
    state: &AppState,
    row: &sqlx::postgres::PgRow,
    file_id: &str,
    user: Option<&AuthUser>,
    token: Option<&str>,
    password: Option<&str>,
) -> bool {
    let owner: String = row.get("ownerId");
    let folder_id: Option<String> = row.get("folderId");

    if let Some(u) = user {
        if u.id == owner {
            return true;
        }
    }

    // DIPERBAIKI (bug versi lama): file/folder yang di-trash tersembunyi
    // dari semua jalur share di bawah ini (lihat `check_access` bytes.rs).
    if row.get::<bool, _>("isTrashed") {
        return false;
    }
    if let Some(fid) = &folder_id {
        if permission::folder_hidden_by_trash(state, fid).await {
            return false;
        }
    }

    if let Some(t) = token {
        // `validateLinkAccess(token, password, increment = false)`.
        if let Ok(access) = share_link::validate_link_access(state, Some(t), password, false).await
        {
            let share = &access.share;
            if share.shareable_type == "file" && share.shareable_id == file_id {
                return true;
            }
            if share.shareable_type == "folder" {
                if let Some(fid) = &folder_id {
                    if fid == &share.shareable_id {
                        return true;
                    }
                    if is_descendant(state, fid, &share.shareable_id).await {
                        return true;
                    }
                }
            }
        }
    }

    if let (Some(u), Some(fid)) = (user, &folder_id) {
        if permission::folder_or_ancestor_shared(state, fid, &u.id)
            .await
            .unwrap_or(false)
        {
            return true;
        }
        let direct = sqlx::query(
            "SELECT \"id\" FROM \"Share\" WHERE \"shareableType\" = 'file' AND \"shareableId\" = $1 \
             AND \"sharedWithId\" = $2 AND \"recipientRemovedAt\" IS NULL AND \"revokedAt\" IS NULL \
             LIMIT 1",
        )
        .bind(file_id)
        .bind(&u.id)
        .fetch_optional(&state.db)
        .await;
        if let Ok(Some(_)) = direct {
            return true;
        }
    }
    false
}

fn mtime_ms(t: &SystemTime) -> u128 {
    t.duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

/// `<data>/thumbs` — sibling dari `UPLOAD_DIR` (`dirname(UPLOAD_DIR)/thumbs`).
fn thumb_dir(state: &AppState) -> PathBuf {
    state
        .config
        .upload_dir
        .parent()
        .unwrap_or_else(|| StdPath::new("."))
        .join("thumbs")
}

fn webp_response(bytes: Vec<u8>, etag: &str) -> Response {
    let len = bytes.len().to_string();
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "image/webp")
        .header(header::CACHE_CONTROL, "public, max-age=31536000, immutable")
        .header(header::ETAG, etag)
        .header(header::CONTENT_LENGTH, len)
        .body(Body::from(bytes))
        .unwrap_or_else(|_| text(StatusCode::INTERNAL_SERVER_ERROR, "Internal server error"))
}

async fn file_response(file: tokio::fs::File, mime: &str, len: u64, etag: &str) -> Response {
    use tokio_util::io::ReaderStream;
    let stream = ReaderStream::new(file);
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, mime)
        .header(header::CACHE_CONTROL, "public, max-age=31536000, immutable")
        .header(header::ETAG, etag)
        .header(header::CONTENT_LENGTH, len.to_string())
        .body(Body::from_stream(stream))
        .unwrap_or_else(|_| text(StatusCode::INTERNAL_SERVER_ERROR, "Internal server error"))
}

/// Metadata sumber thumbnail: path lokal bila backend melayani dari
/// disk; untuk objek S3 ukuran + mtime diambil dari kolom DB
/// (`fileSize`, `updatedAt` dikonversi ke epoch millis).
struct SourceMeta {
    local: Option<PathBuf>,
    size: u64,
    mtime: SystemTime,
}

#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
fn updated_ms(row: &sqlx::sqlite::SqliteRow) -> i64 {
    crate::db::parse_dt(&row.get::<String, _>("updatedAt"))
        .map(|d| d.timestamp_millis())
        .unwrap_or(0)
}

#[cfg(feature = "postgres")]
fn updated_ms(row: &sqlx::postgres::PgRow) -> i64 {
    row.get::<chrono::DateTime<chrono::Utc>, _>("updatedAt")
        .timestamp_millis()
}

async fn source_meta(
    state: &AppState,
    loc: Option<&str>,
    rel: &str,
    db_size: i64,
    db_updated_ms: i64,
) -> Result<SourceMeta, String> {
    if let Some(p) = storage::local_path(state, loc, rel).await {
        let meta = tokio::fs::metadata(&p)
            .await
            .map_err(|e| format!("stat sumber: {e}"))?;
        return Ok(SourceMeta {
            local: Some(p),
            size: meta.len(),
            mtime: meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
        });
    }
    Ok(SourceMeta {
        local: None,
        size: db_size.max(0) as u64,
        mtime: SystemTime::UNIX_EPOCH + Duration::from_millis(db_updated_ms.max(0) as u64),
    })
}

/// Sajikan byte ASLI sumber (SVG apa adanya / fallback bila generate
/// gagal): file lokal langsung, objek S3 via stream backend — header
/// identik `file_response`.
async fn original_response(
    state: &AppState,
    loc: Option<&str>,
    rel: &str,
    local: Option<&StdPath>,
    mime: &str,
    size: u64,
    etag: &str,
) -> Response {
    if let Some(p) = local {
        return match tokio::fs::File::open(p).await {
            Ok(f) => file_response(f, mime, size, etag).await,
            Err(_) => text(StatusCode::INTERNAL_SERVER_ERROR, "Internal server error"),
        };
    }
    match storage::get_stream(state, loc, rel, 0, Some(size)).await {
        Ok(s) => Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, mime)
            .header(header::CACHE_CONTROL, "public, max-age=31536000, immutable")
            .header(header::ETAG, etag)
            .header(header::CONTENT_LENGTH, size.to_string())
            .body(Body::from_stream(s))
            .unwrap_or_else(|_| text(StatusCode::INTERNAL_SERVER_ERROR, "Internal server error")),
        Err(_) => text(StatusCode::INTERNAL_SERVER_ERROR, "Internal server error"),
    }
}

// ── Generasi thumbnail ────────────────────────────────────────────────────

#[derive(Debug)]
enum GenerateError {
    /// Ekstraksi poster video gagal.
    Video,
    /// Decode/encode gambar gagal (sumber korup / format tak didukung).
    Image,
}

/// Deduplikasi generate bersamaan per berkas — pola Map `generating` route
/// lama: pemenang pertama generate, sisanya menunggu lalu memakai cache segar.
fn generating_map() -> &'static Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>> {
    static MAP: OnceLock<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>> = OnceLock::new();
    MAP.get_or_init(Default::default)
}

fn drop_registry_entry(key: &str, held: &Arc<tokio::sync::Mutex<()>>) {
    let mut map = generating_map().lock().unwrap();
    if let Some(cur) = map.get(key) {
        if Arc::ptr_eq(cur, held) {
            map.remove(key);
        }
    }
}

async fn thumb_fresh(thumb_path: &StdPath, source_mtime: SystemTime) -> bool {
    match tokio::fs::metadata(thumb_path).await {
        Ok(m) => m.modified().map(|t| t >= source_mtime).unwrap_or(false),
        Err(_) => false,
    }
}

/// Generate (atau pakai) cache WebP — invalidasi bila sumber lebih baru dari
/// cache (overwrite file → thumbnail lama dibuang).
async fn ensure_thumb(
    state: &AppState,
    loc: Option<&str>,
    rel: &str,
    local: Option<&StdPath>,
    mime: &str,
    thumb_path: &StdPath,
    source_mtime: SystemTime,
) -> Result<(), GenerateError> {
    if thumb_fresh(thumb_path, source_mtime).await {
        return Ok(());
    }

    let key = thumb_path.to_string_lossy().to_string();
    let gen_lock = {
        let mut map = generating_map().lock().unwrap();
        map.entry(key.clone()).or_default().clone()
    };
    let _guard = gen_lock.lock().await;
    // Pemenang pertama mungkin sudah menulis cache selama kita menunggu.
    if thumb_fresh(thumb_path, source_mtime).await {
        drop_registry_entry(&key, &gen_lock);
        return Ok(());
    }

    // Hapus cache basi SEBELUM generate — kegagalan tidak boleh meninggalkan
    // cache lama yang tampak "segar" (komentar asli route lama).
    let _ = tokio::fs::remove_file(thumb_path).await;

    let is_video = mime.starts_with("video/")
        || StdPath::new(rel)
            .file_name()
            .map(|n| has_video_ext(&n.to_string_lossy()))
            .unwrap_or(false);
    let result = if is_video {
        match local {
            Some(p) => generate_video(p).await,
            None => {
                // Objek S3: spool ke temp lokal lalu ekstrak poster.
                let dir = thumb_path.parent().unwrap_or_else(|| StdPath::new("."));
                match storage::spool_to_temp(state, loc, rel, dir).await {
                    Ok(sp) => {
                        let r = generate_video(&sp).await;
                        let _ = tokio::fs::remove_file(&sp).await;
                        r
                    }
                    Err(_) => Err(GenerateError::Video),
                }
            }
        }
    } else {
        // GIF: route lama membuat WebP animasi (`animated:true`); image crate
        // hanya dekode frame pertama — beda minor, tercatat di MIGRATION.md.
        match storage::read_bytes(state, loc, rel).await {
            Ok(bytes) => tokio::task::spawn_blocking(move || generate_image_bytes(&bytes))
                .await
                .unwrap_or(Err(GenerateError::Image)),
            Err(_) => Err(GenerateError::Image),
        }
    };

    let err_kind = if is_video {
        GenerateError::Video
    } else {
        GenerateError::Image
    };

    match result {
        Ok(webp) => {
            // Tulis-atomic (tmp + rename) — pembaca bersamaan tak pernah
            // melihat berkas parsial. (route lama: mkdir THUMB_DIR recursive
            // sebelum generate)
            let dir = thumb_path.parent().unwrap_or_else(|| StdPath::new("."));
            let tmp = thumb_path.with_extension("webp.tmp");
            let written = tokio::fs::create_dir_all(dir).await.is_ok()
                && tokio::fs::write(&tmp, &webp).await.is_ok()
                && tokio::fs::rename(&tmp, thumb_path).await.is_ok();
            drop_registry_entry(&key, &gen_lock);
            if written {
                return Ok(());
            }
            let _ = tokio::fs::remove_file(&tmp).await;
            Err(err_kind)
        }
        Err(e) => {
            tracing::error!(
                error = ?e,
                source = %rel,
                "Thumb generation failed, serving original"
            );
            drop_registry_entry(&key, &gen_lock);
            Err(e)
        }
    }
}

fn generate_image_bytes(bytes: &[u8]) -> Result<Vec<u8>, GenerateError> {
    let mut img = image::load_from_memory(bytes).map_err(|_| GenerateError::Image)?;
    // sharp `.rotate()` — terapkan orientasi EXIF (foto kamera).
    apply_exif_orientation(bytes, &mut img);
    let fitted = fit_inside_rgba(&img.to_rgba8(), THUMB_SIZE);
    encode_webp(&fitted).map_err(|_| GenerateError::Image)
}

fn apply_exif_orientation(bytes: &[u8], img: &mut image::DynamicImage) {
    let mut cursor = std::io::Cursor::new(bytes);
    let Ok(exif) = exif::Reader::new().read_from_container(&mut cursor) else {
        return;
    };
    let Some(field) = exif.get_field(exif::Tag::Orientation, exif::In::PRIMARY) else {
        return;
    };
    let Some(v) = field.value.get_uint(0) else {
        return;
    };
    if let Some(o) = image::metadata::Orientation::from_exif(v as u8) {
        img.apply_orientation(o);
    }
}

struct Rgba {
    width: u32,
    height: u32,
    data: Vec<u8>,
}

/// `resize(..., {fit:"inside", withoutEnlargement:true})` — proporsional,
/// maksimum `max` sisi, tidak pernah memperbesar.
fn fit_inside_rgba(src: &image::ImageBuffer<image::Rgba<u8>, Vec<u8>>, max: u32) -> Rgba {
    let (w, h) = (src.width(), src.height());
    if w <= max && h <= max {
        return Rgba {
            width: w,
            height: h,
            data: src.clone().into_raw(),
        };
    }
    let scale = (f64::from(max) / f64::from(w)).min(f64::from(max) / f64::from(h));
    let nw = ((f64::from(w) * scale).round() as u32).max(1);
    let nh = ((f64::from(h) * scale).round() as u32).max(1);
    resize_rgba(src, nw, nh)
}

fn resize_rgba(src: &image::ImageBuffer<image::Rgba<u8>, Vec<u8>>, nw: u32, nh: u32) -> Rgba {
    match try_fir_resize(src, nw, nh) {
        Some(r) => r,
        None => {
            let out = image::imageops::resize(src, nw, nh, image::imageops::FilterType::Lanczos3);
            Rgba {
                width: nw,
                height: nh,
                data: out.into_raw(),
            }
        }
    }
}

/// Lanczos3 SIMD via fast_image_resize; alpha di-premultiply dulu supaya tepi
/// transparan tak bercorak gelap (sama seperti libvips/sharp).
fn try_fir_resize(
    src: &image::ImageBuffer<image::Rgba<u8>, Vec<u8>>,
    nw: u32,
    nh: u32,
) -> Option<Rgba> {
    use fast_image_resize as fir;
    let nz = |v: u32| NonZeroU32::new(v);
    let mut src_img = fir::Image::from_vec_u8(
        nz(src.width())?,
        nz(src.height())?,
        src.clone().into_raw(),
        fir::PixelType::U8x4,
    )
    .ok()?;
    let mut dst_img = fir::Image::from_vec_u8(
        nz(nw)?,
        nz(nh)?,
        vec![0u8; (nw as usize) * (nh as usize) * 4],
        fir::PixelType::U8x4,
    )
    .ok()?;
    let mut resizer = fir::Resizer::new(fir::ResizeAlg::Convolution(fir::FilterType::Lanczos3));
    // Jalur SIMD fir 0.4 melepas deref i16 tak-sejajar (runtime check panik
    // pada build debug) — pakai jalur scalar (kualitas sama, Lanczos3).
    // SAFETY: CpuExtensions::None = non-SIMD murni; selalu valid.
    unsafe {
        resizer.set_cpu_extensions(fir::CpuExtensions::None);
    }
    let mut muldiv = fir::MulDiv::default();
    unsafe {
        muldiv.set_cpu_extensions(fir::CpuExtensions::None);
    }
    muldiv
        .multiply_alpha_inplace(&mut src_img.view_mut())
        .ok()?;
    resizer
        .resize(&src_img.view(), &mut dst_img.view_mut())
        .ok()?;
    muldiv.divide_alpha_inplace(&mut dst_img.view_mut()).ok()?;
    Some(Rgba {
        width: nw,
        height: nh,
        data: dst_img.buffer().to_vec(),
    })
}

fn encode_webp(px: &Rgba) -> Result<Vec<u8>, GenerateError> {
    let mem = webp::Encoder::from_rgba(&px.data, px.width, px.height)
        .encode_simple(false, THUMB_QUALITY)
        .map_err(|_| GenerateError::Image)?;
    Ok(mem.to_vec())
}

/// Poster video: ekstrak 1 frame via ffmpeg → PNG pipe → jalur decode+encode
/// gambar yang sama. `ss=1` dulu (bukan detik 0 — sering intro/slate gelap),
/// fallback `ss=0` untuk video pendek (di luar durasi → tanpa frame).
async fn generate_video(source: &StdPath) -> Result<Vec<u8>, GenerateError> {
    for ss in ["1", "0"] {
        let Some(png) = ffmpeg_frame(source, ss).await else {
            continue;
        };
        let out = tokio::task::spawn_blocking(move || {
            let img = image::load_from_memory(&png).map_err(|_| GenerateError::Image)?;
            let fitted = fit_inside_rgba(&img.to_rgba8(), THUMB_SIZE);
            encode_webp(&fitted)
        })
        .await
        .unwrap_or(Err(GenerateError::Image));
        if out.is_ok() {
            return out;
        }
    }
    Err(GenerateError::Video)
}

async fn ffmpeg_frame(source: &StdPath, ss: &str) -> Option<Vec<u8>> {
    use std::process::Stdio;
    let cmd = tokio::process::Command::new("ffmpeg")
        .arg("-nostdin")
        .arg("-loglevel")
        .arg("error")
        .arg("-ss")
        .arg(ss)
        .arg("-i")
        .arg(source)
        .arg("-frames:v")
        .arg("1")
        .arg("-vf")
        .arg(format!(
            "scale={THUMB_SIZE}:{THUMB_SIZE}:force_original_aspect_ratio=decrease"
        ))
        .arg("-f")
        .arg("image2pipe")
        .arg("-vcodec")
        .arg("png")
        .arg("pipe:1")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .output();
    let out = tokio::time::timeout(Duration::from_secs(30), cmd)
        .await
        .ok()?
        .ok()?;
    if out.status.success() && !out.stdout.is_empty() {
        Some(out.stdout)
    } else {
        None
    }
}
