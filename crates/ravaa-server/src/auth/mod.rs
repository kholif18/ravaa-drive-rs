//! Auth: user sesi (JWT cookie / Bearer), token API Android (`ravaa_` + SHA-256),
//! middleware guard, dan lockout login in-memory.

pub mod jwt;
pub mod queries;
pub mod routes;

#[cfg(test)]
mod password_compat;

use crate::db::{parse_dt, prisma_now};
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use axum::{
    extract::{Request, State},
    http::header,
    middleware::Next,
    response::Response,
};
use chrono::Utc;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::Row;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// User ter-autentikasi — bentuk identik `AuthUser` (lib/auth.ts) lama.
#[derive(Debug, Clone)]
pub struct AuthUser {
    pub id: String,
    pub email: String,
    pub full_name: Option<String>,
    pub avatar_path: Option<String>,
    pub role: String,
    pub storage_limit: i64,
    pub storage_used: i64,
}

// ── Lockout brute-force (5 gagal / 15 menit, seperti lib/rate-limit lama) ──
// State disimpan sebagai epoch detik (bukan Instant) supaya bisa
// dipersistensikan ke AppSettings dan dipulihkan setelah restart proses
// (load_lockouts/persist_lockouts di bawah).

struct Attempt {
    fails: u32,
    last_fail: u64,
    locked_until: Option<u64>,
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub struct LoginAttempts {
    inner: Mutex<HashMap<String, Attempt>>,
}

impl LoginAttempts {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(HashMap::new()),
        }
    }

    fn lock_map(&self) -> std::sync::MutexGuard<'_, HashMap<String, Attempt>> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Apakah email ini boleh mencoba login sekarang?
    pub fn allowed(&self, key: &str, window: Duration) -> bool {
        let now = now_unix();
        let mut map = self.lock_map();
        if let Some(a) = map.get_mut(key) {
            if let Some(until) = a.locked_until {
                if now < until {
                    return false;
                }
                // lock kedaluwarsa → reset hitungan
                a.locked_until = None;
                a.fails = 0;
            }
            if now.saturating_sub(a.last_fail) > window.as_secs() {
                a.fails = 0;
            }
        }
        true
    }

    pub fn record_failure(&self, key: &str, max: u32, window: Duration, lock: Duration) {
        let now = now_unix();
        let mut map = self.lock_map();
        // Kap map agar penyerang dengan banyak email tidak membesarkan memori.
        if map.len() > 10_000 {
            map.retain(|_, a| a.locked_until.map(|t| now < t).unwrap_or(false));
        }
        let e = map.entry(key.to_string()).or_insert(Attempt {
            fails: 0,
            last_fail: now,
            locked_until: None,
        });
        if now.saturating_sub(e.last_fail) > window.as_secs() {
            e.fails = 0;
            e.locked_until = None;
        }
        e.last_fail = now;
        e.fails += 1;
        if e.fails >= max {
            e.locked_until = Some(now + lock.as_secs());
            tracing::warn!(email = %key, "akun dikunci sementara karena gagal login berulang");
        }
    }

    pub fn reset(&self, key: &str) {
        self.lock_map().remove(key);
    }

    /// Snapshot seluruh state (key, fails, last_fail_unix, locked_until_unix).
    pub fn snapshot(&self) -> Vec<(String, u32, u64, Option<u64>)> {
        self.lock_map()
            .iter()
            .map(|(k, a)| (k.clone(), a.fails, a.last_fail, a.locked_until))
            .collect()
    }

    /// Pulihkan state dari snapshot (mis. setelah restart proses).
    pub fn restore(&self, entries: Vec<(String, u32, u64, Option<u64>)>) {
        let mut map = self.lock_map();
        map.clear();
        for (k, fails, last_fail, locked_until) in entries {
            map.insert(
                k,
                Attempt {
                    fails,
                    last_fail,
                    locked_until,
                },
            );
        }
    }
}

/// Kunci AppSettings tempat snapshot lockout disimpan (JSON array).
const LOCKOUT_SETTING_KEY: &str = "login_lockouts";

/// Simpan snapshot percobaan login ke AppSettings (dipanggil handler
/// login setelah record_failure/reset yang berarti).
pub async fn persist_lockouts(state: &AppState) -> ApiResult<()> {
    let snap = state.login_attempts.snapshot();
    let arr: Vec<Value> = snap
        .iter()
        .map(|(k, f, l, u)| json!({ "k": k, "f": f, "l": l, "u": u }))
        .collect();
    let raw = serde_json::to_string(&arr).unwrap_or_else(|_| "[]".to_string());
    crate::admin::set_setting(state, LOCKOUT_SETTING_KEY, &raw).await
}

