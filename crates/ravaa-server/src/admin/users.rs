//! `app/api/admin/users/route.ts` + `users/[userId]/route.ts`.
//!
//! Quirk yang dipertahankan:
//! - GET list: **tanpa try/catch** (error DB → 500); select 8 kolom +
//!   relasi `enabledPlugins`, `createdAt DESC`; BigInt → string
//!   (`sanitizeBigInt`).
//! - POST: auth dulu → parse body (JSON rusak → 500); `!email || !password`
//!   → 400 `"Email dan password diperlukan"` (Indonesian); cek unik dulu →
//!   **409** `"Email sudah digunakan"`; `hashPassword` bcrypt cost 12;
//!   `fullName || null`, `role || "user"`,
//!   `BigInt(Math.round(storageLimit || 5368709120))` (0/""/null →
//!   default, "12.6" → 13, NaN → RangeError → 500);
//!   `enabledPlugins` hanya di-create bila array & len>0; respons **201**
//!   dan `user` SERTA `enabledPlugins` (create pakai select relasi).
//! - GET by id: `findUnique({where:{id}})` (bukan fallback email) →
//!   404 `"User tidak ditemukan"`.
//! - PATCH: `updateData` kondisional (undefined dilewati; `null` fullName
//!   → SET NULL); password hanya bila truthy; `enabledPlugins` hanya bila
//!   array (deleteMany + createMany, **tanpa transaksi** — urutan: sync
//!   plugin dulu, lalu update); `@updatedAt` selalu ikut tersentuh;
//!   P2025/0 baris → 404 `"User tidak ditemukan"`; email bentrok saat
//!   update → **500** (bukan 409!).
//! - DELETE: self-delete → 400 `"Tidak dapat menghapus akun sendiri"`;
//!   0 baris → 404 `"User tidak ditemukan"`; sukses → `{success:true}`.

use axum::extract::{Extension, Path, State};
use axum::Json;
#[cfg(feature = "postgres")]
use chrono::{DateTime, Utc};
use serde_json::{json, Value};
use sqlx::Row;

use crate::admin::require_forbidden;
use crate::auth::AuthUser;
use crate::db;
use crate::error::{ApiError, ApiResult};
use crate::files::serialize::dt_to_iso;
#[cfg(feature = "postgres")]
use crate::files::serialize::pg_dt_str;
use crate::js::{js_round_bigint, js_truthy};
use crate::state::AppState;
use crate::util::new_id;

/// SELECT kolom user (urut field = urutan `select` Prisma lama).
#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
const USER_COLS: &str = "id, email, fullName, role, storageLimit, storageUsed, isActive, createdAt";

#[cfg(feature = "postgres")]
const USER_COLS: &str = "\"id\", \"email\", \"fullName\", \"role\", \"storageLimit\", \"storageUsed\", \"isActive\", \"createdAt\"";

/// `GET /api/admin/users`.
#[utoipa::path(
    get,
    path = "/api/admin/users",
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
    let rows = sqlx::query(&if cfg!(feature = "postgres") {
        format!("SELECT {USER_COLS} FROM \"User\" ORDER BY \"createdAt\" DESC")
    } else {
        format!("SELECT {USER_COLS} FROM User ORDER BY createdAt DESC")
    })
    .fetch_all(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "admin list users");
        ApiError::internal_leaky("Internal server error")
    })?;

    let plugins = all_plugins(&state).await;
    let users: Vec<Value> = rows.iter().map(|r| user_json(r, &plugins)).collect();
    Ok(Json(json!({ "success": true, "data": { "users": users } })))
}

