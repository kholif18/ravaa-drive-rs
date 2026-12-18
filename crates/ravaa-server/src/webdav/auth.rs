//! Autentikasi WebDAV — HTTP Basic Auth + Bearer token.
//!
//! WebDAV clients (Finder, Explorer, rclone, Cyberduck) umumnya memakai
//! HTTP Basic Auth (`Authorization: Basic base64(email:password)`).
//! Bearer token juga didukung untuk akses programatik.

use axum::http::{
    header::{self, HeaderMap},
    StatusCode,
};
use axum::response::{IntoResponse, Response};
use base64::Engine;
use sqlx::Row;

use crate::auth::AuthUser;
use crate::state::AppState;

/// Autentikasi request WebDAV: Basic (email:password) atau Bearer token.
///
/// Kembalikan `AuthUser` bila berhasil, atau `Response` 401 bila gagal.
pub async fn authenticate(state: &AppState, headers: &HeaderMap) -> Result<AuthUser, Response> {
    let auth_header = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");

    if let Some(encoded) = auth_header.strip_prefix("Basic ") {
        authenticate_basic(state, encoded.trim()).await
    } else if let Some(token) = auth_header.strip_prefix("Bearer ") {
        crate::auth::resolve_token(state, token.trim())
            .await
            .ok_or_else(unauthorized_response)
    } else {
        Err(unauthorized_response())
    }
}

/// Autentikasi HTTP Basic: decode base64 → email:password → verifikasi bcrypt.
async fn authenticate_basic(state: &AppState, encoded: &str) -> Result<AuthUser, Response> {
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .map_err(|_| unauthorized_response())?;
    let credentials = String::from_utf8(decoded).map_err(|_| unauthorized_response())?;
    // split_once pada ':' pertama — email tidak boleh mengandung ':',
    // tapi password boleh (mis. password berisi ':').
    let (email, password) = credentials
        .split_once(':')
        .ok_or_else(unauthorized_response)?;

    let row = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"id\", \"email\", \"password\", \"fullName\", \"avatarPath\", \"role\", \"storageLimit\", \"storageUsed\" \
         FROM \"User\" WHERE \"email\" = $1 AND \"isActive\" = true"
    } else {
        "SELECT id, email, password, fullName, avatarPath, role, storageLimit, storageUsed \
         FROM User WHERE email = ? AND isActive = true"
    })
    .bind(email)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| unauthorized_response())?;

    let row = row.ok_or_else(unauthorized_response)?;
    let hash: String = row.get("password");

    if !bcrypt::verify(password, &hash).unwrap_or(false) {
        return Err(unauthorized_response());
    }

    Ok(AuthUser {
        id: row.get("id"),
        email: row.get("email"),
        full_name: row.get("fullName"),
        avatar_path: row.get("avatarPath"),
        role: row.get("role"),
        storage_limit: row.get("storageLimit"),
        storage_used: row.get("storageUsed"),
    })
}

/// 401 dengan header `WWW-Authenticate: Basic` — memicu prompt kredensial
/// di browser/file manager.
fn unauthorized_response() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        [(header::WWW_AUTHENTICATE, "Basic realm=\"ravaa-drive\"")],
        "Unauthorized",
    )
        .into_response()
}
