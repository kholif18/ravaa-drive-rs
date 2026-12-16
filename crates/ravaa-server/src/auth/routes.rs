//! Rute auth — bentuk response identik dengan `app/api/auth/*` lama.

use super::{jwt, AuthUser};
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