/// Muat snapshot lockout dari AppSettings saat proses start. Entri yang
/// lock-nya sudah kedaluwarsa DAN kegagalan terakhirnya di luar jendela
/// dibuang agar tabel setting tidak menumpuk selamanya.
pub async fn load_lockouts(state: &AppState) -> ApiResult<()> {
    let raw = crate::admin::get_setting(state, LOCKOUT_SETTING_KEY).await;
    if raw.is_empty() {
        return Ok(());
    }
    let arr: Vec<Value> = serde_json::from_str(&raw).unwrap_or_default();
    let now = now_unix();
    let window = state.config.login_lockout_minutes as u64 * 60;
    let entries: Vec<(String, u32, u64, Option<u64>)> = arr
        .iter()
        .filter_map(|v| {
            let k = v.get("k")?.as_str()?.to_string();
            let f = v.get("f")?.as_u64()? as u32;
            let l = v.get("l")?.as_u64()?;
            let u = v.get("u").and_then(|x| x.as_u64());
            let still_locked = u.map(|until| now < until).unwrap_or(false);
            if still_locked || now.saturating_sub(l) <= window {
                Some((k, f, l, u))
            } else {
                None
            }
        })
        .collect();
    state.login_attempts.restore(entries);
    Ok(())
}

impl Default for LoginAttempts {
    fn default() -> Self {
        Self::new()
    }
}

// ── Resolusi token ────────────────────────────────────────────────────────

#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
const SELECT_USER: &str =
    "SELECT id, email, fullName, avatarPath, role, storageLimit, storageUsed \
     FROM User WHERE id = ? AND isActive = true";

#[cfg(feature = "postgres")]
const SELECT_USER: &str =
    "SELECT \"id\", \"email\", \"fullName\", \"avatarPath\", \"role\", \"storageLimit\", \"storageUsed\" \
     FROM \"User\" WHERE \"id\" = $1 AND \"isActive\" = true";

#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
fn user_from_row(row: &sqlx::sqlite::SqliteRow) -> AuthUser {
    AuthUser {
        id: row.get::<String, _>("id"),
        email: row.get::<String, _>("email"),
        full_name: row.get("fullName"),
        avatar_path: row.get("avatarPath"),
        role: row.get::<String, _>("role"),
        storage_limit: row.get::<i64, _>("storageLimit"),
        storage_used: row.get::<i64, _>("storageUsed"),
    }
}

#[cfg(feature = "postgres")]
fn user_from_row(row: &sqlx::postgres::PgRow) -> AuthUser {
    AuthUser {
        id: row.get::<String, _>("id"),
        email: row.get::<String, _>("email"),
        full_name: row.get("fullName"),
        avatar_path: row.get("avatarPath"),
        role: row.get::<String, _>("role"),
        storage_limit: row.get::<i64, _>("storageLimit"),
        storage_used: row.get::<i64, _>("storageUsed"),
    }
}

#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
async fn load_user(db: &sqlx::SqlitePool, id: &str) -> Option<AuthUser> {
    let row = sqlx::query(SELECT_USER)
        .bind(id)
        .fetch_optional(db)
        .await
        .ok()??;
    Some(user_from_row(&row))
}

#[cfg(feature = "postgres")]
async fn load_user(db: &sqlx::PgPool, id: &str) -> Option<AuthUser> {
    let row = sqlx::query(SELECT_USER)
        .bind(id)
        .fetch_optional(db)
        .await
        .ok()??;
    Some(user_from_row(&row))
}

/// Token API Android: hash SHA-256 (termasuk prefix `ravaa_`) → tabel ApiToken.
#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
async fn resolve_api_token(state: &AppState, token: &str) -> Option<AuthUser> {
    let hash = hex::encode(Sha256::digest(token.as_bytes()));
    let row = sqlx::query(queries::SELECT_API_TOKEN_BY_HASH)
        .bind(&hash)
        .fetch_optional(&state.db)
        .await
        .ok()??;

    if row.get::<Option<String>, _>("revokedAt").is_some() {
        return None;
    }
    if let Some(exp) = row.get::<Option<String>, _>("expiresAt") {
        match parse_dt(&exp) {
            Some(exp) if exp < Utc::now() => return None,
            None => return None,
            _ => {}
        }
    }

    // touch lastUsedAt — best effort (aman gagal, seperti .catch() di TS)
    let _ = sqlx::query(queries::UPDATE_API_TOKEN_LAST_USED_BY_HASH)
        .bind(prisma_now())
        .bind(&hash)
        .execute(&state.db)
        .await;

    Some(user_from_row(&row))
}

