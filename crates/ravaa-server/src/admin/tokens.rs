//! `app/api/admin/tokens/route.ts` + `tokens/[id]/route.ts`.
//!
//! Quirk:
//! - gate 403 `"Forbidden"`; try/catch → 500 `"Internal server error"`;
//! - GET: `orderBy createdAt DESC` + include `user {email, fullName}`;
//!   `tokenHash` **tidak pernah muncul** (spread + `undefined` → kunci
//!   terbuang — di sini tak dipilih sejak awal);
//! - POST: `!name || !userId` → 400 `"name and userId required"`; user
//!   tak ada → **404** `"User not found"`; raw = `ravaa_` + base64url 32
//!   byte; `prefix = raw.slice(0, 12)`; `name String(...).slice(0, 100)`
//!   (UTF-16); `scopes truthy ? String(scopes) : "drive,notes,tasks,photos"`;
//!   `expiresAt truthy ? new Date(expiresAt) : null` (invalid → 500);
//!   respons `{token, apiToken}` — `apiToken` TANPA `user` (create tanpa
//!   include) dan tanpa `tokenHash`;
//! - DELETE: 0 baris → 404 `"Not found"`; sukses `{success:true}` (hanya
//!   `revokedAt` — kolom lain tak disentuh).

use axum::extract::{Extension, Path, State};
use axum::Json;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::Row;

use crate::admin::require_forbidden;
use crate::auth::AuthUser;
use crate::db;
use crate::error::{ApiError, ApiResult};
use crate::files::serialize::dt_to_iso;
#[cfg(feature = "postgres")]
use crate::files::serialize::pg_dt_str;
use crate::js::{js_string, js_truthy, slice_utf16};
use crate::state::AppState;
use crate::util::new_id;

/// `GET /api/admin/tokens`.
#[utoipa::path(
    get,
    path = "/api/admin/tokens",
    tag = "admin",
    security(("ravaa_session" = [])),
    responses(
        (status = 200, description = "Berhasil", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
        (status = 403, description = "Ditolak: bukan pemilik/admin", body = Value),
    )
)]
pub async fn list(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> ApiResult<Json<Value>> {
    require_forbidden(&user)?;
    let rows = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT t.\"id\", t.\"userId\", t.\"name\", t.\"prefix\", t.\"scopes\", t.\"lastUsedAt\", \
                t.\"expiresAt\", t.\"createdAt\", t.\"revokedAt\", u.\"email\" AS u_email, \
                u.\"fullName\" AS \"u_fullName\" \
         FROM \"ApiToken\" t JOIN \"User\" u ON u.\"id\" = t.\"userId\" \
         ORDER BY t.\"createdAt\" DESC"
    } else {
        "SELECT t.id, t.userId, t.name, t.prefix, t.scopes, t.lastUsedAt, \
                t.expiresAt, t.createdAt, t.revokedAt, u.email AS u_email, \
                u.fullName AS u_fullName \
         FROM ApiToken t JOIN User u ON u.id = t.userId \
         ORDER BY t.createdAt DESC"
    })
    .fetch_all(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "admin list tokens");
        ApiError::internal_leaky("Internal server error")
    })?;

    let tokens: Vec<Value> = rows.iter().map(token_json).collect();
    Ok(Json(
        json!({ "success": true, "data": { "tokens": tokens } }),
    ))
}

