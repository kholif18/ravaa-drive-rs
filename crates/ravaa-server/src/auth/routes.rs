//! Rute auth — bentuk response identik dengan `app/api/auth/*` lama.

use super::{jwt, AuthUser};
use crate::db;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use axum::{
    extract::State,
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    Extension, Json,
};
use serde::Deserialize;
use serde_json::json;
use std::time::Duration;

const SESSION_MAX_AGE: i64 = 7 * 24 * 60 * 60;

/// `GET /api/health` — liveness publik (Docker HEALTHCHECK + Android).
pub async fn health() -> Json<serde_json::Value> {
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    Json(json!({
        "success": true,
        "data": { "status": "ok", "time": now, "app": "ravaa-drive", "version": env!("CARGO_PKG_VERSION") }
    }))
}

#[derive(Debug, Deserialize)]
pub struct LoginBody {
    pub email: Option<String>,
    pub password: Option<String>,
}

fn cookie_secure(state: &AppState, headers: &HeaderMap) -> bool {
    state.config.cookie_secure(
        headers
            .get("x-forwarded-proto")
            .and_then(|v| v.to_str().ok()),
    )
}

/// `POST /api/auth/login` — bcrypt cost 12, cookie `token` httpOnly 7 hari.
pub async fn login(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<LoginBody>,
) -> ApiResult<Response> {
    let email = body
        .email
        .as_deref()
        .map(|e| e.trim().to_lowercase())
        .unwrap_or_default();
    let password = body.password.unwrap_or_default();

    if email.is_empty() || password.is_empty() {
        return Ok((
            StatusCode::BAD_REQUEST,
            Json(json!({ "success": false, "error": "Email dan password diperlukan" })),
        )
            .into_response());
    }

    let window = Duration::from_secs(state.config.login_lockout_minutes as u64 * 60);
    let lock = window;
    if !state.login_attempts.allowed(&email, window) {
        return Ok((
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({ "success": false, "error": "Terlalu banyak percobaan login. Coba lagi nanti.", "field": "email" })),
        )
            .into_response());
    }

    let row = sqlx::query(
        "SELECT id, email, password, fullName, avatarPath, role, isActive FROM User WHERE email = ?",
    )
    .bind(&email)
    .fetch_optional(&state.db)
    .await?;

    let row = match row {
        Some(r) => r,
        None => {
            return Ok((
                StatusCode::UNAUTHORIZED,
                Json(
                    json!({ "success": false, "error": "Email tidak ditemukan", "field": "email" }),
                ),
            )
                .into_response());
        }
    };

    use sqlx::Row;
    if !row.get::<bool, _>("isActive") {
        return Ok((
            StatusCode::FORBIDDEN,
            Json(json!({ "success": false, "error": "Akun dinonaktifkan, hubungi admin", "field": "email" })),
        )
            .into_response());
    }

    let hash: String = row.get("password");
    // bcryptjs lama menulis $2a$ — bcrypt crate menerima $2a$/$2b$/$2y$.
    let valid = bcrypt::verify(&password, &hash).unwrap_or(false);
    if !valid {
        state
            .login_attempts
            .record_failure(&email, state.config.max_login_attempts, window, lock);
        return Ok((
            StatusCode::UNAUTHORIZED,
            Json(json!({ "success": false, "error": "Password salah", "field": "password" })),
        )
            .into_response());
    }

    state.login_attempts.reset(&email);

    let id: String = row.get("id");
    let role: String = row.get("role");
    let token = jwt::sign(&state.config.jwt_secret, &id, &email, &role);

    let secure = cookie_secure(&state, &headers);
    let cookie = format!(
        "token={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={SESSION_MAX_AGE}{}",
        if secure { "; Secure" } else { "" }
    );

    let mut res = Json(json!({
        "success": true,
        "user": {
            "id": id,
            "email": email,
            "fullName": row.get::<Option<String>, _>("fullName"),
            "avatarPath": row.get::<Option<String>, _>("avatarPath"),
            "role": role,
        }
    }))
    .into_response();
    res.headers_mut().append(
        header::SET_COOKIE,
        HeaderValue::from_str(&cookie)
            .map_err(|e| ApiError::internal(format!("cookie invalid: {e}")))?,
    );
    Ok(res)
}