#[cfg(feature = "postgres")]
async fn resolve_api_token(state: &AppState, token: &str) -> Option<AuthUser> {
    let hash = hex::encode(Sha256::digest(token.as_bytes()));
    let row = sqlx::query(queries::SELECT_API_TOKEN_BY_HASH)
        .bind(&hash)
        .fetch_optional(&state.db)
        .await
        .ok()??;

    if row.get::<Option<String>, _>("revokedAt").is_some() {
        return None;
    }
    if let Some(exp) = row.get::<Option<String>, _>("expiresAt") {
        match parse_dt(&exp) {
            Some(exp) if exp < Utc::now() => return None,
            None => return None,
            _ => {}
        }
    }

    // touch lastUsedAt — best effort (aman gagal, seperti .catch() di TS)
    let _ = sqlx::query(queries::UPDATE_API_TOKEN_LAST_USED_BY_HASH)
        .bind(prisma_now())
        .bind(&hash)
        .execute(&state.db)
        .await;

    Some(user_from_row(&row))
}

/// Coba token apa pun: `ravaa_…` → ApiToken; selain itu → JWT sesi.
pub async fn resolve_token(state: &AppState, token: &str) -> Option<AuthUser> {
    if token.starts_with("ravaa_") {
        return resolve_api_token(state, token).await;
    }
    let claims = jwt::verify(&state.config.jwt_secret, token)?;
    load_user(&state.db, &claims.id).await
}

// ── Middleware ────────────────────────────────────────────────────────────

/// Ambil token dari cookie `token` dulu, lalu `Authorization: Bearer`
/// (mirror urutan `getServerAuth` di lib/auth.ts).
pub fn extract_token(req: &Request) -> Option<String> {
    extract_token_from_headers(req.headers())
}

/// Versi murni-header — dipakai rute bersyarat (token share ATAU sesi)
/// yang tidak melewati guard.
pub fn extract_token_from_headers(headers: &axum::http::HeaderMap) -> Option<String> {
    if let Some(cookie_header) = headers.get(header::COOKIE).and_then(|v| v.to_str().ok()) {
        for part in cookie_header.split(';') {
            if let Some(v) = part.trim().strip_prefix("token=") {
                if !v.is_empty() {
                    return Some(v.to_string());
                }
            }
        }
    }
    let auth = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())?;
    let t = auth.strip_prefix("Bearer ")?.trim();
    if t.is_empty() {
        None
    } else {
        Some(t.to_string())
    }
}

/// IP klien untuk rate-limit login per-IP: entri pertama
/// `x-forwarded-for`, lalu `x-real-ip`, selain itu `"direct"`.
/// Kepercayaan pada header forwarded mengikuti pola deployment yang
/// sudah ada (`cookie_secure` membaca `x-forwarded-proto`).
pub fn client_ip(headers: &axum::http::HeaderMap) -> String {
    if let Some(xff) = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()) {
        if let Some(first) = xff
            .split(',')
            .next()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
        {
            return first.to_string();
        }
    }
    if let Some(real) = headers.get("x-real-ip").and_then(|v| v.to_str().ok()) {
        let real = real.trim();
        if !real.is_empty() {
            return real.to_string();
        }
    }
    "direct".to_string()
}

/// Resolusi sesi dari header saja (tanpa guard) — `None` bila belum login.
pub async fn user_from_headers(
    state: &AppState,
    headers: &axum::http::HeaderMap,
) -> Option<AuthUser> {
    let token = extract_token_from_headers(headers)?;
    resolve_token(state, &token).await
}

/// Guard untuk semua rute terproteksi: 401 JSON `{success:false,error:"Unauthorized"}`
/// (sama seperti middleware.ts lama untuk path /api/*).
pub async fn require_auth(
    State(state): State<AppState>,
    mut req: Request,
    next: Next,
) -> Result<Response, ApiError> {
    let token = extract_token(&req).ok_or_else(|| ApiError::unauthorized("Unauthorized"))?;
    let user = resolve_token(&state, &token)
        .await
        .ok_or_else(|| ApiError::unauthorized("Unauthorized"))?;
    req.extensions_mut().insert(user);
    Ok(next.run(req).await)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_restore_preserves_lockout() {
        let window = Duration::from_secs(900);
        let attempts = LoginAttempts::new();
        for _ in 0..5 {
            attempts.record_failure("a@b.c", 5, window, window);
        }
        assert!(
            !attempts.allowed("a@b.c", window),
            "terkunci setelah 5 gagal"
        );

        // Simulasi restart: instance baru + snapshot lama.
        let restored = LoginAttempts::new();
        restored.restore(attempts.snapshot());
        assert!(
            !restored.allowed("a@b.c", window),
            "lockout bertahan setelah restore"
        );
        assert!(restored.allowed("lain@b.c", window));

        restored.reset("a@b.c");
        assert!(restored.allowed("a@b.c", window));
    }
}