/// `POST /api/admin/users` → 201.
#[utoipa::path(
    post,
    path = "/api/admin/users",
    tag = "admin",
    security(("ravaa_session" = [])),
    request_body = Value,
    responses(
        (status = 200, description = "Berhasil", body = Value),
        (status = 400, description = "Permintaan tidak valid", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
        (status = 403, description = "Ditolak: bukan pemilik/admin", body = Value),
        (status = 409, description = "Konflik (nama sudah dipakai)", body = Value),
    )
)]
pub async fn create(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    body: axum::body::Bytes,
) -> ApiResult<(axum::http::StatusCode, Json<Value>)> {
    require_forbidden(&user)?;

    let body: Value = serde_json::from_slice(&body).map_err(|e| {
        tracing::error!(error = %e, "admin create user: body");
        ApiError::internal_leaky("Internal server error")
    })?;

    let email = body.get("email").cloned().unwrap_or(Value::Null);
    let password = body.get("password").cloned().unwrap_or(Value::Null);
    if !js_truthy(&email) || !js_truthy(&password) {
        return Err(ApiError::bad_request("Email dan password diperlukan"));
    }
    let email = email
        .as_str()
        .ok_or_else(|| ApiError::internal_leaky("Internal server error"))?
        .to_string();
    let password = password
        .as_str()
        .ok_or_else(|| ApiError::internal_leaky("Internal server error"))?
        .to_string();

    let existing = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"id\" FROM \"User\" WHERE \"email\" = $1"
    } else {
        "SELECT \"id\" FROM \"User\" WHERE \"email\" = ?"
    })
    .bind(&email)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "admin create user: cek email");
        ApiError::internal_leaky("Internal server error")
    })?;
    if existing.is_some() {
        return Err(ApiError::conflict("Email sudah digunakan"));
    }

    let full_name = match body.get("fullName").cloned().unwrap_or(Value::Null) {
        Value::Null => None,
        v if !js_truthy(&v) => None, // "" → null (`fullName || null`)
        Value::String(s) => Some(s),
        _ => return Err(ApiError::internal_leaky("Internal server error")),
    };
    let role = match body.get("role").cloned().unwrap_or(Value::Null) {
        v if !js_truthy(&v) => "user".to_string(),
        Value::String(s) => s,
        _ => return Err(ApiError::internal_leaky("Internal server error")),
    };
    // BigInt(Math.round(storageLimit || 5368709120))
    let raw_limit = body.get("storageLimit").cloned().unwrap_or(Value::Null);
    let limit_src = if js_truthy(&raw_limit) {
        raw_limit
    } else {
        json!(5368709120u64)
    };
    let storage_limit = js_round_bigint(&limit_src)
        .map_err(|_| ApiError::internal_leaky("Internal server error"))?;

    // enabledPlugins: array & len > 0 → create rows (nilai wajib string).
    let plugins_in: Vec<String> = match body.get("enabledPlugins").cloned() {
        Some(Value::Array(a)) if !a.is_empty() => {
            let mut out = Vec::with_capacity(a.len());
            for p in a {
                out.push(
                    p.as_str()
                        .ok_or_else(|| ApiError::internal_leaky("Internal server error"))?
                        .to_string(),
                );
            }
            out
        }
        _ => Vec::new(),
    };

    let hash = bcrypt::hash(password, 12).map_err(|e| {
        tracing::error!(error = %e, "admin create user: bcrypt");
        ApiError::internal_leaky("Internal server error")
    })?;
    let now = db::prisma_now();
    let id = new_id();
    sqlx::query(if cfg!(feature = "postgres") {
        "INSERT INTO \"User\" (\"id\", \"email\", \"password\", \"fullName\", \"role\", \"storageLimit\", \"storageUsed\", \"isActive\", \"createdAt\", \"updatedAt\") \
         VALUES ($1, $2, $3, $4, $5, $6, 0, true, $7::timestamptz, $8::timestamptz)"
    } else {
        "INSERT INTO User (id, email, password, fullName, role, storageLimit, storageUsed, isActive, createdAt, updatedAt) \
         VALUES (?, ?, ?, ?, ?, ?, 0, 1, ?, ?)"
    })
    .bind(&id)
    .bind(&email)
    .bind(&hash)
    .bind(&full_name)
    .bind(&role)
    .bind(storage_limit)
    .bind(&now)
    .bind(&now)
    .execute(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "admin create user: insert");
        ApiError::internal_leaky("Internal server error")
    })?;

    for p in &plugins_in {
        insert_plugin(&state, &id, p, &now).await?;
    }

    let user = json!({
        "id": id,
        "email": email,
        "fullName": full_name,
        "role": role,
        "storageLimit": storage_limit.to_string(),
        "storageUsed": "0",
        "isActive": true,
        "createdAt": dt_to_iso(&now),
        "enabledPlugins": plugins_in.iter().map(|p| json!({
            "pluginId": p, "enabled": true
        })).collect::<Vec<_>>(),
    });
    Ok((
        axum::http::StatusCode::CREATED,
        Json(json!({ "success": true, "data": { "user": user } })),
    ))
}

