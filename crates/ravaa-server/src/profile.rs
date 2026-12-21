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

use crate::auth::{queries, AuthUser};
use crate::error::{ApiError, ApiResult};
// Hanya dipakai blok `created_at` cabang SQLite (cabang PG memakai
// `chrono::DateTime<Utc>` langsung) — di-gate agar tak unused saat
// feature `postgres` aktif.
#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
use crate::files::serialize::dt_to_iso;
#[cfg(feature = "postgres")]
use crate::files::serialize::pg_dt_str;
use crate::state::AppState;

/// `path.join(process.cwd(), "data", "avatars")` — relatif cwd proses.
fn avatar_dir() -> PathBuf {
    PathBuf::from("data").join("avatars")
}

/// Select respons PATCH (6 kolom — tanpa `isActive`/`createdAt`).
async fn patch_user_json(state: &AppState, id: &str) -> ApiResult<Json<Value>> {
    let row = sqlx::query(queries::SELECT_USER_PATCH)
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

/// PATCH columns: 0=id, 1=email, 2=fullName, 3=avatarPath, 4=role, 5=storageLimit, 6=storageUsed
#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
fn user_json6(row: &sqlx::sqlite::SqliteRow) -> Value {
    json!({
        "id": row.get::<String, _>(0),
        "email": row.get::<String, _>(1),
        "fullName": row.get::<Option<String>, _>(2),
        "avatarPath": row.get::<Option<String>, _>(3),
        "role": row.get::<String, _>(4),
        "storageLimit": row.get::<i64, _>(5).to_string(),
        "storageUsed": row.get::<i64, _>(6).to_string(),
    })
}

#[cfg(feature = "postgres")]
fn user_json6(row: &sqlx::postgres::PgRow) -> Value {
    json!({
        "id": row.get::<String, _>(0),
        "email": row.get::<String, _>(1),
        "fullName": row.get::<Option<String>, _>(2),
        "avatarPath": row.get::<Option<String>, _>(3),
        "role": row.get::<String, _>(4),
        "storageLimit": row.get::<i64, _>(5).to_string(),
        "storageUsed": row.get::<i64, _>(6).to_string(),
    })
}

/// `GET /api/profile`.
#[utoipa::path(
    get,
    path = "/api/profile",
    tag = "profile",
    security(("ravaa_session" = [])),
    responses(
        (status = 200, description = "Profil pengguna", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value)
    )
)]
pub async fn get(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> ApiResult<Json<Value>> {
    let row = sqlx::query(queries::SELECT_USER_PROFILE)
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

    #[cfg(all(feature = "sqlite", not(feature = "postgres")))]
    let created_at = dt_to_iso(&row.get::<String, _>(8));

    #[cfg(feature = "postgres")]
    let created_at = {
        let dt: chrono::DateTime<chrono::Utc> = row.get(8);
        pg_dt_str(dt)
    };

    Ok(Json(json!({
        "success": true,
        "data": {
            "id": row.get::<String, _>(0),
            "email": row.get::<String, _>(1),
            "fullName": row.get::<Option<String>, _>(2),
            "avatarPath": row.get::<Option<String>, _>(3),
            "role": row.get::<String, _>(4),
            // BigInt → string (mirror sanitizeBigInt)
            "storageLimit": row.get::<i64, _>(5).to_string(),
            "storageUsed": row.get::<i64, _>(6).to_string(),
            "isActive": row.get::<bool, _>(7),
            "createdAt": created_at,
        }
    })))
}

/// `PATCH /api/profile` — ganti password lalu fullName (urutan identik).
#[utoipa::path(
    patch,
    path = "/api/profile",
    tag = "profile",
    security(("ravaa_session" = [])),
    request_body = Value,
    responses(
        (status = 200, description = "Profil diperbarui", body = Value),
        (status = 400, description = "Payload tidak valid", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value)
    )
)]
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
        let row = sqlx::query(queries::SELECT_USER_PASSWORD)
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
        let res = sqlx::query(queries::UPDATE_USER_PASSWORD)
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
        let res = sqlx::query(queries::UPDATE_USER_FULLNAME)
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

/// Resize avatar ke maks 256×256 lalu encode PNG. `None` bila bytes
/// tidak bisa didecode sebagai gambar (mis. SVG atau file lama) —
/// pemanggil mempertahankan bytes asli apa adanya.
fn resize_avatar(bytes: &[u8]) -> Option<Vec<u8>> {
    let img = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?
        .decode()
        .ok()?;
    let thumb = if img.width() > 256 || img.height() > 256 {
        img.thumbnail(256, 256)
    } else {
        img
    };
    let mut out = std::io::Cursor::new(Vec::new());
    thumb.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

/// `POST /api/profile/avatar` — multipart field `file`.
#[utoipa::path(
    post,
    path = "/api/profile/avatar",
    tag = "profile",
    security(("ravaa_session" = [])),
    request_body(content = String, description = "Gambar avatar (multipart/form-data atau biner)"),
    responses(
        (status = 200, description = "Avatar tersimpan", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
        (status = 413, description = "File terlalu besar", body = Value)
    )
)]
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

    // Resize ke 256×256 PNG bila bisa didecode; selain itu simpan apa
    // adanya dengan ekstensi dari nama file (`split(".").pop() || "png"`).
    let (stored_bytes, ext): (Vec<u8>, String) = match resize_avatar(&bytes) {
        Some(encoded) => (encoded, "png".to_string()),
        None => {
            let last = name.split('.').next_back().unwrap_or("");
            (
                bytes,
                if last.is_empty() { "png" } else { last }.to_string(),
            )
        }
    };
    let dir = avatar_dir();
    std::fs::create_dir_all(&dir).map_err(|e| {
        tracing::error!(error = %e, "avatar dir");
        ApiError::internal_leaky("Internal server error")
    })?;
    // Bersihkan avatar lama user ini (ekstensi bisa berubah setelah
    // resize) supaya GET tidak menemukan file lama lebih dulu.
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for e in entries.flatten() {
            let fname = e.file_name().to_string_lossy().to_string();
            if fname.starts_with(&format!("{}.", user.id)) {
                let _ = std::fs::remove_file(dir.join(&fname));
            }
        }
    }
    let filename = format!("{}.{}", user.id, ext);
    std::fs::write(dir.join(&filename), &stored_bytes).map_err(|e| {
        tracing::error!(error = %e, "avatar write");
        ApiError::internal_leaky("Internal server error")
    })?;
    let avatar_path = format!("/api/profile/avatar?u={}", user.id);
    let res = sqlx::query(queries::UPDATE_USER_AVATAR)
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
#[utoipa::path(
    get,
    path = "/api/profile/avatar",
    tag = "profile",
    security(("ravaa_session" = [])),
    responses(
        (status = 200, description = "Gambar avatar (biner)", body = String),
        (status = 401, description = "Tidak terautentikasi", body = Value),
        (status = 404, description = "Belum ada avatar", body = Value)
    )
)]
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
    let avatar_path: Option<String> = sqlx::query(queries::SELECT_USER_AVATAR)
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
#[utoipa::path(
    delete,
    path = "/api/profile/avatar",
    tag = "profile",
    security(("ravaa_session" = [])),
    responses(
        (status = 200, description = "Avatar dihapus", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value)
    )
)]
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
    let res = sqlx::query(queries::UPDATE_USER_AVATAR_NULL)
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
