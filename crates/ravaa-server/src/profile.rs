//! Rute `/api/profile` dan `/api/profile/avatar` — mirror
//! `app/api/profile/route.ts` + `app/api/profile/avatar/route.ts`.
//!
//! Quirk yang dipertahankan:
//! - GET → select 9 kolom (urutan schema), `storageLimit`/`storageUsed`
//!   BigInt → string (mirror `sanitizeBigInt`), `createdAt` ISO via
//!   `dt_to_iso`; user hilang → 404 `"Not found"`, error → 500
//!   `"Internal server error"`;
//! - PATCH urutan: alur password dulu **bila salah satu key ada**
//!   (`!== undefined` → key `null` pun ikut alur), `"Current and new
//!   password required"`, panjang `newPassword.length` = unit UTF-16,
//!   bcrypt cost 12 (selaras `hashPassword` lama), verify gagal → `"Current password is incorrect"`,
//!   lalu alur `fullName` (`fullName?.trim() || null`; value bukan
//!   string → JS `.trim()` TypeError → 500), tanpa field →
//!   `"No fields to update"`; respons PATCH hanya select 6 kolom
//!   (tanpa `isActive`/`createdAt`);
//! - avatar dir = `<cwd>/data/avatars` (relatif, ikut `process.cwd()`
//!   lama), nama `<userId>.<ext>` dengan `ext = nama.split(".").pop() ||
//!   "png"` (nama tanpa titik → ext = seluruh nama);
//! - GET avatar: `?u=` kosong → sesi sendiri, `avatarPath` null →
//!   404 `"No avatar"`, file hilang → 404 `"Not found"`, mime
//!   png/webp/jpeg, `Cache-Control: public, max-age=86400`;
//! - DELETE: hapus file (error ditelan) lalu `avatarPath = null` →
//!   `{ success: true }` tanpa `data`.

use std::path::PathBuf;

use axum::extract::{Extension, Json, Multipart, Query, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::Response;
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::Row;

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::files::serialize::dt_to_iso;
use crate::state::AppState;

/// `path.join(process.cwd(), "data", "avatars")` — relatif cwd proses.
fn avatar_dir() -> PathBuf {
    PathBuf::from("data").join("avatars")
}

/// Select respons PATCH (6 kolom — tanpa `isActive`/`createdAt`).
async fn patch_user_json(state: &AppState, id: &str) -> ApiResult<Json<Value>> {
    let row = sqlx::query(
        "SELECT id, email, fullName, avatarPath, role, storageLimit, storageUsed \
         FROM User WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "profile patch");
        ApiError::internal_leaky("Internal server error")
    })?
    .ok_or_else(|| ApiError::not_found("Not found"))?;
    Ok(Json(json!({ "success": true, "data": user_json6(&row) })))
}

fn user_json6(row: &sqlx::sqlite::SqliteRow) -> Value {
    json!({
        "id": row.get::<String, _>("id"),
        "email": row.get::<String, _>("email"),
        "fullName": row.get::<Option<String>, _>("fullName"),
        "avatarPath": row.get::<Option<String>, _>("avatarPath"),
        "role": row.get::<String, _>("role"),
        "storageLimit": row.get::<i64, _>("storageLimit").to_string(),
        "storageUsed": row.get::<i64, _>("storageUsed").to_string(),
    })
}

/// `GET /api/profile`.
pub async fn get(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> ApiResult<Json<Value>> {
    let row = sqlx::query(
        "SELECT id, email, fullName, avatarPath, role, storageLimit, storageUsed, \
                isActive, createdAt \
         FROM User WHERE id = ?",
    )
    .bind(&user.id)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "get profile");
        ApiError::internal_leaky("Internal server error")
    })?;
    let Some(row) = row else {
        return Err(ApiError::not_found("Not found"));
    };
    Ok(Json(json!({
        "success": true,
        "data": {
            "id": row.get::<String, _>("id"),
            "email": row.get::<String, _>("email"),
            "fullName": row.get::<Option<String>, _>("fullName"),
            "avatarPath": row.get::<Option<String>, _>("avatarPath"),
            "role": row.get::<String, _>("role"),
            // BigInt → string (mirror sanitizeBigInt)
            "storageLimit": row.get::<i64, _>("storageLimit").to_string(),
            "storageUsed": row.get::<i64, _>("storageUsed").to_string(),
            "isActive": row.get::<bool, _>("isActive"),
            "createdAt": dt_to_iso(&row.get::<String, _>("createdAt")),
        }
    })))
}

