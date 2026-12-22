//! WOPI — mirror `lib/wopi.ts` + `app/api/wopi/**/route.ts` lama.
//!
//! Collabora CODE adalah klien WOPI: ia memanggil endpoint host WOPI kita
//! (`/api/wopi/...`) server-to-server memakai `?access_token=` (JWT HS256
//! jangka pendek, scope per file). Browser hanya memuat URL editor
//! Collabora yang berisi token tersebut + parameter `WOPISrc`.
//!
//! Bentuk respons endpoint WOPI memakai body **hanya** `{"error": "..."}`
//! (tanpa envelope `success`) — persis route Next.js lama.

use axum::{
    body::Bytes,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde::Deserialize;
use serde_json::json;
use sqlx::Row;

use crate::auth;
use crate::db::parse_dt;
use crate::error::ApiError;
use crate::files::lifecycle::prune_old_versions;
use crate::files::permission::{can_edit_file, can_view_file};
use crate::files::routes::content::is_file_inside_folder;
#[cfg(feature = "postgres")]
use crate::files::serialize::pg_dt_str;
use crate::files::storage;
use crate::state::AppState;
use crate::util::new_id;

/// Masa berlaku WOPI access token — Collabora memakainya untuk seluruh
/// sesi editing (mirror `WOPI_TOKEN_TTL_SECONDS` lama: 24 jam).
pub const WOPI_TOKEN_TTL_SECONDS: i64 = 60 * 60 * 24;

/// File office yang boleh diedit Collabora (OOXML/ODF/teks). Format biner
/// legasi (doc/xls/ppt) sengaja dikecualikan — simpan akan mengonversi
/// format file.
const OFFICE_EDITABLE_EXTS: [&str; 8] = ["docx", "xlsx", "pptx", "odt", "ods", "odp", "csv", "txt"];

/// Mirror `getFileExtension` (`lib/utils.ts`): `split(".").pop()` +
/// lowercase — tanpa titik → seluruh nama.
fn file_extension(filename: &str) -> String {
    filename.split('.').next_back().unwrap_or("").to_lowercase()
}

/// File office yang bisa diedit di Collabora (mirror `isOfficeFile`).
pub fn is_office_file(filename: &str) -> bool {
    OFFICE_EDITABLE_EXTS.contains(&file_extension(filename).as_str())
}

/// Secret tanda tangan WOPI. Production tanpa `COLLABORA_WOPI_SECRET` →
/// `None` (hard-fail ala `lib/secret.ts`): verify → token dianggap invalid
/// (401, mirror try/catch `verifyWopiToken`), create → error 500.
fn wopi_secret(state: &AppState) -> Option<Vec<u8>> {
    match std::env::var("COLLABORA_WOPI_SECRET") {
        Ok(s) if !s.is_empty() => Some(s.into_bytes()),
        _ if state.config.is_production => None,
        _ => Some(b"ravaa-drive-wopi-secret-key".to_vec()),
    }
}

/// Payload WOPI access token (kunci camelCase identik `lib/wopi.ts`).
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct WopiClaims {
    #[serde(rename = "fileId")]
    pub file_id: String,
    /// Ada bila user terautentikasi; absen untuk tamu anonim.
    #[serde(rename = "userId", skip_serializing_if = "Option::is_none")]
    pub user_id: Option<String>,
    /// Ada bila akses lewat link share publik.
    #[serde(rename = "shareToken", skip_serializing_if = "Option::is_none")]
    pub share_token: Option<String>,
    pub exp: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub iat: Option<u64>,
}

/// Tandatangani access token pendek untuk SATU file (mirror
/// `createWopiToken`). Token masuk query string URL editor — jadi tidak
/// boleh memuat JWT sesi user.
pub fn create_wopi_token(
    state: &AppState,
    file_id: &str,
    user_id: Option<&str>,
    share_token: Option<&str>,
) -> Result<String, ApiError> {
    let secret = wopi_secret(state).ok_or_else(|| {
        tracing::error!("COLLABORA_WOPI_SECRET must be set in production");
        ApiError::coded(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Internal server error",
            "internal",
        )
    })?;
    let now = chrono::Utc::now().timestamp();
    let claims = WopiClaims {
        file_id: file_id.to_string(),
        user_id: user_id.map(str::to_string),
        share_token: share_token.map(str::to_string),
        exp: (now + WOPI_TOKEN_TTL_SECONDS) as u64,
        iat: Some(now as u64),
    };
    jsonwebtoken::encode(
        &jsonwebtoken::Header::new(jsonwebtoken::Algorithm::HS256),
        &claims,
        &crate::auth::jwt::encoding_key(&secret),
    )
    .map_err(|e| {
        tracing::error!(error = %e, "wopi: sign token");
        ApiError::coded(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Internal server error",
            "internal",
        )
    })
}

/// Verifikasi access token; `None` bila rusak/kedaluwarsa/secret hilang
/// di production (mirror `verifyWopiToken` yang menangkap semua error).
pub fn verify_wopi_token(state: &AppState, token: &str) -> Option<WopiClaims> {
    let secret = wopi_secret(state)?;
    let data = jsonwebtoken::decode::<WopiClaims>(
        token,
        &crate::auth::jwt::decoding_key(&secret),
        &jsonwebtoken::Validation::new(jsonwebtoken::Algorithm::HS256),
    )
    .ok()?;
    Some(data.claims)
}

/// Hasil izin efektif sesi WOPI (mirror `WopiPermission`).
#[derive(Debug, Default)]
pub struct WopiPermission {
    pub can_view: bool,
    pub can_edit: bool,
}

/// Baca kolom datetime nullable → `Option<String>` ISO-8601.
/// SQLite menyimpan TEXT; PostgreSQL TIMESTAMPTZ di-decode sebagai `DateTime`.
#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
fn dt_opt(r: &sqlx::sqlite::SqliteRow, col: &str) -> Option<String> {
    r.get::<Option<String>, _>(col)
}

#[cfg(feature = "postgres")]
fn dt_opt(r: &sqlx::postgres::PgRow, col: &str) -> Option<String> {
    r.get::<Option<chrono::DateTime<chrono::Utc>>, _>(col)
        .map(pg_dt_str)
}

/// Izin untuk sesi WOPI: pemilik/share per-user (via `userId`) ATAU share
/// token publik. Mirror `resolveWopiPermission` — memakai helper izin yang
/// sama dengan route raw/download sehingga hak office = hak sisa aplikasi.
pub async fn resolve_wopi_permission(
    state: &AppState,
    file_id: &str,
    user_id: Option<&str>,
    share_token: Option<&str>,
) -> Result<WopiPermission, sqlx::Error> {
    let row = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"isTrashed\" FROM \"File\" WHERE \"id\" = $1"
    } else {
        "SELECT isTrashed FROM File WHERE id = ?"
    })
    .bind(file_id)
    .fetch_optional(&state.db)
    .await?;
    let Some(row) = row else {
        return Ok(WopiPermission::default());
    };
    if row.get::<bool, _>("isTrashed") {
        return Ok(WopiPermission::default());
    }

    if let Some(uid) = user_id {
        return Ok(WopiPermission {
            can_view: can_view_file(state, uid, file_id).await?,
            can_edit: can_edit_file(state, uid, file_id).await?,
        });
    }

    if let Some(tok) = share_token {
        let share = sqlx::query(if cfg!(feature = "postgres") {
            "SELECT \"permission\", \"shareableType\", \"shareableId\", \"expiresAt\" FROM \"Share\" WHERE \"shareToken\" = $1"
        } else {
            "SELECT permission, shareableType, shareableId, expiresAt FROM Share WHERE shareToken = ?"
        })
        .bind(tok)
        .fetch_optional(&state.db)
        .await?;
        let Some(s) = share else {
            return Ok(WopiPermission::default());
        };
        if let Some(exp) = dt_opt(&s, "expiresAt") {
            if let Some(exp_dt) = parse_dt(&exp) {
                if exp_dt < chrono::Utc::now() {
                    return Ok(WopiPermission::default());
                }
            }
        }
        let st: String = s.get("shareableType");
        let sid: String = s.get("shareableId");
        let targets = if st == "file" && sid == file_id {
            true
        } else if st == "folder" {
            is_file_inside_folder(state, file_id, &sid).await?
        } else {
            false
        };
        return Ok(WopiPermission {
            can_view: targets,
            can_edit: targets && s.get::<String, _>("permission") == "edit",
        });
    }

    Ok(WopiPermission::default())
}