/// `POST /api/admin/tokens`.
#[utoipa::path(
    post,
    path = "/api/admin/tokens",
    tag = "admin",
    security(("ravaa_session" = [])),
    request_body = Value,
    responses(
        (status = 200, description = "Berhasil", body = Value),
        (status = 400, description = "Permintaan tidak valid", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
        (status = 403, description = "Ditolak: bukan pemilik/admin", body = Value),
    )
)]
pub async fn create(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    body: axum::body::Bytes,
) -> ApiResult<Json<Value>> {
    require_forbidden(&user)?;

    let body: Value = serde_json::from_slice(&body).map_err(|e| {
        tracing::error!(error = %e, "admin create token: body");
        ApiError::internal_leaky("Internal server error")
    })?;

    let name = body.get("name").cloned().unwrap_or(Value::Null);
    let user_id = body.get("userId").cloned().unwrap_or(Value::Null);
    if !js_truthy(&name) || !js_truthy(&user_id) {
        return Err(ApiError::bad_request("name and userId required"));
    }
    let user_id = user_id
        .as_str()
        .ok_or_else(|| ApiError::internal_leaky("Internal server error"))?
        .to_string();

    let target = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"id\" FROM \"User\" WHERE \"id\" = $1"
    } else {
        "SELECT id FROM User WHERE id = ?"
    })
    .bind(&user_id)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "admin create token: user");
        ApiError::internal_leaky("Internal server error")
    })?;
    if target.is_none() {
        return Err(ApiError::not_found("User not found"));
    }

    // `ravaa_` + base64url(32 byte) — URL-safe, tanpa padding.
    let mut raw_bytes = [0u8; 32];
    rand::RngCore::fill_bytes(&mut rand::rng(), &mut raw_bytes);
    let raw = format!("ravaa_{}", base64url(&raw_bytes));
    let token_hash = hex::encode(Sha256::digest(raw.as_bytes()));
    let prefix = slice_utf16(&raw, 12);

    // `String(name).slice(0, 100)` — koersi JS lalu potong UTF-16.
    let name_str = slice_utf16(&js_string(&name), 100);
    let scopes = match body.get("scopes") {
        Some(v) if js_truthy(v) => js_string(v),
        _ => "drive,notes,tasks,photos".to_string(),
    };
    // `expiresAt ? new Date(expiresAt) : null`
    let expires_at = match body.get("expiresAt") {
        Some(v) if js_truthy(v) => Some(parse_js_date(v)?),
        _ => None,
    };

    let id = new_id();
    let now = db::prisma_now();
    sqlx::query(if cfg!(feature = "postgres") {
        "INSERT INTO \"ApiToken\" (\"id\", \"userId\", \"name\", \"tokenHash\", \"prefix\", \"scopes\", \"lastUsedAt\", \"expiresAt\", \"createdAt\", \"revokedAt\") \
         VALUES ($1, $2, $3, $4, $5, $6, NULL, $7::timestamptz, $8::timestamptz, NULL)"
    } else {
        "INSERT INTO ApiToken (id, userId, name, tokenHash, prefix, scopes, lastUsedAt, expiresAt, createdAt, revokedAt) \
         VALUES (?, ?, ?, ?, ?, ?, NULL, ?, ?, NULL)"
    })
    .bind(&id)
    .bind(&user_id)
    .bind(&name_str)
    .bind(&token_hash)
    .bind(&prefix)
    .bind(&scopes)
    .bind(&expires_at)
    .bind(&now)
    .execute(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "admin create token: insert");
        ApiError::internal_leaky("Internal server error")
    })?;

    let api_token = json!({
        "id": id,
        "userId": user_id,
        "name": name_str,
        "prefix": prefix,
        "scopes": scopes,
        "lastUsedAt": Value::Null,
        "expiresAt": expires_at.as_deref().map_or(Value::Null, |v| json!(dt_to_iso(v))),
        "createdAt": dt_to_iso(&now),
        "revokedAt": Value::Null,
    });
    Ok(Json(json!({
        "success": true,
        "data": { "token": raw, "apiToken": api_token }
    })))
}

/// `DELETE /api/admin/tokens/{id}`.
#[utoipa::path(
    delete,
    path = "/api/admin/tokens/{id}",
    tag = "admin",
    security(("ravaa_session" = [])),
    responses(
        (status = 200, description = "Berhasil", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
        (status = 403, description = "Ditolak: bukan pemilik/admin", body = Value),
        (status = 404, description = "Tidak ditemukan", body = Value),
    )
)]
pub async fn revoke(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    require_forbidden(&user)?;
    let res = sqlx::query(if cfg!(feature = "postgres") {
        "UPDATE \"ApiToken\" SET \"revokedAt\" = $1::timestamptz WHERE \"id\" = $2"
    } else {
        "UPDATE ApiToken SET revokedAt = ? WHERE id = ?"
    })
    .bind(db::prisma_now())
    .bind(&id)
    .execute(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "admin revoke token");
        ApiError::internal_leaky("Internal server error")
    })?;
    if res.rows_affected() == 0 {
        return Err(ApiError::not_found("Not found"));
    }
    Ok(Json(json!({ "success": true })))
}

// ── helper ──────────────────────────────────────────────────────────────

