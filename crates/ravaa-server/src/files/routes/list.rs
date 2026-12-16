//! `GET /api/files` — daftar isi folder (cursor pagination, share-ancestor).
//!
//! Quirk yang dipertahankan:
//! - `limit` = `Math.min(parseInt(x), 100)` — **tanpa floor**: `NaN` → 500,
//!   `0` → halaman kosong, negatif → 500 (Prisma `take` negatif error);
//! - `cursor` = id mentah (bukan encoding) yang diterapkan **ke kedua query
//!   secara independen** — id dari array `files` juga dipakai query folders;
//!   cursor tidak ada di hasil filter → array kosong (perilaku Prisma);
//! - `nextCursor` = id item terakhir `files` dulu, baru `folders`;
//! - folder trashed hanya terlihat oleh pemiliknya;
//! - `_count` pada folder = **seluruh** relasi (tanpa filter trashed).

use axum::{
    extract::{Extension, Query, State},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::Row;

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::files::{permission, serialize};
use crate::state::AppState;

#[derive(Debug, Default, Deserialize)]
pub struct ListQuery {
    #[serde(rename = "folderId")]
    pub folder_id: Option<String>,
    pub limit: Option<String>,
    pub cursor: Option<String>,
}

/// `parseInt` JS (tanpa radix — auto `0x`/`0b`/`0o` ala Node modern):
/// spasi diabaikan, ambil digit pembuka, selain itu NaN.
pub(crate) fn js_parse_int(s: &str) -> Option<i64> {
    let t = s.trim_start();
    let (neg, rest) = match t.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, t),
    };
    let rest = rest.strip_prefix('+').unwrap_or(rest);

    // Radix auto: prefix 0x/0b/0o wajib diikuti ≥1 digit valid (else NaN),
    // mis. `parseInt("0x10") = 16`, `parseInt("0x") = NaN`.
    let (head, radix) = if let Some(h) = rest.strip_prefix("0x").or_else(|| rest.strip_prefix("0X"))
    {
        let head: String = h.chars().take_while(|c| c.is_ascii_hexdigit()).collect();
        if head.is_empty() {
            return None;
        }
        (head, 16)
    } else if let Some(b) = rest.strip_prefix("0b").or_else(|| rest.strip_prefix("0B")) {
        let head: String = b.chars().take_while(|c| *c == '0' || *c == '1').collect();
        if head.is_empty() {
            return None;
        }
        (head, 2)
    } else if let Some(o) = rest.strip_prefix("0o").or_else(|| rest.strip_prefix("0O")) {
        let head: String = o.chars().take_while(|c| ('0'..='7').contains(c)).collect();
        if head.is_empty() {
            return None;
        }
        (head, 8)
    } else {
        let head: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if head.is_empty() {
            return None;
        }
        (head, 10)
    };
    let n: i64 = i64::from_str_radix(&head, radix).ok()?;
    Some(if neg { -n } else { n })
}

