//! `GET /api/files/storage-stats` — mirror `app/api/files/storage-stats/route.ts`.
//!
//! Dipakai sidebar web + Android (`used`/`limit` number) — angka storage
//! dihitung LIVE dari file aktif, bukan kolom `User.storageUsed` yang stale.

use axum::{
    extract::{Extension, State},
    Json,
};
#[cfg(feature = "postgres")]
use chrono::{DateTime, Utc};
use serde_json::{json, Map, Value};
use sqlx::Row;

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::files::categories::{categorize_file, STORAGE_CATEGORIES};
#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
use crate::files::serialize::dt_to_iso;
#[cfg(feature = "postgres")]
use crate::files::serialize::pg_dt_str;
use crate::state::AppState;

/// Fallback jatah 5 GB — `Number(user.storageLimit) || 5368709120`.
const DEFAULT_LIMIT: i64 = 5_368_709_120;

/// `JSON.stringify` JS: number integral → tanpa `.0` (`40.0` → `40`),
/// fraksional tetap float (`28.000000000000004`).
fn json_number(v: f64) -> Value {
    if v.fract() == 0.0 && v.abs() < 9_007_199_254_740_992.0 {
        json!(v as i64)
    } else {
        json!(v)
    }
}

#[utoipa::path(
    get,
    path = "/api/files/storage-stats",
    tag = "files",
    security(("ravaa_session" = [])),
    responses(
        (status = 200, description = "Berhasil", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
    )
)]
pub async fn storage_stats(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> ApiResult<Json<Value>> {
    // Quirk lama yang dipertahankan: `Number(storageLimit) || 5GB`. Kolom NOT
    // NULL DEFAULT 5GB — hanya 0 yang jatuh ke fallback. Cabang fetch
    // `RAVAA_SERVICE_URL/api/v1/me/storage` (hanya bila storageLimit falsy)
    // TIDAK dipetakan: route itu tidak ada di repo lama (fetch selalu gagal
    // → limit tetap 5GB) dan tidak ada service 2711 di deployment Rust.
    let storage_limit: i64 = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"storageLimit\" FROM \"User\" WHERE \"id\" = $1"
    } else {
        "SELECT storageLimit FROM User WHERE id = ?"
    })
    .bind(&user.id)
    .fetch_one(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "storage stats: storageLimit");
        ApiError::internal_leaky("Failed to load storage stats")
    })?
    .get::<i64, _>(0);
    let limit = if storage_limit == 0 {
        DEFAULT_LIMIT
    } else {
        storage_limit
    };

    // Promise.all: file aktif + SUM versi file aktif.
    let files = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"id\", \"name\", \"mimeType\", \"fileSize\", \"updatedAt\" FROM \"File\" \
             WHERE \"ownerId\" = $1 AND \"isTrashed\" = false"
    } else {
        "SELECT id, name, mimeType, fileSize, updatedAt FROM File \
             WHERE ownerId = ? AND isTrashed = 0"
    })
    .bind(&user.id)
    .fetch_all(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "storage stats: files");
        ApiError::internal_leaky("Failed to load storage stats")
    })?;

    // PostgreSQL returns table column names as-is (mixed case) in result
    let (id_col, name_col, mime_col, size_col, updated_col) =
        ("id", "name", "mimeType", "fileSize", "updatedAt");

    let versions_sum: i64 = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT COALESCE(SUM(\"FileVersion\".\"fileSize\"), 0)::bigint AS s FROM \"FileVersion\" \
             JOIN \"File\" ON \"File\".\"id\" = \"FileVersion\".\"fileId\" \
             WHERE \"File\".\"ownerId\" = $1 AND \"File\".\"isTrashed\" = false"
    } else {
        "SELECT COALESCE(SUM(FileVersion.fileSize), 0) AS s FROM FileVersion \
             JOIN File ON File.id = FileVersion.fileId \
             WHERE File.ownerId = ? AND File.isTrashed = 0"
    })
    .bind(&user.id)
    .fetch_one(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "storage stats: versions");
        ApiError::internal_leaky("Failed to load storage stats")
    })?
    .get::<i64, _>("s");

    let mut total_size = versions_sum;
    // Kategori: Map key → {size, count} selama iterasi file.
    let mut per_category: Vec<(&'static str, i64, i64)> = Vec::new();
    for f in &files {
        let size: i64 = f.get(size_col);
        total_size += size;
        let key = categorize_file(&f.get::<String, _>(mime_col), &f.get::<String, _>(name_col));
        match per_category.iter_mut().find(|(k, _, _)| *k == key) {
            Some(entry) => {
                entry.1 += size;
                entry.2 += 1;
            }
            None => per_category.push((key, size, 1)),
        }
    }

    // categories — urutan tetap STORAGE_CATEGORIES; percent float (tanpa round).
    let categories: Vec<Value> = STORAGE_CATEGORIES
        .iter()
        .map(|c| {
            let (size, count) = per_category
                .iter()
                .find(|(k, _, _)| *k == c.key)
                .map(|(_, s, n)| (*s, *n))
                .unwrap_or((0, 0));
            let percent = if total_size > 0 {
                json_number((size as f64 / total_size as f64) * 100.0)
            } else {
                // Laman lama: literal `0` (integer), bukan `0.0`.
                json!(0)
            };
            json!({
                "key": c.key,
                "label": c.label,
                "color": c.color,
                "size": size,
                "count": count,
                "percent": percent,
            })
        })
        .collect();

    // largest — sort DESC stabil (JS sort stabil → urutan rowid saat tie),
    // ambil 10; fileSize = Number (number, bukan string).
    let mut indexed: Vec<usize> = (0..files.len()).collect();
    indexed.sort_by(|&a, &b| {
        files[b]
            .get::<i64, _>(size_col)
            .cmp(&files[a].get::<i64, _>(size_col))
    });
    let largest: Vec<Value> = indexed
        .into_iter()
        .take(10)
        .map(|i| {
            let f = &files[i];
            #[cfg(feature = "postgres")]
            let updated_at = {
                let dt: DateTime<Utc> = f.get(updated_col);
                pg_dt_str(dt)
            };
            #[cfg(not(feature = "postgres"))]
            let updated_at = dt_to_iso(&f.get::<String, _>(updated_col));
            json!({
                "id": f.get::<String, _>(id_col),
                "name": f.get::<String, _>(name_col),
                "mimeType": f.get::<String, _>(mime_col),
                "fileSize": f.get::<i64, _>(size_col),
                "updatedAt": updated_at,
            })
        })
        .collect();

    let total_files = files.len() as i64;
    // Math.round((totalSize / limit) * 100) — totalSize ≥ 0, limit > 0 di sini
    // (limit ≤ 0 dijaga guard `limit > 0`), jadi round() = Math.round.
    let percent = if limit > 0 {
        ((total_size as f64 / limit as f64) * 100.0).round() as i64
    } else {
        0
    };

    // Urutan kunci data = urutan literal route.ts lama.
    let mut data = Map::new();
    data.insert("totalFiles".into(), json!(total_files));
    data.insert("totalSize".into(), json!(total_size));
    data.insert("storageLimit".into(), json!(limit));
    data.insert("storageUsed".into(), json!(total_size));
    data.insert("categories".into(), Value::Array(categories));
    data.insert("largest".into(), Value::Array(largest));
    data.insert("used".into(), json!(total_size));
    data.insert("limit".into(), json!(limit));
    data.insert("count".into(), json!(total_files));
    data.insert("percent".into(), json!(percent));

    Ok(Json(
        json!({ "success": true, "data": Value::Object(data) }),
    ))
}