/// Token columns: 0=id, 1=userId, 2=name, 3=prefix, 4=scopes, 5=lastUsedAt, 6=expiresAt, 7=createdAt, 8=revokedAt, 9=email, 10=fullName
#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
fn token_json(r: &sqlx::sqlite::SqliteRow) -> Value {
    let last: Option<String> = r.get("lastUsedAt");
    let expires: Option<String> = r.get("expiresAt");
    let created: String = r.get("createdAt");
    let revoked: Option<String> = r.get("revokedAt");
    json!({
        "id": r.get::<String, _>("id"),
        "userId": r.get::<String, _>("userId"),
        "name": r.get::<String, _>("name"),
        "prefix": r.get::<String, _>("prefix"),
        "scopes": r.get::<String, _>("scopes"),
        "lastUsedAt": last.as_deref().map_or(Value::Null, |v| json!(dt_to_iso(v))),
        "expiresAt": expires.as_deref().map_or(Value::Null, |v| json!(dt_to_iso(v))),
        "createdAt": dt_to_iso(&created),
        "revokedAt": revoked.as_deref().map_or(Value::Null, |v| json!(dt_to_iso(v))),
        "user": {
            "email": r.get::<String, _>("u_email"),
            "fullName": r.get::<Option<String>, _>("u_fullName"),
        },
    })
}

#[cfg(feature = "postgres")]
fn token_json(r: &sqlx::postgres::PgRow) -> Value {
    // Kolom `*At` = TIMESTAMPTZ → decode `DateTime<Utc>`, bukan String.
    let last: Option<chrono::DateTime<chrono::Utc>> = r.get("lastUsedAt");
    let expires: Option<chrono::DateTime<chrono::Utc>> = r.get("expiresAt");
    let created: chrono::DateTime<chrono::Utc> = r.get("createdAt");
    let revoked: Option<chrono::DateTime<chrono::Utc>> = r.get("revokedAt");
    json!({
        "id": r.get::<String, _>("id"),
        "userId": r.get::<String, _>("userId"),
        "name": r.get::<String, _>("name"),
        "prefix": r.get::<String, _>("prefix"),
        "scopes": r.get::<String, _>("scopes"),
        "lastUsedAt": last.map_or(Value::Null, |d| json!(pg_dt_str(d))),
        "expiresAt": expires.map_or(Value::Null, |d| json!(pg_dt_str(d))),
        "createdAt": pg_dt_str(created),
        "revokedAt": revoked.map_or(Value::Null, |d| json!(pg_dt_str(d))),
        "user": {
            "email": r.get::<String, _>("u_email"),
            "fullName": r.get::<Option<String>, _>("u_fullName"),
        },
    })
}

/// base64url tanpa padding (ala Node `toString("base64url")`).
fn base64url(bytes: &[u8]) -> String {
    const ALPH: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(ALPH[(n >> 18) as usize & 63] as char);
        out.push(ALPH[(n >> 12) as usize & 63] as char);
        if chunk.len() > 1 {
            out.push(ALPH[(n >> 6) as usize & 63] as char);
        }
        if chunk.len() > 2 {
            out.push(ALPH[n as usize & 63] as char);
        }
    }
    out
}

/// `new Date(x)` untuk `expiresAt` — number → epoch ms; string → ISO.
/// Gagal parse = Invalid Date → Prisma error → 500 (dipetakan di bawah).
fn parse_js_date(v: &Value) -> ApiResult<String> {
    let ms: Option<i64> = match v {
        Value::Number(n) => n.as_i64().or_else(|| {
            let f = n.as_f64()?;
            Some(f as i64) // new Date(1.5) → time value 1.5ms → Prisma ms
        }),
        Value::String(s) => parse_js_date_str(s),
        _ => None,
    };
    match ms {
        Some(ms) => Ok(crate::db::prisma_from_millis(ms)),
        None => Err(ApiError::internal_leaky("Internal server error")),
    }
}

/// Format tanggal yang diterima `new Date(string)` untuk kasar FE:
/// RFC3339/ISO8601. Gagal → None (Invalid Date → 500).
fn parse_js_date_str(s: &str) -> Option<i64> {
    use chrono::DateTime;
    if let Ok(d) = DateTime::parse_from_rfc3339(s) {
        return Some(d.timestamp_millis());
    }
    // "YYYY-MM-DD" (tanpa waktu) — `new Date("2026-01-01")` = UTC midnight.
    if let Ok(d) = chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d") {
        return Some(d.and_hms_opt(0, 0, 0)?.and_utc().timestamp_millis());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::base64url;

    #[test]
    fn base64url_chunk_lengths() {
        assert_eq!(base64url(&[]), "");
        assert_eq!(base64url(&[0xFF]), "_w", "1 byte → 2 char tanpa padding");
        assert_eq!(base64url(&[0xFF, 0xFF]), "__8", "2 byte → 3 char");
        assert_eq!(base64url(&[0, 0, 0]), "AAAA", "3 byte → 4 char");
        assert_eq!(base64url(b"hello"), "aGVsbG8", "vektor umum base64url");
    }
}
