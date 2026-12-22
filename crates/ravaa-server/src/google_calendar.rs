//! Google Calendar OAuth2 untuk Fase 2.
//!
//! Flow: browser → Google authorization → callback Ravaa → exchange code
//! → simpan refresh/access token di `CalendarConnection`.
//! Sinkronisasi CalDAV diimplementasikan pada langkah berikutnya.

use axum::{
    extract::{Extension, Query, State},
    response::{IntoResponse, Redirect},
    Json,
};
use jsonwebtoken::{decode, encode, Algorithm, DecodingKey, EncodingKey, Header, Validation};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::Row;
use uuid::Uuid;

use crate::auth::AuthUser;
use crate::db::prisma_now;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

#[derive(Debug, Serialize, Deserialize)]
struct OAuthState {
    user_id: String,
    code_verifier: String,
    iat: u64,
    exp: u64,
}

fn isolated_calendar_id(user_id: &str, google_calendar_id: &str) -> String {
    format!("gcal-{user_id}-{google_calendar_id}")
}

fn isolated_event_id(user_id: &str, google_event_id: &str) -> String {
    format!("gcal-{user_id}-{google_event_id}")
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn base64url(input: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(input)
}

fn sign_state(secret: &[u8], user_id: &str) -> Result<String, ApiError> {
    let now = now_secs();
    let claims = OAuthState {
        user_id: user_id.to_string(),
        code_verifier: base64url(&Uuid::new_v4().as_bytes()[..]),
        iat: now,
        exp: now + 600,
    };
    let key = EncodingKey::from_secret(secret)
        .map_err(|_| ApiError::internal("Gagal membuat OAuth state"))?;
    encode(&Header::new(Algorithm::HS256), &claims, &key)
        .map_err(|_| ApiError::internal("Gagal membuat OAuth state"))
}

fn verify_state(secret: &[u8], state: &str) -> Option<OAuthState> {
    let mut validation = Validation::new(Algorithm::HS256);
    validation.required_spec_claims.insert("exp".to_string());
    let key = DecodingKey::from_secret(secret).ok()?;
    decode::<OAuthState>(state, &key, &validation)
        .ok()
        .map(|d| d.claims)
}

/// Redirect URI efektif: setting DB → env `GOOGLE_OAUTH_REDIRECT_URI`
/// → `APP_URL` + path callback → localhost (dev). Dipakai bersama oleh
/// `oauth_config` (yang dikirim ke Google) dan halaman Admin Settings
/// (yang ditampilkan) agar keduanya tidak pernah berbeda — dulu UI
/// mem-fallback sendiri ke localhost sehingga nilai tampil ≠ dipakai.
pub(crate) fn effective_redirect_uri(stored: Option<&str>) -> String {
    if let Some(v) = stored.filter(|s| !s.trim().is_empty()) {
        return v.to_string();
    }
    if let Ok(v) = std::env::var("GOOGLE_OAUTH_REDIRECT_URI") {
        if !v.trim().is_empty() {
            return v;
        }
    }
    if let Ok(base) = std::env::var("APP_URL") {
        if !base.trim().is_empty() {
            return format!(
                "{}/api/calendar/google/callback",
                base.trim_end_matches('/')
            );
        }
    }
    "http://localhost:2713/api/calendar/google/callback".to_string()
}

async fn oauth_config(state: &AppState) -> Result<(String, String, String), ApiError> {
    async fn setting(state: &AppState, key: &str) -> Option<String> {
        #[cfg(feature = "postgres")]
        let row = sqlx::query("SELECT \"value\" FROM \"AppSettings\" WHERE \"key\"=$1 LIMIT 1")
            .bind(key)
            .fetch_optional(&state.db)
            .await
            .ok()
            .flatten();
        #[cfg(not(feature = "postgres"))]
        let row = sqlx::query("SELECT value FROM AppSettings WHERE key=? LIMIT 1")
            .bind(key)
            .fetch_optional(&state.db)
            .await
            .ok()
            .flatten();
        row.and_then(|r| {
            r.get::<Option<String>, _>("value")
                .filter(|v| !v.trim().is_empty())
        })
    }

    let client_id = match setting(state, "google_oauth_client_id").await {
        Some(v) => v,
        None => std::env::var("GOOGLE_OAUTH_CLIENT_ID").unwrap_or_default(),
    };
    let client_secret = match setting(state, "google_oauth_client_secret").await {
        Some(v) => v,
        None => std::env::var("GOOGLE_OAUTH_CLIENT_SECRET").unwrap_or_default(),
    };
    let redirect =
        effective_redirect_uri(setting(state, "google_oauth_redirect_uri").await.as_deref());

    if client_id.trim().is_empty() {
        return Err(ApiError::bad_request(
            "Google OAuth belum dikonfigurasi: Client ID",
        ));
    }
    if client_secret.trim().is_empty() {
        return Err(ApiError::bad_request(
            "Google OAuth belum dikonfigurasi: Client Secret",
        ));
    }

    Ok((client_id, client_secret, redirect))
}

#[derive(Debug, Deserialize)]
pub struct CallbackQuery {
    pub code: Option<String>,
    pub state: Option<String>,
    pub error: Option<String>,
}

#[utoipa::path(
    get,
    path = "/api/calendar/google/status",
    tag = "calendar",
    security(("ravaa_session" = [])),
    responses((status = 200, description = "Status koneksi Google Calendar", body = Value))
)]
pub async fn google_status(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> ApiResult<Json<Value>> {
    #[cfg(feature = "postgres")]
    let row = sqlx::query(
        "SELECT \"accountEmail\", \"expiresAt\", \"scope\", \"updatedAt\" FROM \"CalendarConnection\" WHERE \"ownerId\"=$1 AND \"provider\"='google'"
    )
    .bind(&user.id)
    .fetch_optional(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;

    #[cfg(not(feature = "postgres"))]
    let row = sqlx::query(
        "SELECT accountEmail, expiresAt, scope, updatedAt FROM CalendarConnection WHERE ownerId=? AND provider='google'"
    )
    .bind(&user.id)
    .fetch_optional(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;

    let (configured, _, _) = oauth_config(&state)
        .await
        .map(|v| (true, v.0, v.2))
        .unwrap_or((false, String::new(), String::new()));

    if let Some(r) = row {
        return Ok(Json(json!({
            "success": true,
            "data": {
                "configured": configured,
                "connected": true,
                "accountEmail": r.get::<Option<String>, _>("accountEmail"),
                "expiresAt": r.get::<Option<String>, _>("expiresAt"),
                "scope": r.get::<Option<String>, _>("scope"),
                "updatedAt": r.get::<String, _>("updatedAt")
            }
        })));
    }

    Ok(Json(json!({
        "success": true,
        "data": { "configured": configured, "connected": false }
    })))
}

#[utoipa::path(
    get,
    path = "/api/calendar/google/connect",
    tag = "calendar",
    security(("ravaa_session" = [])),
    responses((status = 200, description = "URL otorisasi Google", body = Value))
)]
pub async fn google_connect(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> ApiResult<Json<Value>> {
    let (client_id, _client_secret, redirect_uri) = oauth_config(&state).await?;
    let state_token = sign_state(&state.config.jwt_secret, &user.id)?;

    let mut url = reqwest::Url::parse("https://accounts.google.com/o/oauth2/v2/auth")
        .map_err(|_| ApiError::internal("Invalid Google OAuth endpoint"))?;
    url.query_pairs_mut()
        .append_pair("client_id", &client_id)
        .append_pair("redirect_uri", &redirect_uri)
        .append_pair("response_type", "code")
        .append_pair(
            "scope",
            "openid email https://www.googleapis.com/auth/calendar",
        )
        .append_pair("state", &state_token)
        .append_pair("access_type", "offline")
        .append_pair("prompt", "consent")
        .append_pair("include_granted_scopes", "true");

    Ok(Json(json!({
        "success": true,
        "data": { "authorizationUrl": url.to_string(), "redirectUri": redirect_uri }
    })))
}

#[utoipa::path(
    get,
    path = "/api/calendar/google/callback",
    tag = "calendar",
    responses((status = 302, description = "Redirect kembali ke /calendar"))
)]
pub async fn google_callback(
    State(state): State<AppState>,
    Query(query): Query<CallbackQuery>,
) -> ApiResult<impl IntoResponse> {
    if let Some(_error) = query.error {
        return Ok(Redirect::to("/calendar?googleError=authorization_denied").into_response());
    }

    let state_claim = query
        .state
        .as_deref()
        .and_then(|v| verify_state(&state.config.jwt_secret, v))
        .ok_or_else(|| ApiError::bad_request("OAuth state tidak valid atau kedaluwarsa"))?;
    let code = query
        .code
        .ok_or_else(|| ApiError::bad_request("Authorization code tidak ditemukan"))?;

    let (client_id, client_secret, redirect_uri) = oauth_config(&state).await?;

    let client = reqwest::Client::new();
    let token_res = client
        .post("https://oauth2.googleapis.com/token")
        .form(&[
            ("code", code.as_str()),
            ("client_id", client_id.as_str()),
            ("client_secret", client_secret.as_str()),
            ("redirect_uri", redirect_uri.as_str()),
            ("grant_type", "authorization_code"),
        ])
        .send()
        .await
        .map_err(|e| ApiError::internal_leaky(format!("Google token exchange gagal: {e}")))?;

    if !token_res.status().is_success() {
        let text = token_res
            .text()
            .await
            .unwrap_or_else(|_| "unknown".to_string());
        tracing::warn!(error = %text, "Google OAuth token exchange ditolak");
        return Ok(Redirect::to("/calendar?googleError=token_exchange_failed").into_response());
    }

    let token_text = token_res
        .text()
        .await
        .map_err(|e| ApiError::internal_leaky(format!("Google token response invalid: {e}")))?;
    let token: Value = serde_json::from_str(&token_text)
        .map_err(|e| ApiError::internal_leaky(format!("Google token JSON invalid: {e}")))?;

    let access_token = token
        .get("access_token")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let refresh_token = token.get("refresh_token").and_then(|v| v.as_str());
    let scope = token.get("scope").and_then(|v| v.as_str());
    let expires_in = token
        .get("expires_in")
        .and_then(|v| v.as_i64())
        .unwrap_or(3600);
    let expires_at = chrono::Utc::now().timestamp() + expires_in;

    let account_email = {
        let client = reqwest::Client::new();
        match client
            .get("https://openidconnect.googleapis.com/v1/userinfo")
            .bearer_auth(access_token)
            .send()
            .await
        {
            Ok(res) if res.status().is_success() => res
                .text()
                .await
                .ok()
                .and_then(|text| serde_json::from_str::<Value>(&text).ok())
                .and_then(|json| {
                    json.get("email")
                        .and_then(|v| v.as_str())
                        .map(str::to_string)
                }),
            _ => None,
        }
    };

    if access_token.is_empty() {
        return Ok(Redirect::to("/calendar?googleError=no_access_token").into_response());
    }

    let now = prisma_now();
    let id = Uuid::new_v4().to_string();

    #[cfg(feature = "postgres")]
    sqlx::query(
        "INSERT INTO \"CalendarConnection\" (\"id\",\"ownerId\",\"provider\",\"accountEmail\",\"accessToken\",\"refreshToken\",\"expiresAt\",\"scope\",\"createdAt\",\"updatedAt\") VALUES ($1,$2,'google',$3,$4,$5,$6,$7,$8,$8) ON CONFLICT (\"ownerId\",\"provider\") DO UPDATE SET \"accountEmail\"=COALESCE(EXCLUDED.\"accountEmail\",\"CalendarConnection\".\"accountEmail\"), \"accessToken\"=EXCLUDED.\"accessToken\", \"refreshToken\"=COALESCE(EXCLUDED.\"refreshToken\",\"CalendarConnection\".\"refreshToken\"), \"expiresAt\"=EXCLUDED.\"expiresAt\", \"scope\"=EXCLUDED.\"scope\", \"updatedAt\"=EXCLUDED.\"updatedAt\""
    )
    .bind(&id).bind(&state_claim.user_id).bind(account_email.as_deref()).bind(access_token).bind(refresh_token).bind(expires_at.to_string()).bind(scope).bind(&now)
    .execute(&state.db).await.map_err(ApiError::Sqlx)?;

    #[cfg(not(feature = "postgres"))]
    sqlx::query(
        "INSERT INTO CalendarConnection (id, ownerId, provider, accountEmail, accessToken, refreshToken, expiresAt, scope, createdAt, updatedAt) VALUES (?, ?, 'google', ?, ?, ?, ?, ?, ?, ?) ON CONFLICT(ownerId, provider) DO UPDATE SET accountEmail=COALESCE(excluded.accountEmail, accountEmail), accessToken=excluded.accessToken, refreshToken=COALESCE(excluded.refreshToken, refreshToken), expiresAt=excluded.expiresAt, scope=excluded.scope, updatedAt=excluded.updatedAt"
    )
    .bind(&id).bind(&state_claim.user_id).bind(account_email.as_deref()).bind(access_token).bind(refresh_token).bind(expires_at.to_string()).bind(scope).bind(&now).bind(&now)
    .execute(&state.db).await.map_err(ApiError::Sqlx)?;

    Ok(Redirect::to("/calendar?googleConnected=1").into_response())
}