/// `GET /api/admin/users/{userId}`.
#[utoipa::path(
    get,
    path = "/api/admin/users/{userId}",
    tag = "admin",
    security(("ravaa_session" = [])),
    responses(
        (status = 200, description = "Berhasil", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
        (status = 403, description = "Ditolak: bukan pemilik/admin", body = Value),
        (status = 404, description = "Tidak ditemukan", body = Value),
    )
)]
pub async fn get(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(user_id): Path<String>,
) -> ApiResult<Json<Value>> {
    require_forbidden(&user)?;
    let row = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"id\", \"email\", \"fullName\", \"role\", \"storageLimit\", \"storageUsed\", \"isActive\", \"createdAt\" FROM \"User\" WHERE \"id\" = $1"
    } else {
        "SELECT id, email, fullName, role, storageLimit, storageUsed, isActive, createdAt FROM User WHERE id = ?"
    })
        .bind(&user_id)
        .fetch_optional(&state.db)
        .await
        .map_err(|e| {
            tracing::error!(error = %e, "admin get user");
            ApiError::internal_leaky("Internal server error")
        })?;
    let Some(row) = row else {
        return Err(ApiError::not_found("User tidak ditemukan"));
    };
    let plugins = all_plugins(&state).await;
    Ok(Json(
        json!({ "success": true, "data": { "user": user_json(&row, &plugins) } }),
    ))
}

/// `PATCH /api/admin/users/{userId}`.
#[utoipa::path(
    patch,
    path = "/api/admin/users/{userId}",
    tag = "admin",
    security(("ravaa_session" = [])),
    request_body = Value,
    responses(
        (status = 200, description = "Berhasil", body = Value),
        (status = 400, description = "Permintaan tidak valid", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
        (status = 403, description = "Ditolak: bukan pemilik/admin", body = Value),
        (status = 404, description = "Tidak ditemukan", body = Value),
    )
)]
pub async fn patch(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(user_id): Path<String>,
    body: axum::body::Bytes,
) -> ApiResult<Json<Value>> {
    require_forbidden(&user)?;

    let body: Value = serde_json::from_slice(&body).map_err(|e| {
        tracing::error!(error = %e, "admin patch user: body");
        ApiError::internal_leaky("Internal server error")
    })?;

    // sync enabledPlugins DULU (urutan lama), hanya bila array.
    if let Some(Value::Array(a)) = body.get("enabledPlugins") {
        let mut out = Vec::with_capacity(a.len());
        for p in a {
            out.push(
                p.as_str()
                    .ok_or_else(|| ApiError::internal_leaky("Internal server error"))?
                    .to_string(),
            );
        }
        {
            sqlx::query(if cfg!(feature = "postgres") {
                "DELETE FROM \"UserPlugin\" WHERE \"userId\" = $1"
            } else {
                "DELETE FROM UserPlugin WHERE userId = ?"
            })
            .bind(&user_id)
            .execute(&state.db)
            .await
            .map_err(|e| {
                tracing::error!(error = %e, "admin patch user: delete plugins");
                ApiError::internal_leaky("Internal server error")
            })?;
        }
        for p in &out {
            insert_plugin(&state, &user_id, p, &db::prisma_now()).await?;
        }
    }

    // updateData kondisional — `undefined` dilewati, `null` dipakai.
    let mut sets: Vec<String> = Vec::new();
    let mut binds: Vec<Value> = Vec::new();
    let push = |col: &str, v: Value, sets: &mut Vec<String>, binds: &mut Vec<Value>| {
        sets.push(format!("{col} = ?"));
        binds.push(v);
    };
    if let Some(v) = body.get("email") {
        if !v.is_null() && v.as_str().is_none() {
            return Err(ApiError::internal_leaky("Internal server error"));
        }
        push("email", v.clone(), &mut sets, &mut binds);
    }
    if let Some(v) = body.get("fullName") {
        if !v.is_null() && v.as_str().is_none() {
            return Err(ApiError::internal_leaky("Internal server error"));
        }
        push("fullName", v.clone(), &mut sets, &mut binds);
    }
    if let Some(v) = body.get("role") {
        if v.as_str().is_none() {
            return Err(ApiError::internal_leaky("Internal server error"));
        }
        push("role", v.clone(), &mut sets, &mut binds);
    }
    if let Some(v) = body.get("storageLimit") {
        let n =
            js_round_bigint(v).map_err(|_| ApiError::internal_leaky("Internal server error"))?;
        push("storageLimit", json!(n), &mut sets, &mut binds);
    }
    if let Some(v) = body.get("isActive") {
        if !v.is_boolean() {
            return Err(ApiError::internal_leaky("Internal server error"));
        }
        push("isActive", v.clone(), &mut sets, &mut binds);
    }
    if let Some(v) = body.get("password") {
        if js_truthy(v) {
            let Some(p) = v.as_str() else {
                return Err(ApiError::internal_leaky("Internal server error"));
            };
            let hash = bcrypt::hash(p, 12).map_err(|e| {
                tracing::error!(error = %e, "admin patch user: bcrypt");
                ApiError::internal_leaky("Internal server error")
            })?;
            push("password", json!(hash), &mut sets, &mut binds);
        }
    }
    // `@updatedAt` selalu ikut (Prisma menyentuhnya di setiap update).
    push("updatedAt", json!(db::prisma_now()), &mut sets, &mut binds);

    let sql = format!("UPDATE User SET {} WHERE id = ?", sets.join(", "));
    let mut q = sqlx::query(&sql);
    for b in &binds {
        q = match b {
            Value::Null => q.bind(None::<String>),
            Value::Bool(x) => q.bind(*x),
            Value::Number(x) => q.bind(x.as_i64().unwrap_or(0)),
            Value::String(x) => q.bind(x.as_str()),
            _ => unreachable!("kolom user hanya skalar"),
        };
    }
    let res = q.bind(&user_id).execute(&state.db).await.map_err(|e| {
        // Prisma P2002 (email bentrok) → 500, error lain → 500.
        tracing::error!(error = %e, "admin patch user: update");
        ApiError::internal_leaky("Internal server error")
    })?;
    if res.rows_affected() == 0 {
        return Err(ApiError::not_found("User tidak ditemukan"));
    }

    let row = sqlx::query(&if cfg!(feature = "postgres") {
        format!("SELECT {USER_COLS} FROM \"User\" WHERE \"id\" = $1")
    } else {
        format!("SELECT {USER_COLS} FROM User WHERE id = ?")
    })
    .bind(&user_id)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "admin patch user: select");
        ApiError::internal_leaky("Internal server error")
    })?;
    let Some(row) = row else {
        return Err(ApiError::not_found("User tidak ditemukan"));
    };
    let plugins = all_plugins(&state).await;
    Ok(Json(
        json!({ "success": true, "data": { "user": user_json(&row, &plugins) } }),
    ))
}

