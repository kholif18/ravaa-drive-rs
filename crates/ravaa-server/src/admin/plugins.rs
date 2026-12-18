//! `app/api/admin/plugins/route.ts` — daftar plugin dari manifest di
//! folder `./plugins` + sakelar global (AppSettings `enabledPlugins`).
//!
//! Quirk:
//! - gate **401** `"Unauthorized"`;
//! - GET: `enabledPlugins` = `JSON.parse(row.value)` — bukan array →
//!   TypeError → 500 `"Failed to fetch plugins"`; manifest hanya field
//!   `id,name,version,description` + `category?/author?` (kunci yang tak
//!   ada di manifest TIDAK muncul — ala `JSON.stringify(undefined)`);
//!   folder `plugins/` tak ada → daftar kosong; manifest rusak → dilewati;
//! - PATCH: `!pluginId || typeof enabled !== "boolean"` → 400
//!   `"Invalid request"`; list disimpan sebagai JSON mentah (nilai bisa
//!   apa saja, `includes`/filter pakai strict equality); respons
//!   `{enabledPlugins}`.

use axum::extract::{Extension, State};
use axum::Json;
use serde_json::{json, Value};
use sqlx::Row;

use crate::admin::require_unauthorized;
use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::js::js_truthy;
use crate::state::AppState;

/// `GET /api/admin/plugins`.
#[utoipa::path(
    get,
    path = "/api/admin/plugins",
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
    require_unauthorized(&user)?;

    let enabled = read_enabled(&state).await.map_err(|e| {
        tracing::error!(error = %e, "admin plugins: enabledPlugins");
        ApiError::internal_leaky("Failed to fetch plugins")
    })?;

    let plugins = get_all_plugins();
    let stats = {
        let on = plugins
            .iter()
            .filter(|p| enabled.iter().any(|e| e == &p["id"]))
            .count();
        json!({ "total": plugins.len(), "enabled": on, "disabled": plugins.len() - on })
    };
    let with_status: Vec<Value> = plugins
        .iter()
        .map(|p| {
            let mut o = p.clone();
            if let Some(obj) = o.as_object_mut() {
                obj.insert(
                    "enabled".into(),
                    json!(enabled.iter().any(|e| e == &p["id"])),
                );
            }
            o
        })
        .collect();

    Ok(Json(json!({
        "success": true,
        "data": { "plugins": with_status, "stats": stats }
    })))
}

/// `PATCH /api/admin/plugins`.
#[utoipa::path(
    patch,
    path = "/api/admin/plugins",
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
pub async fn patch(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    body: axum::body::Bytes,
) -> ApiResult<Json<Value>> {
    require_unauthorized(&user)?;

    let body: Value = serde_json::from_slice(&body).map_err(|e| {
        tracing::error!(error = %e, "admin plugins patch: body");
        ApiError::internal_leaky("Failed to update plugin")
    })?;

    let plugin_id = body.get("pluginId").cloned().unwrap_or(Value::Null);
    let enabled = body.get("enabled").and_then(|v| v.as_bool());
    if !js_truthy(&plugin_id) || enabled.is_none() {
        return Err(ApiError::bad_request("Invalid request"));
    }
    let enabled = enabled.unwrap();

    let mut list = read_enabled(&state).await.map_err(|e| {
        tracing::error!(error = %e, "admin plugins: read");
        ApiError::internal_leaky("Failed to update plugin")
    })?;

    // strict equality ala `includes`/`filter` JS.
    if enabled && !list.iter().any(|e| e == &plugin_id) {
        list.push(plugin_id);
    } else if !enabled {
        list.retain(|e| e != &plugin_id);
    }

    let stored = serde_json::to_string(&Value::Array(list.clone()))
        .map_err(|_| ApiError::internal_leaky("Failed to update plugin"))?;
    // `updatedAt`: String ISO (`prisma_now`) untuk kedua backend — SQL PG
    // memakai cast `$3::timestamptz`.
    let updated_at = crate::db::prisma_now();
    sqlx::query(if cfg!(feature = "postgres") {
        "INSERT INTO \"AppSettings\" (\"id\", \"key\", \"value\", \"updatedAt\") \
         VALUES ($1, 'enabledPlugins', $2, $3::timestamptz) \
         ON CONFLICT(\"key\") DO UPDATE SET \"value\" = excluded.\"value\", \"updatedAt\" = excluded.\"updatedAt\""
    } else {
        "INSERT INTO AppSettings (id, key, value, updatedAt) VALUES (?, 'enabledPlugins', ?, ?) \
         ON CONFLICT(\"key\") DO UPDATE SET value = excluded.value, updatedAt = excluded.updatedAt"
    })
    .bind(crate::util::new_id())
    .bind(&stored)
    .bind(updated_at)
    .execute(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "admin plugins: save");
        ApiError::internal_leaky("Failed to update plugin")
    })?;

    Ok(Json(
        json!({ "success": true, "data": { "enabledPlugins": list } }),
    ))
}

/// `JSON.parse(AppSettings.enabledPlugins)` — wajib array.
async fn read_enabled(state: &AppState) -> Result<Vec<Value>, String> {
    let row = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"value\" FROM \"AppSettings\" WHERE \"key\" = 'enabledPlugins'"
    } else {
        "SELECT value FROM AppSettings WHERE \"key\" = 'enabledPlugins'"
    })
    .fetch_optional(&state.db)
    .await
    .map_err(|e| e.to_string())?;
    let Some(row) = row else {
        return Ok(Vec::new());
    };
    let value: Option<String> = row.get("value");
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    match serde_json::from_str::<Value>(&value) {
        Ok(Value::Array(a)) => Ok(a),
        _ => Err("enabledPlugins bukan array".into()), // TypeError → 500
    }
}

/// `getAllPlugins()` — baca `<cwd>/plugins/*/manifest.json`.
fn get_all_plugins() -> Vec<Value> {
    let dir = std::path::Path::new("plugins");
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let manifest_path = entry.path().join("manifest.json");
        let Ok(content) = std::fs::read_to_string(&manifest_path) else {
            continue;
        };
        let Ok(m) = serde_json::from_str::<Value>(&content) else {
            tracing::error!(
                "Failed to load manifest for plugin {}",
                entry.file_name().to_string_lossy()
            );
            continue;
        };
        // Field yang diambil route lama — kunci absen = hilang di JSON.
        let mut plugin = serde_json::Map::new();
        for key in ["id", "name", "version", "description", "category", "author"] {
            if let Some(v) = m.get(key) {
                plugin.insert(key.to_string(), v.clone());
            }
        }
        out.push(Value::Object(plugin));
    }
    out
}