async fn refresh_access_token(
    state: &AppState,
    user_id: &str,
    access_token: &str,
    refresh_token: Option<&str>,
    expires_at: i64,
) -> ApiResult<String> {
    if !access_token.is_empty() && expires_at > chrono::Utc::now().timestamp() + 60 {
        return Ok(access_token.to_string());
    }

    let Some(refresh) = refresh_token.filter(|v| !v.is_empty()) else {
        return Err(ApiError::bad_request(
            "Refresh token Google tidak tersedia; sambungkan ulang akun",
        ));
    };
    let (client_id, client_secret, _redirect) = oauth_config(state).await?;

    let res = reqwest::Client::new()
        .post("https://oauth2.googleapis.com/token")
        .form(&[
            ("client_id", client_id.as_str()),
            ("client_secret", client_secret.as_str()),
            ("refresh_token", refresh),
            ("grant_type", "refresh_token"),
        ])
        .send()
        .await
        .map_err(|e| ApiError::internal_leaky(format!("Google refresh gagal: {e}")))?;

    if !res.status().is_success() {
        return Err(ApiError::bad_request(
            "Google menolak refresh token; sambungkan ulang akun",
        ));
    }

    let text = res
        .text()
        .await
        .map_err(|e| ApiError::internal_leaky(format!("Refresh response invalid: {e}")))?;
    let token: Value = serde_json::from_str(&text)
        .map_err(|_| ApiError::internal_leaky("Google refresh JSON invalid"))?;
    let new_access = token
        .get("access_token")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if new_access.is_empty() {
        return Err(ApiError::bad_request(
            "Google tidak mengembalikan access token baru",
        ));
    }

    let expires_in = token
        .get("expires_in")
        .and_then(|v| v.as_i64())
        .unwrap_or(3600);
    let new_expires = (chrono::Utc::now().timestamp() + expires_in).to_string();
    let now = prisma_now();

    #[cfg(feature = "postgres")]
    sqlx::query("UPDATE \"CalendarConnection\" SET \"accessToken\"=$1,\"expiresAt\"=$2,\"updatedAt\"=$3 WHERE \"ownerId\"=$4 AND \"provider\"='google'")
        .bind(&new_access).bind(&new_expires).bind(&now).bind(user_id)
        .execute(&state.db).await.map_err(ApiError::Sqlx)?;

    #[cfg(not(feature = "postgres"))]
    sqlx::query("UPDATE CalendarConnection SET accessToken=?,expiresAt=?,updatedAt=? WHERE ownerId=? AND provider='google'")
        .bind(&new_access).bind(&new_expires).bind(&now).bind(user_id)
        .execute(&state.db).await.map_err(ApiError::Sqlx)?;

    Ok(new_access)
}

