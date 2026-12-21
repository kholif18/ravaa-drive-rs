//! `GET /api/files/recent` — mirror `app/api/files/recent/route.ts`.
//!
//! Quirk yang dipertahankan:
//! - `limit = Math.min(Math.max(Number(param) || 50, 1), 200)` — parse ala
//!   `Number()` JS (bukan `parseInt`): spasi diabaikan, `0x10` → 16,
//!   `1e3` → 1000, `""`/`0`/`abc` → falsy → **50**, negatif → 1;
//! - pecahan (`10.5`) lolos clamp — engine SQLite memotong ke integer
//!   (asumsi: Prisma `take` float diteruskan apa adanya);
//! - urut `updatedAt DESC`, hanya file aktif milik sesi;
//! - error → 500 `"Internal server error"` (bukan `"Kesalahan server"`).

use axum::extract::{Extension, Query, State};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::files::serialize::file_json;
use crate::state::AppState;

#[derive(Debug, Default, Deserialize)]
pub struct RecentQuery {
    pub limit: Option<String>,
}

/// `Number(s)` JS untuk kasus string param query → `Some(n)` / `None` (NaN).
/// Cakupan: string yang dihasilkan `searchParams.get` (sudah di-trim URL
/// decoder, tapi `Number` tetap mengabaikan whitespace di ujung).
fn parse_js_number(s: &str) -> Option<f64> {
    let t = s.trim();
    if t.is_empty() {
        return Some(0.0); // Number("") === 0
    }
    // Infinites
    if t.eq_ignore_ascii_case("infinity") || t.eq_ignore_ascii_case("+infinity") {
        return Some(f64::INFINITY);
    }
    if t.eq_ignore_ascii_case("-infinity") {
        return Some(f64::NEG_INFINITY);
    }
    // Hex/bin/oct — `Number("0x10") === 16` (prefix wajib + ≥1 digit).
    let (sign, rest) = match t.strip_prefix('+') {
        Some(r) => (1.0, r),
        None => match t.strip_prefix('-') {
            Some(r) => (-1.0, r),
            None => (1.0, t),
        },
    };
    if let Some(h) = rest.strip_prefix("0x").or_else(|| rest.strip_prefix("0X")) {
        let digits: String = h.chars().take_while(|c| c.is_ascii_hexdigit()).collect();
        if digits.is_empty()
            || h[digits.len()..]
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphanumeric())
        {
            return None; // Number("0x") === NaN
        }
        return Some(sign * u64::from_str_radix(&digits, 16).ok()? as f64);
    }
    if let Some(b) = rest.strip_prefix("0b").or_else(|| rest.strip_prefix("0B")) {
        let digits: String = b.chars().take_while(|c| *c == '0' || *c == '1').collect();
        if digits.is_empty()
            || b[digits.len()..]
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphanumeric())
        {
            return None;
        }
        return Some(sign * u64::from_str_radix(&digits, 2).ok()? as f64);
    }
    if let Some(o) = rest.strip_prefix("0o").or_else(|| rest.strip_prefix("0O")) {
        let digits: String = o.chars().take_while(|c| ('0'..='7').contains(c)).collect();
        if digits.is_empty()
            || o[digits.len()..]
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphanumeric())
        {
            return None;
        }
        return Some(sign * u64::from_str_radix(&digits, 8).ok()? as f64);
    }
    // Desimal / eksponen — `str::parse` Rust menerima bentuk yang sama
    // dengan `Number()` untuk kasus umum (`10`, `10.5`, `1e3`, `.5`, `1.`).
    rest.parse::<f64>().ok().map(|v| sign * v)
}

#[utoipa::path(
    get,
    path = "/api/files/recent",
    tag = "files",
    security(("ravaa_session" = [])),
    responses(
        (status = 200, description = "Berhasil", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
    )
)]
pub async fn recent(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Query(q): Query<RecentQuery>,
) -> ApiResult<Json<Value>> {
    // `Math.min(Math.max(Number(p) || 50, 1), 200)`.
    let limit = match q.limit {
        None => 50.0,
        Some(raw) => match parse_js_number(&raw) {
            None => 50.0,      // NaN → falsy → 50
            Some(0.0) => 50.0, // 0 (dan -0) → falsy → 50
            Some(n) => n.clamp(1.0, 200.0),
        },
    };
    // Asumsi engine: float di-truncate ke integer saat LIMIT.
    let limit = limit as i64;

    let rows = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT * FROM \"File\" \
             WHERE \"ownerId\" = $1 AND \"isTrashed\" = false \
             ORDER BY \"updatedAt\" DESC \
             LIMIT $2"
    } else {
        "SELECT * FROM File \
             WHERE ownerId = ? AND isTrashed = 0 \
             ORDER BY updatedAt DESC \
             LIMIT ?"
    })
    .bind(&user.id)
    .bind(limit)
    .fetch_all(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "recent files");
        ApiError::internal_leaky("Internal server error")
    })?;

    let mut files: Vec<Value> = rows.iter().map(file_json).collect();
    crate::files::routes::share::attach_share_marks(&state, &user.id, &mut files, &mut Vec::new())
        .await?;
    Ok(Json(json!({ "success": true, "data": { "files": files } })))
}