/// `DELETE /api/admin/users/{userId}`.
#[utoipa::path(
    delete,
    path = "/api/admin/users/{userId}",
    tag = "admin",
    security(("ravaa_session" = [])),
    responses(
        (status = 200, description = "Berhasil", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
        (status = 403, description = "Ditolak: bukan pemilik/admin", body = Value),
        (status = 404, description = "Tidak ditemukan", body = Value),
    )
)]
pub async fn delete(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(user_id): Path<String>,
) -> ApiResult<Json<Value>> {
    require_forbidden(&user)?;
    if user_id == user.id {
        return Err(ApiError::bad_request("Tidak dapat menghapus akun sendiri"));
    }
    let res = sqlx::query(if cfg!(feature = "postgres") {
        "DELETE FROM \"User\" WHERE \"id\" = $1"
    } else {
        "DELETE FROM User WHERE id = ?"
    })
    .bind(&user_id)
    .execute(&state.db)
    .await
    .map_err(|e| {
        // FK RESTRICT (File/Folder.ownerId dsb.): pengguna masih punya
        // data — konflik bisnis (409), bukan kesalahan server. Dulu
        // semua error jadi 500 generik sehingga alasan tak terlihat.
        let fk = matches!(&e, sqlx::Error::Database(db)
            if db.code().as_deref() == Some("23503"))
            || e.to_string().to_ascii_lowercase().contains("foreign key");
        if fk {
            return ApiError::conflict(
                "Pengguna masih memiliki data (file, folder, catatan, atau aktivitas). \
                 Hapus atau pindahkan data tersebut dulu sebelum menghapus pengguna.",
            );
        }
        tracing::error!(error = %e, "admin delete user");
        ApiError::internal_leaky("Internal server error")
    })?;
    if res.rows_affected() == 0 {
        return Err(ApiError::not_found("User tidak ditemukan"));
    }
    Ok(Json(json!({ "success": true })))
}