/// `PATCH /api/profile` — ganti password lalu fullName (urutan identik).
pub async fn patch(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Json(body): Json<Value>,
) -> ApiResult<Json<Value>> {
    // `currentPassword !== undefined || newPassword !== undefined` —
    // JSON tak punya `undefined`; key hilang = undefined, key null = null
    // (null tetap memicu alur password → `"Current and new password required"`).
    let has_pw = body.get("currentPassword").is_some() || body.get("newPassword").is_some();
    if has_pw {
        let cp = body.get("currentPassword").and_then(Value::as_str);
        let np = body.get("newPassword").and_then(Value::as_str);
        let (Some(cp), Some(np)) = (cp, np) else {
            return Err(ApiError::bad_request("Current and new password required"));
        };
        // JS `newPassword.length` — unit UTF-16.
        if np.encode_utf16().count() < 6 {
            return Err(ApiError::bad_request(
                "Password must be at least 6 characters",
            ));
        }
        let row = sqlx::query("SELECT password FROM User WHERE id = ?")
            .bind(&user.id)
            .fetch_optional(&state.db)
            .await
            .map_err(|e| {
                tracing::error!(error = %e, "profile password");
                ApiError::internal_leaky("Internal server error")
            })?;
        let Some(row) = row else {
            return Err(ApiError::not_found("Not found"));
        };
        let hash: String = row.get("password");
        if !bcrypt::verify(cp, &hash).unwrap_or(false) {
            return Err(ApiError::bad_request("Current password is incorrect"));
        }
        let new_hash = bcrypt::hash(np, 12).map_err(|e| {
            tracing::error!(error = %e, "bcrypt hash");
            ApiError::internal_leaky("Internal server error")
        })?;
        let res = sqlx::query("UPDATE User SET password = ? WHERE id = ?")
            .bind(&new_hash)
            .bind(&user.id)
            .execute(&state.db)
            .await
            .map_err(|e| {
                tracing::error!(error = %e, "profile password update");
                ApiError::internal_leaky("Internal server error")
            })?;
        if res.rows_affected() == 0 {
            return Err(ApiError::not_found("Not found")); // P2025
        }
        return patch_user_json(&state, &user.id).await;
    }

    if let Some(v) = body.get("fullName") {
        // `fullName?.trim() || null`; value bukan string → JS `.trim()`
        // TypeError → catch → 500.
        let full: Option<String> = match v {
            Value::Null => None,
            Value::String(s) => {
                let t = s.trim();
                if t.is_empty() {
                    None
                } else {
                    Some(t.to_string())
                }
            }
            _ => return Err(ApiError::internal_leaky("Internal server error")),
        };
        let res = sqlx::query("UPDATE User SET fullName = ? WHERE id = ?")
            .bind(&full)
            .bind(&user.id)
            .execute(&state.db)
            .await
            .map_err(|e| {
                tracing::error!(error = %e, "profile fullName");
                ApiError::internal_leaky("Internal server error")
            })?;
        if res.rows_affected() == 0 {
            return Err(ApiError::not_found("Not found")); // P2025
        }
        return patch_user_json(&state, &user.id).await;
    }

    Err(ApiError::bad_request("No fields to update"))
}

// ── Avatar ──────────────────────────────────────────────────────────────

/// `POST /api/profile/avatar` — multipart field `file`.
pub async fn avatar_post(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    mut multipart: Multipart,
) -> ApiResult<Json<Value>> {
    // `form.get("file")` — field pertama bernama "file".
    let mut picked: Option<(String, String, Vec<u8>)> = None;
    while let Some(field) = multipart.next_field().await.map_err(|e| {
        tracing::error!(error = %e, "avatar form");
        ApiError::internal_leaky("Internal server error")
    })? {
        if field.name() == Some("file") {
            let name = field.file_name().unwrap_or_default().to_string();
            let mime = field.content_type().unwrap_or_default().to_string();
            let bytes = field.bytes().await.map_err(|e| {
                tracing::error!(error = %e, "avatar bytes");
                ApiError::internal_leaky("Internal server error")
            })?;
            picked = Some((name, mime, bytes.to_vec()));
            break;
        }
    }
    let Some((name, mime, bytes)) = picked else {
        return Err(ApiError::bad_request("No file"));
    };
    if !mime.starts_with("image/") {
        return Err(ApiError::bad_request("Only images allowed"));
    }
    if bytes.len() > 2 * 1024 * 1024 {
        return Err(ApiError::bad_request("Max 2MB"));
    }

    // `file.name.split(".").pop() || "png"`.
    let ext = {
        let last = name.split('.').next_back().unwrap_or("");
        if last.is_empty() {
            "png"
        } else {
            last
        }
    };
    let dir = avatar_dir();
    std::fs::create_dir_all(&dir).map_err(|e| {
        tracing::error!(error = %e, "avatar dir");
        ApiError::internal_leaky("Internal server error")
    })?;
    let filename = format!("{}.{}", user.id, ext);
    std::fs::write(dir.join(&filename), &bytes).map_err(|e| {
        tracing::error!(error = %e, "avatar write");
        ApiError::internal_leaky("Internal server error")
    })?;
    let avatar_path = format!("/api/profile/avatar?u={}", user.id);
    let res = sqlx::query("UPDATE User SET avatarPath = ? WHERE id = ?")
        .bind(&avatar_path)
        .bind(&user.id)
        .execute(&state.db)
        .await
        .map_err(|e| {
            tracing::error!(error = %e, "avatar update");
            ApiError::internal_leaky("Internal server error")
        })?;
    if res.rows_affected() == 0 {
        return Err(ApiError::not_found("Not found")); // P2025
    }
    Ok(Json(
        json!({ "success": true, "data": { "avatarPath": avatar_path } }),
    ))
}