/// Base URL Collabora menghadap browser; kosong = belum dikonfigurasi.
pub fn get_collabora_url() -> String {
    std::env::var("COLLABORA_URL")
        .ok()
        .filter(|s| !s.is_empty())
        .map(|s| s.trim_end_matches('/').to_string())
        .unwrap_or_default()
}

/// URL Collabora sesuai cara user mengakses Drive (mirror
/// `getCollaboraUrlForRequest`): host = domain tunnel → `COLLABORA_URL_TUNNEL`,
/// host = IP/localhost → `COLLABORA_URL_LAN`, selainnya fallback
/// `COLLABORA_URL`.
pub fn get_collabora_url_for_request(headers: &HeaderMap) -> String {
    let host = headers
        .get("x-forwarded-host")
        .or_else(|| headers.get("host"))
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");

    let tunnel_domain = std::env::var("APP_URL")
        .ok()
        .map(|s| {
            let s = s.trim();
            s.strip_prefix("https://")
                .or_else(|| s.strip_prefix("http://"))
                .unwrap_or(s)
                .to_string()
        })
        .unwrap_or_default();
    let is_tunnel = !tunnel_domain.is_empty() && host.contains(&tunnel_domain);
    let is_lan = is_lan_host(host);

    if is_tunnel {
        if let Some(u) = std::env::var("COLLABORA_URL_TUNNEL")
            .ok()
            .filter(|s| !s.is_empty())
        {
            return u.trim_end_matches('/').to_string();
        }
    }
    if is_lan {
        if let Some(u) = std::env::var("COLLABORA_URL_LAN")
            .ok()
            .filter(|s| !s.is_empty())
        {
            return u.trim_end_matches('/').to_string();
        }
    }
    get_collabora_url()
}