/// `POST /api/auth/logout` — hapus cookie.
pub async fn logout(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Response> {
    let secure = cookie_secure(&state, &headers);
    let cookie = format!(
        "token=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0{}",
        if secure { "; Secure" } else { "" }
    );
    let mut res = Json(json!({ "success": true })).into_response();
    res.headers_mut().append(
        header::SET_COOKIE,
        HeaderValue::from_str(&cookie)
            .map_err(|e| ApiError::internal(format!("cookie invalid: {e}")))?,
    );
    Ok(res)
}

/// `GET /api/auth/me` — user sesi; BigInt → string (mirror sanitizeBigInt).
pub async fn me(Extension(user): Extension<AuthUser>) -> Json<serde_json::Value> {
    Json(json!({
        "success": true,
        "data": {
            "user": {
                "id": user.id,
                "email": user.email,
                "fullName": user.full_name,
                "avatarPath": user.avatar_path,
                "role": user.role,
                "storageLimit": user.storage_limit.to_string(),
                "storageUsed": user.storage_used.to_string(),
            }
        }
    }))
}

// ── Token API Android ─────────────────────────────────────────────────────

#[derive(Debug, Deserialize)]
pub struct ValidateTokenBody {
    pub token: Option<String>,
}

/// `POST /api/auth/token` — validasi token `ravaa_…` (public).
pub async fn validate_token(
    State(state): State<AppState>,
    Json(body): Json<ValidateTokenBody>,
) -> ApiResult<Response> {
    use sqlx::Row;

    let token = match body.token.filter(|t| !t.is_empty()) {
        Some(t) => t,
        None => {
            return Ok((
                StatusCode::BAD_REQUEST,
                Json(json!({ "success": false, "error": "token required" })),
            )
                .into_response());
        }
    };

    let invalid = || {
        (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "success": false, "error": "Invalid token" })),
        )
            .into_response()
    };

    if !token.starts_with("ravaa_") {
        return Ok(invalid());
    }
    let hash = {
        use sha2::{Digest, Sha256};
        hex::encode(Sha256::digest(token.as_bytes()))
    };

    let row = sqlx::query(
        "SELECT t.id AS tokenId, t.scopes, t.prefix, t.expiresAt, t.revokedAt, \
                u.id, u.email, u.fullName, u.role \
         FROM ApiToken t JOIN User u ON u.id = t.userId WHERE t.tokenHash = ?",
    )
    .bind(&hash)
    .fetch_optional(&state.db)
    .await?;

    let row = match row {
        Some(r) => r,
        None => return Ok(invalid()),
    };
    if row.get::<Option<String>, _>("revokedAt").is_some() {
        return Ok(invalid());
    }
    if let Some(exp) = row.get::<Option<String>, _>("expiresAt") {
        match crate::db::parse_dt(&exp) {
            Some(exp) if exp < chrono::Utc::now() => {
                return Ok((
                    StatusCode::UNAUTHORIZED,
                    Json(json!({ "success": false, "error": "Token expired" })),
                )
                    .into_response());
            }
            None => return Ok(invalid()),
            _ => {}
        }
    }

    let token_id: String = row.get("tokenId");
    let _ = sqlx::query("UPDATE ApiToken SET lastUsedAt = ? WHERE id = ?")
        .bind(crate::db::prisma_now())
        .bind(&token_id)
        .execute(&state.db)
        .await;

    let scopes: String = row.get("scopes");
    Ok(Json(json!({
        "success": true,
        "data": {
            "user": {
                "id": row.get::<String, _>("id"),
                "email": row.get::<String, _>("email"),
                "fullName": row.get::<Option<String>, _>("fullName"),
                "role": row.get::<String, _>("role"),
            },
            "scopes": scopes.split(',').collect::<Vec<_>>(),
            "prefix": row.get::<String, _>("prefix"),
        }
    }))
    .into_response())
}