// ── helper ──────────────────────────────────────────────────────────────

/// Baris `UserPlugin` semua user, dikelompokkan per userId (urutan
/// kemunculan = urutan rowid, sama dengan include Prisma).
async fn all_plugins(state: &AppState) -> std::collections::HashMap<String, Vec<Value>> {
    let mut map: std::collections::HashMap<String, Vec<Value>> = std::collections::HashMap::new();
    let rows = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"userId\", \"pluginId\", \"enabled\" FROM \"UserPlugin\""
    } else {
        "SELECT userId, pluginId, enabled FROM UserPlugin"
    })
    .fetch_all(&state.db)
    .await;
    if let Ok(rows) = rows {
        for r in &rows {
            let uid: String = r.get("userId");
            map.entry(uid).or_default().push(json!({
                "pluginId": r.get::<String, _>( "pluginId" ),
                "enabled": r.get::<bool, _>( "enabled" ),
            }));
        }
    }
    map
}

/// Serialisasi `select` user lama + BigInt → string + createdAt ISO.
/// Kolom: 0=id, 1=email, 2=fullName, 3=role, 4=storageLimit, 5=storageUsed, 6=isActive, 7=createdAt
#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
fn user_json(
    row: &sqlx::sqlite::SqliteRow,
    plugins: &std::collections::HashMap<String, Vec<Value>>,
) -> Value {
    let id: String = row.get::<String, _>("id");
    let full_name: Option<String> = row.get("fullName");
    let created: String = row.get::<String, _>("createdAt");
    let empty: Vec<Value> = Vec::new();
    json!({
        "id": id,
        "email": row.get::<String, _>("email"),
        "fullName": full_name,
        "role": row.get::<String, _>("role"),
        "storageLimit": row.get::<i64, _>("storageLimit").to_string(),
        "storageUsed": row.get::<i64, _>("storageUsed").to_string(),
        "isActive": row.get::<bool, _>("isActive"),
        "createdAt": dt_to_iso(&created),
        "enabledPlugins": plugins.get(&id).unwrap_or(&empty),
    })
}

#[cfg(feature = "postgres")]
fn user_json(
    row: &sqlx::postgres::PgRow,
    plugins: &std::collections::HashMap<String, Vec<Value>>,
) -> Value {
    let id: String = row.get::<String, _>("id");
    let full_name: Option<String> = row.get("fullName");
    let created: DateTime<Utc> = row.get("createdAt");
    let empty: Vec<Value> = Vec::new();
    json!({
        "id": id,
        "email": row.get::<String, _>("email"),
        "fullName": full_name,
        "role": row.get::<String, _>("role"),
        "storageLimit": row.get::<i64, _>("storageLimit").to_string(),
        "storageUsed": row.get::<i64, _>("storageUsed").to_string(),
        "isActive": row.get::<bool, _>("isActive"),
        "createdAt": pg_dt_str(created),
        "enabledPlugins": plugins.get(&id).unwrap_or(&empty),
    })
}

async fn insert_plugin(
    state: &AppState,
    user_id: &str,
    plugin_id: &str,
    now: &str,
) -> ApiResult<()> {
    sqlx::query(if cfg!(feature = "postgres") {
        "INSERT INTO \"UserPlugin\" (\"id\", \"userId\", \"pluginId\", \"enabled\", \"createdAt\", \"updatedAt\") \
         VALUES ($1, $2, $3, true, $4::timestamptz, $5::timestamptz)"
    } else {
        "INSERT INTO UserPlugin (id, userId, pluginId, enabled, createdAt, updatedAt) \
         VALUES (?, ?, ?, 1, ?, ?)"
    })
    .bind(new_id())
    .bind(user_id)
    .bind(plugin_id)
    .bind(now)
    .bind(now)
    .execute(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "admin user plugin insert");
        ApiError::internal_leaky("Internal server error")
    })?;
    Ok(())
}