/// Mirror regex lama `^(\d+\.){3}\d+(:\d+)?$` atau `startsWith("localhost")`.
fn is_lan_host(host: &str) -> bool {
    if host.starts_with("localhost") {
        return true;
    }
    let ip = match host.rsplit_once(':') {
        Some((a, b)) if !b.is_empty() && b.chars().all(|c| c.is_ascii_digit()) => a,
        _ => host,
    };
    let parts: Vec<&str> = ip.split('.').collect();
    parts.len() == 4
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.len() <= 3 && p.chars().all(|c| c.is_ascii_digit()))
}

/// URL Collabora untuk fetch server-side (discovery) — boleh beda dari
/// URL browser (tunnel publik) karena hairpin NAT dari LAN ke domain
/// publik sendiri sering gagal. Kosong = pakai URL browser.
pub fn get_collabora_internal_url() -> String {
    std::env::var("COLLABORA_INTERNAL_URL")
        .ok()
        .filter(|s| !s.is_empty())
        .map(|s| s.trim_end_matches('/').to_string())
        .unwrap_or_default()
}

/// URL WOPI host yang DAPAT dijangkau container Collabora (server-to-server)
/// — bukan dari browser. Default `http://app:2713` (service `app` di
/// compose; mirror default lama `http://app:3000` menyesuaikan port Rust).
pub fn get_wopi_internal_url() -> String {
    std::env::var("WOPI_INTERNAL_URL")
        .ok()
        .filter(|s| !s.is_empty())
        .map(|s| s.trim_end_matches('/').to_string())
        .unwrap_or_else(|| "http://app:2713".to_string())
}

/// Ambil `urlsrc` aksi `edit`/`view` dari dokumen discovery Collabora.
/// Mirror regex lama `/<action\b[^>]*>/g` + ekstraksi atribut — parser
/// manual tanpa crate regex.
pub fn extract_action_url(discovery_xml: &str, action: &str) -> Option<String> {
    let mut rest = discovery_xml;
    while let Some(idx) = rest.find("<action") {
        let after = &rest[idx + "<action".len()..];
        // `\b`: "action" tak boleh dilanjut karakter word ("<actionfoo").
        let Some(first) = after.chars().next() else {
            break;
        };
        if first.is_ascii_alphanumeric() || first == '_' {
            rest = after;
            continue;
        }
        let Some(end) = after.find('>') else {
            break;
        };
        let tag = &after[..end];
        if let Some(urlsrc) = attr_value(tag, "urlsrc") {
            let single = attr_value(tag, "name");
            let grouped = attr_value(tag, "names");
            let is_match = single.as_deref() == Some(action)
                || grouped
                    .as_deref()
                    .map(|n| n.split_whitespace().any(|w| w == action))
                    .unwrap_or(false);
            if is_match {
                return Some(urlsrc.replace("&amp;", "&"));
            }
        }
        rest = &after[end..];
    }
    None
}

