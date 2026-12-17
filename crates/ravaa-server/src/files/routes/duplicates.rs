//! Deteksi file duplikat — mirror `app/api/files/duplicates/route.ts`.
//!
//! Quirk yang dipertahankan:
//! - daftar = file milik sesi, `isTrashed = false`, `updatedAt DESC`;
//! - **hashing lazy**: file tanpa `contentHash` di-hash dulu, maksimal
//!   `HASH_BATCH_SIZE` (200) per permintaan — permintaan berikutnya
//!   melanjutkan; kegagalan baca bytes → dilewati (tetap tanpa hash);
//! - `remainingToHash` dihitung **setelah** batch hash;
//! - pengelompokan: hash identik → grup; grup diurutkan
//!   `size * count` DESC (float JS; stabil untuk tie);
//! - `fileSize` di respons = **number** (`Number(...)` — bukan string
//!   BigInt, karena `sanitizeBigInt` tidak dipakai di route ini);
//! - `updatedAt` = string ISO (Prisma `Date` → `JSON.stringify`);
//! - error → 500 `"Failed to scan duplicates"`.

use std::collections::HashMap;

use axum::extract::{Extension, State};
use serde_json::{json, Value};
use sha1::{Digest, Sha1};
use sqlx::Row;
use tokio::io::AsyncReadExt;

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::files::serialize::dt_to_iso;
use crate::files::storage;
use crate::state::AppState;

/// `HASH_BATCH_SIZE` — maks file di-hash per permintaan (lazy).
const HASH_BATCH_SIZE: usize = 200;

struct DupFile {
    id: String,
    name: String,
    file_path: String,
    storage_location: Option<String>,
    mime_type: String,
    file_size: i64,
    content_hash: Option<String>,
    updated_at: String,
}

/// SHA-1 hex dari bytes tersimpan — streamed (mirror `hashStoredFile`).
async fn hash_stored_file(
    state: &AppState,
    rel: &str,
    loc: Option<&str>,
) -> Result<String, String> {
    let full = storage::resolve_full_path(state, loc, rel)
        .await
        .map_err(|e| e.to_string())?;
    let mut file = tokio::fs::File::open(&full)
        .await
        .map_err(|e| e.to_string())?;
    let mut hasher = Sha1::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf).await.map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

/// `GET /api/files/duplicates`.
pub async fn duplicates(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> ApiResult<axum::Json<Value>> {
    let rows = sqlx::query(
        "SELECT id, name, filePath, storageLocation, mimeType, fileSize, contentHash, updatedAt \
         FROM File WHERE ownerId = ? AND isTrashed = 0 ORDER BY updatedAt DESC",
    )
    .bind(&user.id)
    .fetch_all(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "duplicates list");
        ApiError::internal_leaky("Failed to scan duplicates")
    })?;

    let mut files: Vec<DupFile> = rows
        .iter()
        .map(|r| DupFile {
            id: r.get("id"),
            name: r.get("name"),
            file_path: r.get("filePath"),
            storage_location: r.get("storageLocation"),
            mime_type: r.get("mimeType"),
            file_size: r.get("fileSize"),
            content_hash: r.get::<Option<String>, _>("contentHash"),
            updated_at: dt_to_iso(&r.get::<String, _>("updatedAt")),
        })
        .collect();

    // ── Lazy hashing (batch) ───────────────────────────────────────────
    let mut hashed_now = 0usize;
    let unhashed: Vec<usize> = files
        .iter()
        .enumerate()
        .filter(|(_, f)| f.content_hash.is_none())
        .take(HASH_BATCH_SIZE)
        .map(|(i, _)| i)
        .collect();
    for idx in unhashed {
        let f = &mut files[idx];
        match hash_stored_file(&state, &f.file_path, f.storage_location.as_deref()).await {
            Ok(hash) => {
                let res = sqlx::query("UPDATE File SET contentHash = ? WHERE id = ?")
                    .bind(&hash)
                    .bind(&f.id)
                    .execute(&state.db)
                    .await;
                match res {
                    Ok(_) => {
                        f.content_hash = Some(hash);
                        hashed_now += 1;
                    }
                    Err(e) => tracing::error!(error = %e, "duplicates hash update: {}", f.id),
                }
            }
            Err(e) => {
                // Bytes hilang/tak terbaca — lewati (tak bisa diduplikasi).
                tracing::error!(error = %e, "Hash failed for {}", f.id);
            }
        }
    }

    let hashed_count = files.iter().filter(|f| f.content_hash.is_some()).count();
    let remaining_to_hash = files.len() - hashed_count;

    // ── Group by hash (urutan kemunculan pertama = order Map JS) ───────
    let mut order: Vec<String> = Vec::new();
    let mut by_hash: HashMap<String, Vec<&DupFile>> = HashMap::new();
    for f in &files {
        let Some(hash) = &f.content_hash else {
            continue;
        };
        let entry = by_hash.entry(hash.clone()).or_insert_with(|| {
            order.push(hash.clone());
            Vec::new()
        });
        entry.push(f);
    }

    let mut groups: Vec<Value> = order
        .iter()
        .filter_map(|h| by_hash.get(h))
        .filter(|g| g.len() > 1)
        .map(|g| {
            let size = g[0].file_size;
            json!({
                "hash": g[0].content_hash.as_deref().unwrap_or_default(),
                "size": size,
                "count": g.len(),
                "files": g.iter().map(|f| json!({
                    "id": f.id,
                    "name": f.name,
                    "mimeType": f.mime_type,
                    "fileSize": f.file_size,
                    "updatedAt": f.updated_at,
                })).collect::<Vec<_>>(),
            })
        })
        .collect();

    // `.sort((a, b) => b.size * b.count - a.size * a.count)` — float JS,
    // sort stabil (tie → urutan kemunculan).
    groups.sort_by(|a, b| {
        let sa = a["size"].as_f64().unwrap_or(0.0) * a["count"].as_f64().unwrap_or(0.0);
        let sb = b["size"].as_f64().unwrap_or(0.0) * b["count"].as_f64().unwrap_or(0.0);
        sb.partial_cmp(&sa).unwrap_or(std::cmp::Ordering::Equal)
    });

    Ok(axum::Json(json!({
        "success": true,
        "data": {
            "groups": groups,
            "totalFiles": files.len(),
            "hashedNow": hashed_now,
            "remainingToHash": remaining_to_hash,
        }
    })))
}
