//! Rute `/api/user/*` — mirror `app/api/user/*` (Fase 2).

use axum::{
    extract::{Extension, Query, State},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::Row;

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::files::serialize::dt_to_iso;
use crate::state::AppState;

/// `GET /api/user/plugins` — mirror `app/api/user/plugins/route.ts`.
///
/// Quirk yang dipertahankan:
/// - admin → daftar tetap `["notes","tasks","office","photos"]` (urutan persis,
///   tanpa query DB);
/// - user → `UserPlugin` dengan `enabled = 1` saja, urutan insert (tanpa
///   `orderBy` → rowid);
/// - tanpa sesi → 401 guard; error → 500 `"Internal server error"` (catch lama).
pub async fn plugins(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> ApiResult<Json<Value>> {
    if user.role == "admin" {
        return Ok(Json(json!({
            "success": true,
            "data": { "plugins": ["notes", "tasks", "office", "photos"] }
        })));
    }

    let rows = sqlx::query("SELECT pluginId FROM UserPlugin WHERE userId = ? AND enabled = 1")
        .bind(&user.id)
        .fetch_all(&state.db)
        .await
        .map_err(|e| {
            tracing::error!(error = %e, "user plugins");
            ApiError::internal_leaky("Internal server error")
        })?;

    let plugins: Vec<String> = rows
        .iter()
        .map(|r| r.get::<String, _>("pluginId"))
        .collect();

    Ok(Json(
        json!({ "success": true, "data": { "plugins": plugins } }),
    ))
}

// ── Token API (daftar / cabut) ──────────────────────────────────────────

#[derive(Debug, Default, Deserialize)]
pub struct IdQuery {
    id: Option<String>,
}

/// `GET /api/user/tokens` — mirror `app/api/user/tokens/route.ts`.
///
/// Quirk: `revokedAt IS NULL`, `ORDER BY lastUsedAt DESC` (SQLite — NULL
/// terakhir, sama dengan Prisma di SQLite), select 7 kolom (BigInt sudah
/// string-free — tidak ada), error → 500 `"Internal server error"`.
pub async fn tokens_list(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> ApiResult<Json<Value>> {
    let rows = sqlx::query(
        "SELECT id, name, prefix, scopes, lastUsedAt, createdAt, expiresAt \
         FROM ApiToken WHERE userId = ? AND revokedAt IS NULL \
         ORDER BY lastUsedAt DESC",
    )
    .bind(&user.id)
    .fetch_all(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "list tokens");
        ApiError::internal_leaky("Internal server error")
    })?;

    let mut tokens = Vec::with_capacity(rows.len());
    for r in &rows {
        let last: Option<String> = r.get("lastUsedAt");
        let created: String = r.get("createdAt");
        let expires: Option<String> = r.get("expiresAt");
        tokens.push(json!({
            "id": r.get::<String, _>("id"),
            "name": r.get::<String, _>("name"),
            "prefix": r.get::<String, _>("prefix"),
            "scopes": r.get::<String, _>("scopes"),
            "lastUsedAt": last.map_or(Value::Null, |v| json!(dt_to_iso(&v))),
            "createdAt": dt_to_iso(&created),
            "expiresAt": expires.map_or(Value::Null, |v| json!(dt_to_iso(&v))),
        }));
    }
    Ok(Json(
        json!({ "success": true, "data": { "tokens": tokens } }),
    ))
}

/// `DELETE /api/user/tokens?id=` — cabut token milik sesi sendiri.
pub async fn tokens_revoke(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Query(q): Query<IdQuery>,
) -> ApiResult<Json<Value>> {
    // JS: `if (!id)` — hilang ATAU string kosong → 400.
    let Some(id) = q.id.filter(|s| !s.is_empty()) else {
        return Err(ApiError::bad_request("id required"));
    };
    let owner: Option<String> = sqlx::query("SELECT userId FROM ApiToken WHERE id = ?")
        .bind(&id)
        .fetch_optional(&state.db)
        .await
        .map_err(|e| {
            tracing::error!(error = %e, "revoke token");
            ApiError::internal_leaky("Internal server error")
        })?
        .and_then(|r| r.get::<Option<String>, _>("userId"));
    match owner {
        None => return Err(ApiError::not_found("Not found")),
        Some(o) if o != user.id => return Err(ApiError::not_found("Not found")),
        _ => {}
    }
    let res = sqlx::query("UPDATE ApiToken SET revokedAt = ? WHERE id = ?")
        .bind(crate::db::prisma_now())
        .bind(&id)
        .execute(&state.db)
        .await
        .map_err(|e| {
            tracing::error!(error = %e, "revoke token update");
            ApiError::internal_leaky("Internal server error")
        })?;
    if res.rows_affected() == 0 {
        return Err(ApiError::not_found("Not found")); // P2025
    }
    Ok(Json(json!({ "success": true })))
}