/// Nilai atribut `key="…"` dari potongan tag HTML/XML.
fn attr_value(tag: &str, key: &str) -> Option<String> {
    let pat = format!("{key}=\"");
    let i = tag.find(&pat)?;
    let rest = &tag[i + pat.len()..];
    let j = rest.find('"')?;
    Some(rest[..j].to_string())
}

// ── Kegagalan rute WOPI ──────────────────────────────────────────────────

/// Kegagalan rute WOPI: body HANYA `{"error": "..."}` (tanpa `success`) —
/// bentuk persis route lama, berbeda dari envelope API lainnya.
pub struct WopiFail {
    status: StatusCode,
    msg: String,
}

impl WopiFail {
    fn new(status: StatusCode, msg: impl Into<String>) -> Self {
        Self {
            status,
            msg: msg.into(),
        }
    }
    fn internal() -> Self {
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, "Internal server error")
    }
}

impl IntoResponse for WopiFail {
    fn into_response(self) -> Response {
        (self.status, Json(json!({ "error": self.msg }))).into_response()
    }
}

type WopiResult<T> = std::result::Result<T, WopiFail>;

/// Cek token WOPI umum rute: `?access_token=` ATAU header
/// `Authorization: Bearer …`. Collabora CODE modern mengirim token
/// hanya sebagai header Bearer pada panggilan WOPI server-to-server
/// (terverifikasi di log 26.04: tanpa fallback ini CheckFileInfo
/// membalas 401 "Missing access token" dan editor gagal memuat).
/// Query menang bila keduanya terisi (perilaku lama dipertahankan).
fn require_token(
    state: &AppState,
    headers: &HeaderMap,
    file_id: &str,
    q: &WopiQuery,
) -> WopiResult<WopiClaims> {
    let from_header = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| {
            v.strip_prefix("Bearer ")
                .or_else(|| v.strip_prefix("bearer "))
        })
        .map(|t| t.trim())
        .filter(|t| !t.is_empty());
    let token = q
        .access_token
        .as_deref()
        .filter(|t| !t.is_empty())
        .or(from_header)
        .ok_or_else(|| WopiFail::new(StatusCode::UNAUTHORIZED, "Missing access token"))?;
    verify_wopi_token(state, token)
        .filter(|c| c.file_id == file_id)
        .ok_or_else(|| WopiFail::new(StatusCode::UNAUTHORIZED, "Invalid access token"))
}

#[derive(Debug, Deserialize)]
pub struct WopiQuery {
    pub access_token: Option<String>,
}