#[derive(Debug, Default, Deserialize)]
pub struct AvatarQuery {
    u: Option<String>,
}

/// `GET /api/profile/avatar?u=` — stream bytes avatar.
pub async fn avatar_get(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Query(q): Query<AvatarQuery>,
) -> ApiResult<Response> {
    // `searchParams.get("u") || user.id` — `?u=` kosong → sesi sendiri.
    let uid = match q.u {
        Some(s) if !s.is_empty() => s,
        _ => user.id.clone(),
    };
    let avatar_path: Option<String> = sqlx::query("SELECT avatarPath FROM User WHERE id = ?")
        .bind(&uid)
        .fetch_optional(&state.db)
        .await
        .map_err(|e| {
            tracing::error!(error = %e, "avatar get");
            ApiError::internal_leaky("Internal server error")
        })?
        .and_then(|r| r.get::<Option<String>, _>("avatarPath"));
    if avatar_path.is_none() {
        return Err(ApiError::not_found("No avatar"));
    }

    // `readdir(...).catch(() => [])` lalu `find(f => f.startsWith(uid + "."))`.
    let mut match_name: Option<String> = None;
    if let Ok(entries) = std::fs::read_dir(avatar_dir()) {
        for e in entries.flatten() {
            let fname = e.file_name().to_string_lossy().to_string();
            if fname.starts_with(&format!("{uid}.")) {
                match_name = Some(fname);
                break;
            }
        }
    }
    let Some(fname) = match_name else {
        return Err(ApiError::not_found("Not found"));
    };
    let full: PathBuf = avatar_dir().join(&fname);
    let bytes = std::fs::read(&full).map_err(|e| {
        tracing::error!(path = %full.display(), "avatar read: {e}");
        ApiError::internal_leaky("Internal server error")
    })?;

    // `ext = match.split(".").pop() || "png"` → mime.
    let ext = fname.split('.').next_back().unwrap_or("");
    let ext = if ext.is_empty() { "png" } else { ext };
    let mime = match ext {
        "png" => "image/png",
        "webp" => "image/webp",
        _ => "image/jpeg",
    };

    let mut res = Response::new(axum::body::Body::from(bytes));
    *res.status_mut() = StatusCode::OK;
    res.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_str(mime).expect("mime literal"),
    );
    res.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=86400"),
    );
    Ok(res)
}

/// `DELETE /api/profile/avatar` — hapus file (error ditelan) + null-kan kolom.
pub async fn avatar_delete(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> ApiResult<Json<Value>> {
    // try/catch {} lama — kegagalan hapus file ditelan.
    if let Ok(entries) = std::fs::read_dir(avatar_dir()) {
        for e in entries.flatten() {
            let fname = e.file_name().to_string_lossy().to_string();
            if fname.starts_with(&format!("{}.", user.id)) {
                let _ = std::fs::remove_file(avatar_dir().join(&fname));
                break;
            }
        }
    }
    let res = sqlx::query("UPDATE User SET avatarPath = NULL WHERE id = ?")
        .bind(&user.id)
        .execute(&state.db)
        .await
        .map_err(|e| {
            tracing::error!(error = %e, "avatar delete");
            ApiError::internal_leaky("Internal server error")
        })?;
    if res.rows_affected() == 0 {
        return Err(ApiError::not_found("Not found")); // P2025
    }
    Ok(Json(json!({ "success": true })))
}