/// Ringkasan pesan error Google dari body JSON error respons
/// (fallback: 200 karakter pertama body mentah).
fn google_error_detail(body: &str) -> String {
    serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| {
            v.get("error")?
                .get("message")?
                .as_str()
                .map(|s| s.to_string())
        })
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| body.chars().take(200).collect())
}

/// Field event untuk push ke Google Calendar API (create/update).
pub struct GoogleEventFields {
    pub title: String,
    pub description: Option<String>,
    pub location: Option<String>,
    pub start_at: String,
    pub end_at: Option<String>,
    pub all_day: bool,
    pub rrule: Option<String>,
    pub alarms_minutes: Vec<i64>,
}

fn google_event_body(fields: &GoogleEventFields) -> Value {
    let mut body = json!({ "summary": fields.title });
    if let Some(d) = fields.description.as_deref().filter(|s| !s.is_empty()) {
        body["description"] = json!(d);
    }
    if let Some(l) = fields.location.as_deref().filter(|s| !s.is_empty()) {
        body["location"] = json!(l);
    }
    if fields.all_day {
        let start_date = fields.start_at.chars().take(10).collect::<String>();
        body["start"] = json!({ "date": start_date });
        // Tanggal akhir all-day di Google bersifat eksklusif: bila
        // endAt di tanggal yang sama, majukan satu hari.
        let end_date = fields
            .end_at
            .as_deref()
            .map(|e| e.chars().take(10).collect::<String>())
            .filter(|e| e.as_str() > start_date.as_str())
            .unwrap_or_else(|| {
                chrono::NaiveDate::parse_from_str(&start_date, "%Y-%m-%d")
                    .ok()
                    .and_then(|d| d.checked_add_days(chrono::Days::new(1)))
                    .map(|d| d.format("%Y-%m-%d").to_string())
                    .unwrap_or_else(|| start_date.clone())
            });
        body["end"] = json!({ "date": end_date });
    } else {
        // Google menolak event BERULANG tanpa definisi zona waktu
        // ("Missing time zone definition for start time") walau
        // dateTime membawa offset — selalu kirim zona eksplisit.
        // Normalisasi ke UTC (instan sama, wall-clock mengikuti zona
        // penonton di Google Calendar seperti biasa).
        fn utc_rfc3339(s: &str) -> String {
            chrono::DateTime::parse_from_rfc3339(s)
                .map(|d| d.with_timezone(&chrono::Utc).to_rfc3339())
                .unwrap_or_else(|_| s.to_string())
        }
        body["start"] = json!({
            "dateTime": utc_rfc3339(&fields.start_at),
            "timeZone": "UTC",
        });
        if let Some(e) = &fields.end_at {
            body["end"] = json!({
                "dateTime": utc_rfc3339(e),
                "timeZone": "UTC",
            });
        }
    }
    if let Some(r) = fields
        .rrule
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let rule = if r.to_ascii_uppercase().starts_with("RRULE:") {
            r.to_string()
        } else {
            format!("RRULE:{r}")
        };
        body["recurrence"] = json!([rule]);
    }
    body["reminders"] = if fields.alarms_minutes.is_empty() {
        json!({ "useDefault": true })
    } else {
        json!({
            "useDefault": false,
            "overrides": fields
                .alarms_minutes
                .iter()
                .map(|m| json!({ "method": "popup", "minutes": m }))
                .collect::<Vec<_>>(),
        })
    };
    body
}