#[derive(Debug, Deserialize)]
pub struct MobileLoginBody {
    pub email: Option<String>,
    pub password: Option<String>,
    #[serde(rename = "deviceName")]
    pub device_name: Option<String>,
}

/// `POST /api/auth/mobile-login` — email+password → token `ravaa_` baru (public).
pub async fn mobile_login(
    State(state): State<AppState>,
    Json(body): Json<MobileLoginBody>,
) -> ApiResult<Response> {
    use base64::Engine;
    use sha2::{Digest, Sha256};
    use sqlx::Row;

    let email = body
        .email
        .as_deref()
        .map(|e| e.trim().to_lowercase())
        .unwrap_or_default();
    let password = body.password.unwrap_or_default();
    let device_name = body
        .device_name
        .as_deref()
        .map(|d| d.trim().chars().take(100).collect::<String>())
        .filter(|d| !d.is_empty())
        .unwrap_or_else(|| "Android Device".to_string());

    if email.is_empty() || password.is_empty() {
        return Ok((
            StatusCode::BAD_REQUEST,
            Json(json!({ "success": false, "error": "Email dan password diperlukan" })),
        )
            .into_response());
    }

    let window = Duration::from_secs(state.config.login_lockout_minutes as u64 * 60);
    if !state.login_attempts.allowed(&email, window) {
        return Ok((
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({ "success": false, "error": "Terlalu banyak percobaan login. Coba lagi nanti." })),
        )
            .into_response());
    }

    let bad_credentials = || {
        (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "success": false, "error": "Email atau password salah" })),
        )
            .into_response()
    };

    let row = sqlx::query(
        "SELECT id, email, password, fullName, role, isActive FROM User WHERE email = ?",
    )
    .bind(&email)
    .fetch_optional(&state.db)
    .await?;

    let row = match row {
        Some(r) if r.get::<bool, _>("isActive") => r,
        _ => return Ok(bad_credentials()),
    };

    let hash: String = row.get("password");
    if !bcrypt::verify(&password, &hash).unwrap_or(false) {
        state.login_attempts.record_failure(
            &email,
            state.config.max_login_attempts,
            window,
            window,
        );
        return Ok(bad_credentials());
    }
    state.login_attempts.reset(&email);

    // ravaa_ + base64url(32 byte acak) — format identik crypto.randomBytes(32)
    let mut raw_bytes = [0u8; 32];
    rand::RngCore::fill_bytes(&mut rand::rng(), &mut raw_bytes);
    let raw = format!(
        "ravaa_{}",
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(raw_bytes)
    );
    let token_hash = hex::encode(Sha256::digest(raw.as_bytes()));
    let prefix: String = raw.chars().take(12).collect();
    let scopes = "drive,notes,tasks,photos";

    let id = crate::util::new_id();
    sqlx::query(
        "INSERT INTO ApiToken (id, userId, name, tokenHash, prefix, scopes, createdAt) \
         VALUES (?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(row.get::<String, _>("id"))
    .bind(&device_name)
    .bind(&token_hash)
    .bind(&prefix)
    .bind(scopes)
    .bind(db::prisma_now())
    .execute(&state.db)
    .await?;

    Ok(Json(json!({
        "success": true,
        "data": {
            "token": raw,
            "user": {
                "id": row.get::<String, _>("id"),
                "email": row.get::<String, _>("email"),
                "fullName": row.get::<Option<String>, _>("fullName"),
                "role": row.get::<String, _>("role"),
            },
            "scopes": scopes.split(',').collect::<Vec<_>>(),
            "prefix": prefix,
            "message": "Login berhasil — token untuk Android",
        }
    }))
    .into_response())
}