/// `GET /api/wopi/files/{fileId}` — CheckFileInfo.
///
/// Collabora memanggil ini untuk belajar nama/ukuran/izin file. Operasi
/// POST (lock/rename/save-as) TIDAK diimplementasikan: aplikasi tidak
/// mengiklankan `SupportsLocks`/`SupportsRename`/`SupportsUserInfo`, dan
/// PutRelativeFile (Save As) balas 501 — Collabora lalu menyembunyikan
/// aksi itu.
#[utoipa::path(
    get,
    path = "/api/wopi/files/{fileId}",
    tag = "system",
    summary = "WOPI CheckFileInfo (dipanggil Collabora)",
    params(("fileId" = String, Path, description = "ID file")),
    responses(
        (status = 200, description = "Metadata file untuk Collabora", body = Value),
        (status = 401, description = "access_token tidak valid", body = Value),
        (status = 404, description = "File tidak ditemukan", body = Value)
    )
)]
pub async fn check_file_info(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(file_id): Path<String>,
    Query(q): Query<WopiQuery>,
) -> WopiResult<Response> {
    let claims = require_token(&state, &headers, &file_id, &q)?;

    let row = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT * FROM \"File\" WHERE \"id\" = $1"
    } else {
        "SELECT * FROM File WHERE id = ?"
    })
    .bind(&file_id)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "wopi: file lookup");
        WopiFail::internal()
    })?;
    let Some(row) = row else {
        return Err(WopiFail::new(StatusCode::NOT_FOUND, "File not found"));
    };
    if row.get::<bool, _>("isTrashed") {
        return Err(WopiFail::new(StatusCode::NOT_FOUND, "File not found"));
    }

    let perm = resolve_wopi_permission(
        &state,
        &file_id,
        claims.user_id.as_deref(),
        claims.share_token.as_deref(),
    )
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "wopi: permission");
        WopiFail::internal()
    })?;
    if !perm.can_view {
        return Err(WopiFail::new(StatusCode::UNAUTHORIZED, "Access denied"));
    }

    // BaseFileName harus nama daun polos (tanpa path) — Collabora menolak
    // CheckFileInfo selain itu. Record lama bisa menyimpan path relatif
    // penuh (upload folder drag), jadi dinormalisasi defensif.
    let name: String = row.get("name");
    let base = name
        .rsplit('/')
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or(&name);

    let size: i64 = row.get("fileSize");
    let version = dt_opt(&row, "updatedAt")
        .as_deref()
        .and_then(parse_dt)
        .map(|d| d.timestamp_millis().to_string())
        .unwrap_or_default();
    let user_id = claims.user_id;
    let owner_id: String = row.get("ownerId");

    // Nama tampil Collabora — tanpa field ini CODE memakai
    // "UnknownUser_<id>" (warning di log servernya). Utamakan pemanggil
    // (claims), lalu pemilik file; fallback email, lalu "Unknown".
    let friendly_name = {
        let lookup_id = user_id.as_deref().unwrap_or(&owner_id);
        let urow = sqlx::query(if cfg!(feature = "postgres") {
            "SELECT \"fullName\", \"email\" FROM \"User\" WHERE \"id\" = $1"
        } else {
            "SELECT fullName, email FROM User WHERE id = ?"
        })
        .bind(lookup_id)
        .fetch_optional(&state.db)
        .await;
        match urow {
            Ok(Some(r)) => r
                .get::<Option<String>, _>("fullName")
                .filter(|s| !s.is_empty())
                .or_else(|| r.get::<Option<String>, _>("email"))
                .unwrap_or_else(|| "Unknown".to_string()),
            _ => "Unknown".to_string(),
        }
    };

    Ok(Json(json!({
        "BaseFileName": base,
        "Size": size,
        "Version": version,
        "OwnerId": owner_id,
        "UserId": user_id.clone().unwrap_or_else(|| "anonymous".to_string()),
        "UserFriendlyName": friendly_name,
        "UserCanWrite": perm.can_edit,
        "UserCanNotWriteRelative": !perm.can_edit,
        "ReadOnly": !perm.can_edit,
        // GetFile + PutFile diimplementasikan, lock/rename tidak — flag
        // Supports* sengaja tidak diklaim.
        "SupportsUpdate": true,
        "IsAnonymousUser": user_id.is_none(),
        "HidePrintOption": false,
        "HideSaveOption": false,
    }))
    .into_response())
}

/// `POST /api/wopi/files/{fileId}` — lock/rename/save-as sengaja 501.
#[utoipa::path(
    post,
    path = "/api/wopi/files/{fileId}",
    tag = "system",
    summary = "WOPI — metode POST tidak didukung",
    params(("fileId" = String, Path, description = "ID file")),
    responses(
        (status = 400, description = "Metode tidak didukung", body = String)
    )
)]
pub async fn check_file_info_unsupported() -> Response {
    (
        StatusCode::NOT_IMPLEMENTED,
        Json(json!({ "error": "Not implemented" })),
    )
        .into_response()
}