fn google_events_url(calendar_remote_id: &str, event_id: Option<&str>) -> ApiResult<String> {
    // Tanpa trailing slash: segmen kosong dari "/" terakhir akan
    // menghasilkan path "//" yang dibalas Google dengan 404 HTML.
    let mut url = url::Url::parse("https://www.googleapis.com/calendar/v3/calendars")
        .map_err(|_| ApiError::internal_leaky("URL Google tidak valid"))?;
    {
        let mut segs = url
            .path_segments_mut()
            .map_err(|_| ApiError::internal_leaky("URL Google tidak valid"))?;
        segs.push(calendar_remote_id).push("events");
        if let Some(id) = event_id {
            segs.push(id);
        }
    }
    Ok(url.to_string())
}

/// Access token Google milik user (refresh bila perlu) dari koneksi tersimpan.
async fn google_access_token(state: &AppState, user_id: &str) -> ApiResult<String> {
    #[cfg(feature = "postgres")]
    let conn = sqlx::query("SELECT \"accessToken\",\"refreshToken\",\"expiresAt\" FROM \"CalendarConnection\" WHERE \"ownerId\"=$1 AND \"provider\"='google'")
        .bind(user_id).fetch_optional(&state.db).await.map_err(ApiError::Sqlx)?;
    #[cfg(not(feature = "postgres"))]
    let conn = sqlx::query("SELECT accessToken,refreshToken,expiresAt FROM CalendarConnection WHERE ownerId=? AND provider='google'")
        .bind(user_id).fetch_optional(&state.db).await.map_err(ApiError::Sqlx)?;
    let Some(conn) = conn else {
        return Err(ApiError::bad_request("Google Calendar belum terhubung"));
    };
    let access_token = conn
        .get::<Option<String>, _>("accessToken")
        .unwrap_or_default();
    let refresh_token = conn.get::<Option<String>, _>("refreshToken");
    let expires_at = conn
        .get::<Option<String>, _>("expiresAt")
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(0);
    refresh_access_token(
        state,
        user_id,
        &access_token,
        refresh_token.as_deref(),
        expires_at,
    )
    .await
}