pub async fn list(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Query(q): Query<ListQuery>,
) -> ApiResult<Json<Value>> {
    // folderId "root" = akar (perlakuan sama dengan absen).
    let folder_id = q.folder_id.filter(|f| !f.is_empty() && f != "root");

    // 1. validasi folder (bila dituju)
    if let Some(fid) = &folder_id {
        let row = sqlx::query("SELECT ownerId, isTrashed FROM Folder WHERE id = ?")
            .bind(fid)
            .fetch_optional(&state.db)
            .await
            .map_err(ApiError::Sqlx)?;
        match row {
            None => return Err(ApiError::not_found("Folder not found")),
            Some(r) => {
                if r.get::<bool, _>("isTrashed") && r.get::<String, _>("ownerId") != user.id {
                    return Err(ApiError::not_found("Folder not found"));
                }
            }
        }
    }

    // 2. apakah folder (atau leluhurnya) dibagikan ke user ini?
    let shared = match &folder_id {
        Some(fid) => permission::folder_or_ancestor_shared(&state, fid, &user.id)
            .await
            .map_err(ApiError::Sqlx)?,
        None => false,
    };

    // 3. limit — identik Math.min(parseInt, 100), tanpa floor.
    //    Empiris app lama (dev.db, 11 folder): `?limit=-5` → 5 baris (bukan
    //    500) — engine Prisma memakai |n| sebagai LIMIT; `-99` dengan 11 data
    //    → 11 (abs tanpa cap 100, karena Math.min(-99,100) = -99).
    let limit: i64 = match q.limit {
        None => 100,
        Some(raw) => match js_parse_int(&raw) {
            // NaN → Prisma take NaN → error → 500 "Internal server error".
            None => return Err(ApiError::internal_leaky("Internal server error")),
            Some(n) if n < 0 => n.unsigned_abs() as i64,
            Some(n) => n.min(100),
        },
    };

    let fid = folder_id.as_deref();
    let owner_filter = if shared { "" } else { " AND ownerId = ?" };

    // 4. file — keyset via ROW_NUMBER; cursor absen → mulai awal (rn > 0),
    // cursor ada tapi tak ada di filter → kosong (perilaku Prisma startAt).
    let mut files_sql = format!(
        "WITH filt AS (SELECT * FROM File WHERE isTrashed = 0 AND folderId IS ?{owner_filter}), \
         ord AS (SELECT *, ROW_NUMBER() OVER (ORDER BY name ASC, id ASC) AS rn FROM filt) \
         SELECT * FROM ord \
         WHERE rn > COALESCE((SELECT rn FROM ord WHERE id = ?), ?) \
         ORDER BY rn ASC LIMIT ?"
    );
    let mut fq = sqlx::query(&files_sql).bind(fid);
    if !shared {
        fq = fq.bind(&user.id);
    }
    let fq = fq
        .bind(q.cursor.as_deref())
        .bind(if q.cursor.is_some() {
            999999999999i64
        } else {
            0
        })
        .bind(limit);
    let file_rows = fq.fetch_all(&state.db).await.map_err(ApiError::Sqlx)?;

    // 5. folder — cursor yang sama diterapkan independen (quirk Prisma).
    files_sql = format!(
        "WITH filt AS (SELECT * FROM Folder WHERE parentId IS ? AND isTrashed = 0{owner_filter}), \
         ord AS (SELECT *, ROW_NUMBER() OVER (ORDER BY name ASC, id ASC) AS rn FROM filt) \
         SELECT * FROM ord \
         WHERE rn > COALESCE((SELECT rn FROM ord WHERE id = ?), ?) \
         ORDER BY rn ASC LIMIT ?"
    );
    let mut gq = sqlx::query(&files_sql).bind(fid);
    if !shared {
        gq = gq.bind(&user.id);
    }
    let gq = gq
        .bind(q.cursor.as_deref())
        .bind(if q.cursor.is_some() {
            999999999999i64
        } else {
            0
        })
        .bind(limit);
    let folder_rows = gq.fetch_all(&state.db).await.map_err(ApiError::Sqlx)?;

    // 6. serialisasi — folder + _count (seluruh relasi, tanpa filter)
    let mut folders_out: Vec<Value> = Vec::with_capacity(folder_rows.len());
    for r in &folder_rows {
        let id: String = r.get("id");
        let counts = sqlx::query(
            "SELECT \
               (SELECT COUNT(*) FROM File c WHERE c.folderId = ?) AS cntFiles, \
               (SELECT COUNT(*) FROM Folder ch WHERE ch.parentId = ?) AS cntChildren",
        )
        .bind(&id)
        .bind(&id)
        .fetch_one(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
        let f = serialize::folder_json(r);
        folders_out.push(serialize::with_count(
            f,
            counts.get::<i64, _>("cntFiles"),
            counts.get::<i64, _>("cntChildren"),
        ));
    }

    let files_out: Vec<Value> = file_rows.iter().map(serialize::file_json).collect();

    // 7. nextCursor — files dulu, lalu folders; kosong → null.
    let next_cursor = if files_out.len() as i64 == limit || folders_out.len() as i64 == limit {
        files_out
            .last()
            .and_then(|f| f.get("id").and_then(|i| i.as_str()))
            .or_else(|| {
                folders_out
                    .last()
                    .and_then(|f| f.get("id").and_then(|i| i.as_str()))
            })
            .map(|s| s.to_string())
    } else {
        None
    };

    Ok(Json(json!({
        "success": true,
        "data": {
            "files": files_out,
            "folders": folders_out,
            "nextCursor": next_cursor,
        }
    })))
}