/// `GET /api/wopi/files/{fileId}/contents` — GetFile: stream byte ke
/// Collabora.
#[utoipa::path(
    get,
    path = "/api/wopi/files/{fileId}/contents",
    tag = "system",
    summary = "WOPI GetFile — isi file untuk Collabora",
    params(("fileId" = String, Path, description = "ID file")),
    responses(
        (status = 200, description = "Isi file (biner)", body = String),
        (status = 401, description = "access_token tidak valid", body = Value),
        (status = 404, description = "File tidak ditemukan", body = Value)
    )
)]
pub async fn get_contents(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(file_id): Path<String>,
    Query(q): Query<WopiQuery>,
) -> WopiResult<Response> {
    let claims = require_token(&state, &headers, &file_id, &q)?;

    let perm = resolve_wopi_permission(
        &state,
        &file_id,
        claims.user_id.as_deref(),
        claims.share_token.as_deref(),
    )
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "wopi: permission");
        WopiFail::internal()
    })?;
    if !perm.can_view {
        return Err(WopiFail::new(StatusCode::UNAUTHORIZED, "Access denied"));
    }

    let row = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT * FROM \"File\" WHERE \"id\" = $1"
    } else {
        "SELECT * FROM File WHERE id = ?"
    })
    .bind(&file_id)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "wopi: file lookup");
        WopiFail::internal()
    })?;
    let Some(row) = row else {
        return Err(WopiFail::new(StatusCode::NOT_FOUND, "File not found"));
    };
    if row.get::<bool, _>("isTrashed") {
        return Err(WopiFail::new(StatusCode::NOT_FOUND, "File not found"));
    }

    let rel: String = row.get("filePath");
    let loc: Option<String> = row.get("storageLocation");
    let size: i64 = row.get("fileSize");
    let stream = storage::get_stream(&state, loc.as_deref(), &rel, 0, None)
        .await
        .map_err(|e| {
            tracing::error!(error = %e, "wopi: open");
            WopiFail::internal()
        })?;

    let mime: String = row.get("mimeType");
    let body = axum::body::Body::from_stream(stream);
    Response::builder()
        .header(axum::http::header::CONTENT_TYPE, mime)
        .header(axum::http::header::CONTENT_LENGTH, size.max(0).to_string())
        .body(body)
        .map_err(|e| {
            tracing::error!(error = %e, "wopi: build response");
            WopiFail::internal()
        })
}