/// Kirim satu request ke Google Calendar API; kembalikan (ETag, JSON).
/// Pada status non-sukses: `bad_request` berisi detail error Google.
async fn google_calendar_request(
    state: &AppState,
    user_id: &str,
    method: reqwest::Method,
    url: String,
    body: Option<Value>,
) -> ApiResult<(Option<String>, Value)> {
    let token = google_access_token(state, user_id).await?;
    let mut req = reqwest::Client::new()
        .request(method, &url)
        .bearer_auth(&token);
    if let Some(b) = body {
        // Feature "json" reqwest tidak aktif di Cargo.toml — serialisasi
        // manual ke string dengan header JSON eksplisit.
        let text = serde_json::to_string(&b)
            .map_err(|_| ApiError::internal_leaky("Serialisasi event Google gagal"))?;
        req = req
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(text);
    }
    let resp = req
        .send()
        .await
        .map_err(|e| ApiError::internal_leaky(format!("Google Calendar gagal: {e}")))?;
    let status = resp.status();
    let etag = resp
        .headers()
        .get(reqwest::header::ETAG)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        let detail = google_error_detail(&text);
        tracing::warn!(status = %status, detail = %detail, "google calendar api ditolak");
        return Err(ApiError::bad_request(format!(
            "Google menolak ({status}): {detail}"
        )));
    }
    let parsed: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    Ok((etag, parsed))
}

/// Buat event di kalender Google. Kembalikan (google_id, etag, htmlLink).
pub async fn push_event_create(
    state: &AppState,
    user_id: &str,
    calendar_remote_id: &str,
    fields: &GoogleEventFields,
) -> ApiResult<(String, Option<String>, Option<String>)> {
    let url = google_events_url(calendar_remote_id, None)?;
    let (etag, created) = google_calendar_request(
        state,
        user_id,
        reqwest::Method::POST,
        url,
        Some(google_event_body(fields)),
    )
    .await?;
    let google_id = created
        .get("id")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if google_id.is_empty() {
        return Err(ApiError::internal_leaky(
            "Google tidak mengembalikan id event",
        ));
    }
    let etag = created
        .get("etag")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .or(etag);
    let html_link = created
        .get("htmlLink")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    Ok((google_id, etag, html_link))
}

/// Perbarui event di Google. Kembalikan (etag, htmlLink).
pub async fn push_event_update(
    state: &AppState,
    user_id: &str,
    calendar_remote_id: &str,
    google_id: &str,
    fields: &GoogleEventFields,
) -> ApiResult<(Option<String>, Option<String>)> {
    let url = google_events_url(calendar_remote_id, Some(google_id))?;
    let (etag, updated) = google_calendar_request(
        state,
        user_id,
        reqwest::Method::PATCH,
        url,
        Some(google_event_body(fields)),
    )
    .await?;
    let etag = updated
        .get("etag")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .or(etag);
    let html_link = updated
        .get("htmlLink")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    Ok((etag, html_link))
}

/// Hapus event di Google (404 dianggap sudah hilang — bukan error).
pub async fn push_event_delete(
    state: &AppState,
    user_id: &str,
    calendar_remote_id: &str,
    google_id: &str,
) -> ApiResult<()> {
    let token = google_access_token(state, user_id).await?;
    let url = google_events_url(calendar_remote_id, Some(google_id))?;
    let resp = reqwest::Client::new()
        .delete(&url)
        .bearer_auth(&token)
        .send()
        .await
        .map_err(|e| ApiError::internal_leaky(format!("Google Calendar gagal: {e}")))?;
    let status = resp.status();
    if status.is_success() || status == reqwest::StatusCode::NOT_FOUND {
        return Ok(());
    }
    let body = resp.text().await.unwrap_or_default();
    let detail = google_error_detail(&body);
    tracing::warn!(status = %status, detail = %detail, "google calendar delete ditolak");
    Err(ApiError::bad_request(format!(
        "Google menolak menghapus event ({status}): {detail}"
    )))
}

/// Remote ID kalender Google untuk calendar lokal ini, bila provider-nya
/// memang google (selain itu `None` — tidak ada yang perlu di-push).
pub async fn google_remote_id(
    state: &AppState,
    user_id: &str,
    calendar_id: &str,
) -> Option<String> {
    #[cfg(feature = "postgres")]
    let row = sqlx::query(
        "SELECT \"provider\", \"remoteId\" FROM \"Calendar\" WHERE \"id\"=$1 AND \"ownerId\"=$2",
    )
    .bind(calendar_id)
    .bind(user_id)
    .fetch_optional(&state.db)
    .await
    .ok()
    .flatten()?;
    #[cfg(not(feature = "postgres"))]
    let row = sqlx::query("SELECT provider, remoteId FROM Calendar WHERE id=? AND ownerId=?")
        .bind(calendar_id)
        .bind(user_id)
        .fetch_optional(&state.db)
        .await
        .ok()
        .flatten()?;
    if row.get::<String, _>("provider") != "google" {
        return None;
    }
    row.get::<Option<String>, _>("remoteId")
        .filter(|s| !s.is_empty())
}

