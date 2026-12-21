//! Rute auth — bentuk response identik dengan `app/api/auth/*` lama.

use super::{jwt, queries, AuthUser};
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
#[utoipa::path(
    get,
    path = "/api/health",
    tag = "system",
    responses(
        (status = 200, description = "Server hidup", body = Value,
            example = json!({"success": true, "data": {"status": "ok"}}))
    )
)]
pub async fn health() -> Json<serde_json::Value> {
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    Json(json!({
        "success": true,
        "data": { "status": "ok", "time": now, "app": "ravaa-drive", "version": env!("CARGO_PKG_VERSION") }
    }))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct LoginBody {
    pub email: Option<String>,
    pub password: Option<String>,
}

/// Simpan snapshot lockout ke AppSettings (best-effort — kegagalan
/// hanya dicatat, login tidak boleh gagal karenanya).
async fn persist_attempts(state: &AppState) {
    if let Err(e) = crate::auth::persist_lockouts(state).await {
        tracing::warn!(error = %e, "gagal menyimpan state lockout login");
    }
}

fn cookie_secure(state: &AppState, headers: &HeaderMap) -> bool {
    state.config.cookie_secure(
        headers
            .get("x-forwarded-proto")
            .and_then(|v| v.to_str().ok()),
    )
}

/// `POST /api/auth/login` — bcrypt cost 12, cookie `token` httpOnly 7 hari.
#[utoipa::path(
    post,
    path = "/api/auth/login",
    tag = "auth",
    request_body = LoginBody,
    responses(
        (status = 200, description = "Login sukses, set cookie sesi", body = Value),
        (status = 400, description = "Email/password kosong", body = Value),
        (status = 401, description = "Kredensial salah", body = Value),
        (status = 403, description = "Akun dinonaktifkan", body = Value),
        (status = 429, description = "Terlalu banyak percobaan login", body = Value)
    )
)]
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
    // Lockout per-email (lama) + per-IP (baru): ambang IP = 4× lipat
    // ambang email (min. 20) — menyaring credential stuffing lintas akun
    // tanpa mengunci pengguna sah di balik NAT yang sama terlalu cepat.
    let ip_key = format!("ip:{}", crate::auth::client_ip(&headers));
    let max_ip = (state.config.max_login_attempts * 4).max(20);
    if !state.login_attempts.allowed(&ip_key, window) {
        return Ok((
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({ "success": false, "error": "Terlalu banyak percobaan login. Coba lagi nanti.", "field": "email" })),
        )
            .into_response());
    }
    if !state.login_attempts.allowed(&email, window) {
        return Ok((
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({ "success": false, "error": "Terlalu banyak percobaan login. Coba lagi nanti.", "field": "email" })),
        )
            .into_response());
    }

    let row = sqlx::query(queries::SELECT_USER_BY_EMAIL)
        .bind(&email)
        .fetch_optional(&state.db)
        .await?;

    let row = match row {
        Some(r) => r,
        None => {
            state
                .login_attempts
                .record_failure(&ip_key, max_ip, window, lock);
            persist_attempts(&state).await;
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
    #[cfg(feature = "postgres")]
    let is_active_col = "isActive";
    #[cfg(not(feature = "postgres"))]
    let is_active_col = "isActive";
    if !row.get::<bool, _>(is_active_col) {
        state
            .login_attempts
            .record_failure(&ip_key, max_ip, window, lock);
        persist_attempts(&state).await;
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
        state
            .login_attempts
            .record_failure(&ip_key, max_ip, window, lock);
        persist_attempts(&state).await;
        return Ok((
            StatusCode::UNAUTHORIZED,
            Json(json!({ "success": false, "error": "Password salah", "field": "password" })),
        )
            .into_response());
    }

    state.login_attempts.reset(&email);
    persist_attempts(&state).await;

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
#[utoipa::path(
    post,
    path = "/api/auth/logout",
    tag = "auth",
    responses(
        (status = 200, description = "Sesi dihapus (cookie di-clear)", body = Value)
    )
)]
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
#[utoipa::path(
    get,
    path = "/api/auth/me",
    tag = "auth",
    security(("ravaa_session" = [])),
    responses(
        (status = 200, description = "Data user sesi aktif", body = Value),
        (status = 401, description = "Tidak ada sesi valid", body = Value)
    )
)]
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

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct ValidateTokenBody {
    pub token: Option<String>,
}

/// `POST /api/auth/token` — validasi token `ravaa_…` (public).
#[utoipa::path(
    post,
    path = "/api/auth/token",
    tag = "auth",
    request_body = ValidateTokenBody,
    responses(
        (status = 200, description = "Token valid, user dikembalikan", body = Value),
        (status = 400, description = "Token kosong", body = Value),
        (status = 401, description = "Token tidak dikenal/kedaluwarsa", body = Value)
    )
)]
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

    let row = sqlx::query(queries::SELECT_API_TOKEN_BY_ID)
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
    let _ = sqlx::query(queries::UPDATE_API_TOKEN_LAST_USED_BY_ID)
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

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct MobileLoginBody {
    pub email: Option<String>,
    pub password: Option<String>,
    #[serde(rename = "deviceName")]
    pub device_name: Option<String>,
}

/// `POST /api/auth/mobile-login` — email+password → token `ravaa_` baru (public).
#[utoipa::path(
    post,
    path = "/api/auth/mobile-login",
    tag = "auth",
    request_body = MobileLoginBody,
    responses(
        (status = 200, description = "Token API baru dibuat", body = Value),
        (status = 400, description = "Email/password kosong", body = Value),
        (status = 401, description = "Kredensial salah", body = Value),
        (status = 429, description = "Terlalu banyak percobaan login", body = Value)
    )
)]
pub async fn mobile_login(
    State(state): State<AppState>,
    headers: HeaderMap,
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
    // Lockout per-IP sama seperti login web (ambang 4× ambang email).
    let ip_key = format!("ip:{}", crate::auth::client_ip(&headers));
    let max_ip = (state.config.max_login_attempts * 4).max(20);
    if !state.login_attempts.allowed(&ip_key, window) {
        return Ok((
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({ "success": false, "error": "Terlalu banyak percobaan login. Coba lagi nanti." })),
        )
            .into_response());
    }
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

    let row = sqlx::query(queries::SELECT_USER_BY_EMAIL_FULL)
        .bind(&email)
        .fetch_optional(&state.db)
        .await?;

    let row = match row {
        Some(r) if r.get::<bool, _>("isActive") => r,
        _ => {
            state
                .login_attempts
                .record_failure(&ip_key, max_ip, window, window);
            persist_attempts(&state).await;
            return Ok(bad_credentials());
        }
    };

    let hash: String = row.get("password");
    if !bcrypt::verify(&password, &hash).unwrap_or(false) {
        state.login_attempts.record_failure(
            &email,
            state.config.max_login_attempts,
            window,
            window,
        );
        state
            .login_attempts
            .record_failure(&ip_key, max_ip, window, window);
        persist_attempts(&state).await;
        return Ok(bad_credentials());
    }
    state.login_attempts.reset(&email);
    persist_attempts(&state).await;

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
    sqlx::query(queries::INSERT_API_TOKEN)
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