/// `POST /api/wopi/files/{fileId}/contents` — PutFile: simpan hasil edit
/// kembali. Alur simpan identik dengan route teks in-app (`content.rs`):
/// byte lama dijaga jadi FileVersion (path sendiri), file aktif ditulis
/// in-place atomik, `fileSize`/`contentHash` diperbarui, prune maks 10
/// versi, rollback filesystem bila transaksi DB gagal.
#[utoipa::path(
    put,
    path = "/api/wopi/files/{fileId}/contents",
    tag = "system",
    summary = "WOPI PutFile — simpan hasil edit dari Collabora",
    params(("fileId" = String, Path, description = "ID file")),
    request_body(content = String, description = "Isi file baru"),
    responses(
        (status = 200, description = "Tersimpan", body = Value),
        (status = 401, description = "access_token tidak valid", body = Value),
        (status = 404, description = "File tidak ditemukan", body = Value)
    )
)]
pub async fn put_contents(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(file_id): Path<String>,
    Query(q): Query<WopiQuery>,
    new_bytes: Bytes,
) -> WopiResult<Response> {
    let claims = require_token(&state, &headers, &file_id, &q)?;

    let perm = resolve_wopi_permission(
        &state,
        &file_id,
        claims.user_id.as_deref(),
        claims.share_token.as_deref(),
    )
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "wopi: permission");
        WopiFail::internal()
    })?;
    if !perm.can_edit {
        return Err(WopiFail::new(StatusCode::UNAUTHORIZED, "Access denied"));
    }

    let row = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT * FROM \"File\" WHERE \"id\" = $1"
    } else {
        "SELECT * FROM File WHERE id = ?"
    })
    .bind(&file_id)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "wopi: file lookup");
        WopiFail::internal()
    })?;
    let Some(row) = row else {
        return Err(WopiFail::new(StatusCode::NOT_FOUND, "File not found"));
    };
    if row.get::<bool, _>("isTrashed") {
        return Err(WopiFail::new(StatusCode::NOT_FOUND, "File not found"));
    }

    let new_size = new_bytes.len() as i64;
    let old_size: i64 = row.get("fileSize");

    // Kuota: hanya delta (newSize - oldSize) yang dihitung. Quirk route
    // lama: `getServerAuth()` dipanggil TANPA cookie pada panggilan
    // server-to-server Collabora → owner null → cek kuota dilewati;
    // dipertahankan (bila request membawa cookie sesi, cek ikut berjalan).
    let session = auth::user_from_headers(&state, &headers).await;
    let delta = new_size - old_size;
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
                tracing::error!(error = %e, "wopi: quota lookup");
                WopiFail::internal()
            })?;
            if let Some(o) = owner {
                let used: i64 = o.get("storageUsed");
                let limit: i64 = o.get("storageLimit");
                if used + delta > limit {
                    return Err(WopiFail::new(
                        StatusCode::BAD_REQUEST,
                        "Storage limit exceeded",
                    ));
                }
            }
        }
    }

    // Baca byte LAMA sebelum menyentuh apa pun — bahan FileVersion + bahan
    // rollback bila transaksi DB gagal.
    let file_path: String = row.get("filePath");
    let storage_location: Option<String> = row.get("storageLocation");
    let old_bytes = storage::read_bytes(&state, storage_location.as_deref(), &file_path)
        .await
        .map_err(|e| {
            tracing::error!(error = %e, "wopi: read old bytes");
            WopiFail::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                "File data is missing on disk",
            )
        })?;

    // Versi harus di path SENDIRI — file aktif ditulis in-place.
    let owner_id: String = row.get("ownerId");
    let folder_id: Option<String> = row.get("folderId");
    let name: String = row.get("name");
    let version_rel = storage::generate_stored_path(
        &state,
        &owner_id,
        folder_id.as_deref(),
        &name,
        storage_location.as_deref(),
    )
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "wopi: version path");
        WopiFail::internal()
    })?;
    if let Err(e) = storage::write_bytes(
        &state,
        storage_location.as_deref(),
        &version_rel,
        &old_bytes,
    )
    .await
    {
        tracing::error!(error = %e, "wopi: write version bytes");
        return Err(WopiFail::internal());
    }

    // Transaksi: insert versi → tulis byte baru in-place → update baris →
    // prune maks 10 versi.
    let mut tx = state.db.begin().await.map_err(|e| {
        tracing::error!(error = %e, "wopi: begin tx");
        WopiFail::internal()
    })?;
    let tx_result: std::result::Result<(), sqlx::Error> = async {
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
        .bind(row.get::<String, _>("mimeType"))
        .bind(crate::db::prisma_now())
        .execute(&mut *tx)
        .await?;

        storage::write_bytes(
            &state,
            storage_location.as_deref(),
            &file_path,
            &new_bytes,
        )
        .await
        .map_err(|e| sqlx::Error::Protocol(format!("write: {e}")))?;

        sqlx::query(if cfg!(feature = "postgres") {
            "UPDATE \"File\" SET \"fileSize\" = $1, \"contentHash\" = NULL, \"updatedAt\" = $2::timestamptz WHERE \"id\" = $3"
        } else {
            "UPDATE File SET fileSize = ?, contentHash = NULL, updatedAt = ? WHERE id = ?"
        })
            .bind(new_size)
            .bind(crate::db::prisma_now())
            .bind(&file_id)
            .execute(&mut *tx)
            .await?;

        prune_old_versions(&state, &mut tx, &file_id).await?;
        Ok(())
    }
    .await;

    if let Err(e) = tx_result {
        // DB gagal setelah byte terganti → kembalikan byte lama supaya
        // filesystem dan DB tetap sinkron + hapus salinan versi yatim.
        storage::delete_file_bytes(&state, &version_rel, storage_location.as_deref()).await;
        if let Err(e2) =
            storage::write_bytes(&state, storage_location.as_deref(), &file_path, &old_bytes).await
        {
            tracing::warn!(error = %e2, "wopi: rollback restore failed");
        }
        tracing::error!(error = %e, "wopi: transaction failed");
        return Err(WopiFail::internal());
    }
    tx.commit().await.map_err(|e| {
        tracing::error!(error = %e, "wopi: commit");
        WopiFail::internal()
    })?;

    // `updateUserStorage(ownerId)` — no-op (quirk lama: kolom storageUsed
    // memang tidak pernah dihitung ulang di sini).

    // Balas 200 tanpa body (mirror `new Response(null, { status: 200 })`).
    Ok(Response::new(axum::body::Body::empty()))
}