/// Parse daftar menit pengingat dari JSON alarms tersimpan (`[{minutes,…}]`).
pub fn alarms_minutes_from_json(raw: &str) -> Vec<i64> {
    serde_json::from_str::<Value>(raw)
        .ok()
        .and_then(|v| v.as_array().cloned())
        .map(|arr| {
            arr.iter()
                .filter_map(|a| a.get("minutes").and_then(|m| m.as_i64()))
                .collect()
        })
        .unwrap_or_default()
}

/// Upsert satu event ke Google: buat baru bila `existing_google_id` None,
/// PATCH bila ada. Kembalikan (google_id, etag, htmlLink) final.
pub async fn push_event_upsert(
    state: &AppState,
    user_id: &str,
    calendar_remote_id: &str,
    existing_google_id: Option<&str>,
    fields: &GoogleEventFields,
) -> ApiResult<(String, Option<String>, Option<String>)> {
    match existing_google_id {
        Some(gid) => {
            let (etag, href) =
                push_event_update(state, user_id, calendar_remote_id, gid, fields).await?;
            Ok((gid.to_string(), etag, href))
        }
        None => push_event_create(state, user_id, calendar_remote_id, fields).await,
    }
}

#[utoipa::path(
    post,
    path = "/api/calendar/google/sync",
    tag = "calendar",
    security(("ravaa_session" = [])),
    responses((status = 200, description = "Sinkronisasi Google Calendar", body = Value))
)]
pub async fn google_sync(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> ApiResult<Json<Value>> {
    #[cfg(feature = "postgres")]
    let conn = sqlx::query("SELECT \"accessToken\",\"refreshToken\",\"expiresAt\" FROM \"CalendarConnection\" WHERE \"ownerId\"=$1 AND \"provider\"='google'")
        .bind(&user.id).fetch_optional(&state.db).await.map_err(ApiError::Sqlx)?;

    #[cfg(not(feature = "postgres"))]
    let conn = sqlx::query("SELECT accessToken,refreshToken,expiresAt FROM CalendarConnection WHERE ownerId=? AND provider='google'")
        .bind(&user.id).fetch_optional(&state.db).await.map_err(ApiError::Sqlx)?;

    let Some(conn) = conn else {
        return Err(ApiError::bad_request("Google Calendar belum terhubung"));
    };

    let access_token = conn
        .get::<Option<String>, _>("accessToken")
        .unwrap_or_default();
    let refresh_token = conn.get::<Option<String>, _>("refreshToken");
    let expires_at = conn
        .get::<Option<String>, _>("expiresAt")
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(0);
    let access_token = refresh_access_token(
        &state,
        &user.id,
        &access_token,
        refresh_token.as_deref(),
        expires_at,
    )
    .await?;

    let client = reqwest::Client::new();
    let list_res = client
        .get("https://www.googleapis.com/calendar/v3/users/me/calendarList")
        .bearer_auth(&access_token)
        .send()
        .await
        .map_err(|e| ApiError::internal_leaky(format!("Google calendarList gagal: {e}")))?;

    if !list_res.status().is_success() {
        let status = list_res.status();
        let body = list_res.text().await.unwrap_or_default();
        // Pesan error Google (mis. "Google Calendar API has not been
        // used in project ..." saat API belum di-enable) jauh lebih
        // berguna daripada pesan generik — tampilkan ringkasnya.
        let detail = google_error_detail(&body);
        tracing::warn!(status = %status, detail = %detail, "google calendarList ditolak");
        return Err(ApiError::bad_request(format!(
            "Google menolak akses kalender ({status}): {detail}"
        )));
    }

    let list_text = list_res
        .text()
        .await
        .map_err(|e| ApiError::internal_leaky(format!("calendarList response invalid: {e}")))?;
    let list: Value = serde_json::from_str(&list_text)
        .map_err(|_| ApiError::internal_leaky("Google calendarList JSON invalid"))?;
    let calendars = list
        .get("items")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    let now = prisma_now();
    let mut imported_calendars = 0usize;
    let mut imported_events = 0usize;

    for cal in calendars {
        let Some(cal_id) = cal.get("id").and_then(|v| v.as_str()) else {
            continue;
        };
        let cal_name = cal
            .get("summary")
            .and_then(|v| v.as_str())
            .unwrap_or("Google Calendar");
        let cal_color = cal
            .get("backgroundColor")
            .and_then(|v| v.as_str())
            .unwrap_or("#4285f4");
        let remote_url = format!("https://www.googleapis.com/calendar/v3/calendars/{cal_id}");
        let calendar_id = isolated_calendar_id(&user.id, cal_id);

        #[cfg(feature = "postgres")]
        sqlx::query(
            "INSERT INTO \"Calendar\" (\"id\",\"name\",\"description\",\"color\",\"timezone\",\"isDefault\",\"isVisible\",\"ownerId\",\"provider\",\"remoteId\",\"remoteUrl\",\"createdAt\",\"updatedAt\") VALUES ($1,$2,NULL,$3,'Asia/Jakarta',$4,true,$5,'google',$6,$7,$8,$8) ON CONFLICT (\"id\") DO UPDATE SET \"name\"=EXCLUDED.\"name\",\"color\"=EXCLUDED.\"color\",\"remoteId\"=EXCLUDED.\"remoteId\",\"remoteUrl\"=EXCLUDED.\"remoteUrl\",\"updatedAt\"=EXCLUDED.\"updatedAt\""
        ).bind(&calendar_id).bind(cal_name).bind(cal_color).bind(cal_id == "primary").bind(&user.id).bind(cal_id).bind(&remote_url).bind(&now)
        .execute(&state.db).await.map_err(ApiError::Sqlx)?;

        #[cfg(not(feature = "postgres"))]
        sqlx::query(
            "INSERT INTO Calendar (id,name,description,color,timezone,isDefault,isVisible,ownerId,provider,remoteId,remoteUrl,createdAt,updatedAt) VALUES (?, ?, NULL, ?, 'Asia/Jakarta', ?, 1, ?, 'google', ?, ?, ?, ?) ON CONFLICT(id) DO UPDATE SET name=excluded.name,color=excluded.color,remoteId=excluded.remoteId,remoteUrl=excluded.remoteUrl,updatedAt=excluded.updatedAt"
        ).bind(&calendar_id).bind(cal_name).bind(cal_color).bind(if cal_id == "primary" {1} else {0}).bind(&user.id).bind(cal_id).bind(&remote_url).bind(&now).bind(&now)
        .execute(&state.db).await.map_err(ApiError::Sqlx)?;

        imported_calendars += 1;

        let url = reqwest::Url::parse(&format!(
            "https://www.googleapis.com/calendar/v3/calendars/{}/events",
            cal_id
        ))
        .map_err(|_| ApiError::internal("Invalid Google events URL"))?;
        let mut url = url;
        url.query_pairs_mut()
            .append_pair("singleEvents", "true")
            .append_pair("showDeleted", "true")
            .append_pair("maxResults", "2500")
            .append_pair(
                "timeMin",
                chrono::Utc::now()
                    .checked_sub_signed(chrono::Duration::days(365))
                    .unwrap_or_else(chrono::Utc::now)
                    .to_rfc3339()
                    .as_str(),
            );

        let events_res = client
            .get(url)
            .bearer_auth(&access_token)
            .send()
            .await
            .map_err(|e| ApiError::internal_leaky(format!("Google events gagal: {e}")))?;
        if !events_res.status().is_success() {
            continue;
        }
        let events_text = events_res.text().await.unwrap_or_default();
        let events: Value = serde_json::from_str(&events_text).unwrap_or(json!({"items":[]}));
        let items = events
            .get("items")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();

        for ev in items {
            let Some(ev_id) = ev.get("id").and_then(|v| v.as_str()) else {
                continue;
            };
            let status = ev
                .get("status")
                .and_then(|v| v.as_str())
                .unwrap_or("confirmed");
            if status == "cancelled" {
                #[cfg(feature = "postgres")]
                sqlx::query("DELETE FROM \"CalendarEvent\" WHERE \"calendarId\"=$1 AND \"uid\"=$2")
                    .bind(&calendar_id)
                    .bind(ev_id)
                    .execute(&state.db)
                    .await
                    .map_err(ApiError::Sqlx)?;
                #[cfg(not(feature = "postgres"))]
                sqlx::query("DELETE FROM CalendarEvent WHERE calendarId=? AND uid=?")
                    .bind(&calendar_id)
                    .bind(ev_id)
                    .execute(&state.db)
                    .await
                    .map_err(ApiError::Sqlx)?;
                continue;
            }

            let title = ev
                .get("summary")
                .and_then(|v| v.as_str())
                .unwrap_or("(Tanpa judul)");
            let description = ev.get("description").and_then(|v| v.as_str());
            let location = ev.get("location").and_then(|v| v.as_str());
            let remote_href = ev.get("htmlLink").and_then(|v| v.as_str());
            let etag = ev.get("etag").and_then(|v| v.as_str());
            let start_obj = ev.get("start");
            let end_obj = ev.get("end");
            let (start_at, all_day) = if let Some(s) = start_obj
                .and_then(|v| v.get("dateTime"))
                .and_then(|v| v.as_str())
            {
                (s.to_string(), false)
            } else {
                (
                    start_obj
                        .and_then(|v| v.get("date"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    true,
                )
            };
            let end_at = if let Some(s) = end_obj
                .and_then(|v| v.get("dateTime"))
                .and_then(|v| v.as_str())
            {
                Some(s.to_string())
            } else {
                end_obj
                    .and_then(|v| v.get("date"))
                    .and_then(|v| v.as_str())
                    .map(str::to_string)
            };
            if start_at.is_empty() {
                continue;
            }

            let event_id = isolated_event_id(&user.id, ev_id);
            #[cfg(feature = "postgres")]
            sqlx::query("INSERT INTO \"CalendarEvent\" (\"id\",\"calendarId\",\"uid\",\"etag\",\"remoteHref\",\"title\",\"description\",\"location\",\"startAt\",\"endAt\",\"allDay\",\"rrule\",\"alarms\",\"attendees\",\"status\",\"createdAt\",\"updatedAt\") VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,NULL,'[]','[]','CONFIRMED',$12,$12) ON CONFLICT (\"calendarId\",\"uid\") DO UPDATE SET \"etag\"=EXCLUDED.\"etag\",\"remoteHref\"=EXCLUDED.\"remoteHref\",\"title\"=EXCLUDED.\"title\",\"description\"=EXCLUDED.\"description\",\"location\"=EXCLUDED.\"location\",\"startAt\"=EXCLUDED.\"startAt\",\"endAt\"=EXCLUDED.\"endAt\",\"allDay\"=EXCLUDED.\"allDay\",\"updatedAt\"=EXCLUDED.\"updatedAt\"")
                .bind(&event_id).bind(&calendar_id).bind(ev_id).bind(etag).bind(remote_href).bind(title).bind(description).bind(location).bind(&start_at).bind(end_at).bind(all_day).bind(&now)
                .execute(&state.db).await.map_err(ApiError::Sqlx)?;

            #[cfg(not(feature = "postgres"))]
            sqlx::query("INSERT INTO CalendarEvent (id,calendarId,uid,etag,remoteHref,title,description,location,startAt,endAt,allDay,rrule,alarms,attendees,status,createdAt,updatedAt) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, NULL, '[]', '[]', 'CONFIRMED', ?, ?) ON CONFLICT(calendarId,uid) DO UPDATE SET etag=excluded.etag,remoteHref=excluded.remoteHref,title=excluded.title,description=excluded.description,location=excluded.location,startAt=excluded.startAt,endAt=excluded.endAt,allDay=excluded.allDay,updatedAt=excluded.updatedAt")
                .bind(&event_id).bind(&calendar_id).bind(ev_id).bind(etag).bind(remote_href).bind(title).bind(description).bind(location).bind(&start_at).bind(end_at).bind(all_day as i64).bind(&now).bind(&now)
                .execute(&state.db).await.map_err(ApiError::Sqlx)?;

            imported_events += 1;
        }
    }

    Ok(Json(json!({
        "success": true,
        "data": { "importedCalendars": imported_calendars, "importedEvents": imported_events, "syncedAt": prisma_now() }
    })))
}

#[utoipa::path(
    delete,
    path = "/api/calendar/google",
    tag = "calendar",
    security(("ravaa_session" = [])),
    responses((status = 200, description = "Google Calendar diputus", body = Value))
)]
pub async fn google_disconnect(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> ApiResult<Json<Value>> {
    #[cfg(feature = "postgres")]
    sqlx::query(
        "DELETE FROM \"CalendarConnection\" WHERE \"ownerId\"=$1 AND \"provider\"='google'",
    )
    .bind(&user.id)
    .execute(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;

    #[cfg(not(feature = "postgres"))]
    sqlx::query("DELETE FROM CalendarConnection WHERE ownerId=? AND provider='google'")
        .bind(&user.id)
        .execute(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;

    Ok(Json(
        json!({ "success": true, "data": { "connected": false } }),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_isolated_calendar_id() {
        let id = isolated_calendar_id("user123", "primary");
        assert_eq!(id, "gcal-user123-primary");
        let id2 = isolated_calendar_id("user456", "primary");
        assert_ne!(id, id2);
    }

    #[test]
    fn test_isolated_event_id() {
        let id = isolated_event_id("user123", "ev_abc");
        assert_eq!(id, "gcal-user123-ev_abc");
        let id2 = isolated_event_id("user456", "ev_abc");
        assert_ne!(id, id2);
    }

    fn fields() -> GoogleEventFields {
        GoogleEventFields {
            title: "Rapat".into(),
            description: Some("agenda".into()),
            location: None,
            start_at: "2026-12-28T10:00:00+07:00".into(),
            end_at: Some("2026-12-28T10:30:00+07:00".into()),
            all_day: false,
            rrule: None,
            alarms_minutes: vec![],
        }
    }

    #[test]
    fn event_body_timed_utc_with_timezone() {
        let body = google_event_body(&fields());
        assert_eq!(body["summary"], "Rapat");
        // Waktu dinormalisasi ke UTC + timeZone eksplisit (wajib Google
        // untuk event berulang — lihat push_event_create).
        assert_eq!(body["start"]["dateTime"], "2026-12-28T03:00:00+00:00");
        assert_eq!(body["start"]["timeZone"], "UTC");
        assert_eq!(body["reminders"]["useDefault"], true);
        assert!(body.get("recurrence").is_none());
    }

    #[test]
    fn event_body_all_day_end_exclusive_and_recurrence() {
        let mut f = fields();
        f.all_day = true;
        f.start_at = "2026-12-28T00:00:00+07:00".into();
        f.end_at = Some("2026-12-28T23:59:00+07:00".into());
        f.rrule = Some("FREQ=WEEKLY;COUNT=3".into());
        f.alarms_minutes = vec![10, 1440];
        let body = google_event_body(&f);
        assert_eq!(body["start"]["date"], "2026-12-28");
        // End all-day Google bersifat eksklusif → +1 hari dari tanggal akhir.
        assert_eq!(body["end"]["date"], "2026-12-29");
        assert_eq!(body["recurrence"][0], "RRULE:FREQ=WEEKLY;COUNT=3");
        assert_eq!(body["reminders"]["useDefault"], false);
        assert_eq!(body["reminders"]["overrides"][1]["minutes"], 1440);
    }

    #[test]
    fn event_body_recurrence_prefix_kept() {
        let mut f = fields();
        f.rrule = Some("RRULE:FREQ=DAILY".into());
        let body = google_event_body(&f);
        assert_eq!(body["recurrence"][0], "RRULE:FREQ=DAILY");
    }
}
