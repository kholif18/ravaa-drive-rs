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

#[utoipa::path(
    get,
    path = "/api/files",
    tag = "files",
    security(("ravaa_session" = [])),
    responses(
        (status = 200, description = "Berhasil", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
    )
)]
pub async fn list(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Query(q): Query<ListQuery>,
) -> ApiResult<Json<Value>> {
    // folderId "root" = akar (perlakuan sama dengan absen).
    let folder_id = q.folder_id.filter(|f| !f.is_empty() && f != "root");

    // 1. validasi folder (bila dituju)
    if let Some(fid) = &folder_id {
        let row = sqlx::query(if cfg!(feature = "postgres") {
            "SELECT \"ownerId\", \"isTrashed\" FROM \"Folder\" WHERE \"id\" = $1"
        } else {
            "SELECT ownerId, isTrashed FROM Folder WHERE id = ?"
        })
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

    // Backend-specific table/column names and boolean false literal
    let (
        file_table,
        folder_table,
        id_col,
        name_col,
        _folder_id_col,
        owner_id_col,
        is_trashed_col,
        parent_id_col,
        file_folder_id_col,
        cnt_files_col,
        cnt_children_col,
        bool_false,
    ) = if cfg!(feature = "postgres") {
        (
            "\"File\"",
            "\"Folder\"",
            "\"id\"",
            "\"name\"",
            "\"folderId\"",
            "\"ownerId\"",
            "\"isTrashed\"",
            "\"parentId\"",
            "\"folderId\"",
            "\"cntFiles\"",
            "\"cntChildren\"",
            "false",
        )
    } else {
        (
            "File",
            "Folder",
            "id",
            "name",
            "folderId",
            "ownerId",
            "isTrashed",
            "parentId",
            "folderId",
            "cntFiles",
            "cntChildren",
            "0",
        )
    };

    // Build queries with proper placeholder numbering for PostgreSQL
    // For shared folders: binds are [fid, cursor, cursor_default, limit] = 4 params
    // For non-shared: binds are [fid, user.id, cursor, cursor_default, limit] = 5 params
    let (files_sql, folders_sql) = if cfg!(feature = "postgres") {
        if shared {
            // Shared: $1=fid, $2=cursor, $3=cursor_default, $4=limit
            let files_sql = format!(
                "WITH filt AS (SELECT * FROM {file_table} WHERE {is_trashed_col} = {bool_false} AND {file_folder_id_col} = $1), \
                 ord AS (SELECT *, ROW_NUMBER() OVER (ORDER BY {name_col} ASC, {id_col} ASC) AS rn FROM filt) \
                 SELECT * FROM ord \
                 WHERE rn > COALESCE((SELECT rn FROM ord WHERE {id_col} = $2), $3) \
                 ORDER BY rn ASC LIMIT $4",
                file_table = file_table,
                is_trashed_col = is_trashed_col,
                file_folder_id_col = file_folder_id_col,
                name_col = name_col,
                id_col = id_col,
                bool_false = bool_false,
            );
            let folders_sql = format!(
                "WITH filt AS (SELECT * FROM {folder_table} WHERE {parent_id_col} = $1 AND {is_trashed_col} = {bool_false}), \
                 ord AS (SELECT *, ROW_NUMBER() OVER (ORDER BY {name_col} ASC, {id_col} ASC) AS rn FROM filt) \
                 SELECT * FROM ord \
                 WHERE rn > COALESCE((SELECT rn FROM ord WHERE {id_col} = $2), $3) \
                 ORDER BY rn ASC LIMIT $4",
                folder_table = folder_table,
                parent_id_col = parent_id_col,
                is_trashed_col = is_trashed_col,
                name_col = name_col,
                id_col = id_col,
                bool_false = bool_false,
            );
            (files_sql, folders_sql)
        } else {
            // Non-shared: $1=fid, $2=user.id, $3=cursor, $4=cursor_default, $5=limit
            let files_sql = if folder_id.is_none() {
                format!(
                    "WITH filt AS (SELECT * FROM {file_table} WHERE {is_trashed_col} = {bool_false} AND {file_folder_id_col} IS NULL AND {owner_id_col} = $1), \
                     ord AS (SELECT *, ROW_NUMBER() OVER (ORDER BY {name_col} ASC, {id_col} ASC) AS rn FROM filt) \
                     SELECT * FROM ord \
                     WHERE rn > COALESCE((SELECT rn FROM ord WHERE {id_col} = $2), $3) \
                     ORDER BY rn ASC LIMIT $4"
                , file_table=file_table,is_trashed_col=is_trashed_col,bool_false=bool_false,file_folder_id_col=file_folder_id_col,owner_id_col=owner_id_col,name_col=name_col,id_col=id_col)
            } else {
                format!(
                    "WITH filt AS (SELECT * FROM {file_table} WHERE {is_trashed_col} = {bool_false} AND {file_folder_id_col} = $1 AND {owner_id_col} = $2), \
                     ord AS (SELECT *, ROW_NUMBER() OVER (ORDER BY {name_col} ASC, {id_col} ASC) AS rn FROM filt) \
                     SELECT * FROM ord \
                     WHERE rn > COALESCE((SELECT rn FROM ord WHERE {id_col} = $3), $4) \
                     ORDER BY rn ASC LIMIT $5",

                file_table = file_table,
                is_trashed_col = is_trashed_col,
                file_folder_id_col = file_folder_id_col,
                owner_id_col = owner_id_col,
                name_col = name_col,
                id_col = id_col,
                bool_false = bool_false,
            )
            };
            let folders_sql = if folder_id.is_none() {
                format!(
                    "WITH filt AS (SELECT * FROM {folder_table} WHERE {parent_id_col} IS NULL AND {is_trashed_col} = {bool_false} AND {owner_id_col} = $1), \
                     ord AS (SELECT *, ROW_NUMBER() OVER (ORDER BY {name_col} ASC, {id_col} ASC) AS rn FROM filt) \
                     SELECT * FROM ord \
                     WHERE rn > COALESCE((SELECT rn FROM ord WHERE {id_col} = $2), $3) \
                     ORDER BY rn ASC LIMIT $4",
                    folder_table = folder_table,
                    parent_id_col = parent_id_col,
                    is_trashed_col = is_trashed_col,
                    owner_id_col = owner_id_col,
                    name_col = name_col,
                    id_col = id_col,
                    bool_false = bool_false,
                )
            } else {
                format!(
                    "WITH filt AS (SELECT * FROM {folder_table} WHERE {parent_id_col} = $1 AND {is_trashed_col} = {bool_false} AND {owner_id_col} = $2), \
                     ord AS (SELECT *, ROW_NUMBER() OVER (ORDER BY {name_col} ASC, {id_col} ASC) AS rn FROM filt) \
                     SELECT * FROM ord \
                     WHERE rn > COALESCE((SELECT rn FROM ord WHERE {id_col} = $3), $4) \
                     ORDER BY rn ASC LIMIT $5",
                    folder_table = folder_table,
                    parent_id_col = parent_id_col,
                    is_trashed_col = is_trashed_col,
                    owner_id_col = owner_id_col,
                    name_col = name_col,
                    id_col = id_col,
                    bool_false = bool_false,
                )
            };
            (files_sql, folders_sql)
        }
    } else {
        // SQLite uses ? placeholders
        if shared {
            let files_sql = format!(
                "WITH filt AS (SELECT * FROM {file_table} WHERE {is_trashed_col} = {bool_false} AND {file_folder_id_col} IS ?), \
                 ord AS (SELECT *, ROW_NUMBER() OVER (ORDER BY {name_col} ASC, {id_col} ASC) AS rn FROM filt) \
                 SELECT * FROM ord \
                 WHERE rn > COALESCE((SELECT rn FROM ord WHERE {id_col} = ?), ?) \
                 ORDER BY rn ASC LIMIT ?",
                file_table = file_table,
                is_trashed_col = is_trashed_col,
                file_folder_id_col = file_folder_id_col,
                name_col = name_col,
                id_col = id_col,
                bool_false = bool_false,
            );
            let folders_sql = format!(
                "WITH filt AS (SELECT * FROM {folder_table} WHERE {parent_id_col} IS ? AND {is_trashed_col} = {bool_false}), \
                 ord AS (SELECT *, ROW_NUMBER() OVER (ORDER BY {name_col} ASC, {id_col} ASC) AS rn FROM filt) \
                 SELECT * FROM ord \
                 WHERE rn > COALESCE((SELECT rn FROM ord WHERE {id_col} = ?), ?) \
                 ORDER BY rn ASC LIMIT ?",
                folder_table = folder_table,
                parent_id_col = parent_id_col,
                is_trashed_col = is_trashed_col,
                name_col = name_col,
                id_col = id_col,
                bool_false = bool_false,
            );
            (files_sql, folders_sql)
        } else {
            let files_sql = format!(
                "WITH filt AS (SELECT * FROM {file_table} WHERE {is_trashed_col} = {bool_false} AND {file_folder_id_col} IS ? AND {owner_id_col} = ?), \
                 ord AS (SELECT *, ROW_NUMBER() OVER (ORDER BY {name_col} ASC, {id_col} ASC) AS rn FROM filt) \
                 SELECT * FROM ord \
                 WHERE rn > COALESCE((SELECT rn FROM ord WHERE {id_col} = ?), ?) \
                 ORDER BY rn ASC LIMIT ?",
                file_table = file_table,
                is_trashed_col = is_trashed_col,
                file_folder_id_col = file_folder_id_col,
                owner_id_col = owner_id_col,
                name_col = name_col,
                id_col = id_col,
                bool_false = bool_false,
            );
            let folders_sql = format!(
                "WITH filt AS (SELECT * FROM {folder_table} WHERE {parent_id_col} IS ? AND {is_trashed_col} = {bool_false} AND {owner_id_col} = ?), \
                 ord AS (SELECT *, ROW_NUMBER() OVER (ORDER BY {name_col} ASC, {id_col} ASC) AS rn FROM filt) \
                 SELECT * FROM ord \
                 WHERE rn > COALESCE((SELECT rn FROM ord WHERE {id_col} = ?), ?) \
                 ORDER BY rn ASC LIMIT ?",
                folder_table = folder_table,
                parent_id_col = parent_id_col,
                is_trashed_col = is_trashed_col,
                owner_id_col = owner_id_col,
                name_col = name_col,
                id_col = id_col,
                bool_false = bool_false,
            );
            (files_sql, folders_sql)
        }
    };

    // 4. file — keyset via ROW_NUMBER; cursor absen → mulai awal (rn > 0),
    // cursor ada tapi tak ada di filter → kosong (perilaku Prisma startAt).
    let mut fq = sqlx::query(&files_sql);
    if cfg!(feature = "postgres") && folder_id.is_none() && !shared {
        fq = fq.bind(&user.id);
    } else {
        fq = fq.bind(fid);
        if !shared {
            fq = fq.bind(&user.id);
        }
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
    let mut gq = sqlx::query(&folders_sql);
    if cfg!(feature = "postgres") && folder_id.is_none() && !shared {
        gq = gq.bind(&user.id);
    } else {
        gq = gq.bind(fid);
        if !shared {
            gq = gq.bind(&user.id);
        }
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
    let (file_table_c, folder_table_c, folder_id_col_c, parent_id_col_c) =
        if cfg!(feature = "postgres") {
            ("\"File\"", "\"Folder\"", "\"folderId\"", "\"parentId\"")
        } else {
            ("File", "Folder", "folderId", "parentId")
        };
    let mut folders_out: Vec<Value> = Vec::with_capacity(folder_rows.len());
    for r in &folder_rows {
        let id: String = r.get("id");
        let counts_sql = if cfg!(feature = "postgres") {
            format!("SELECT \
               (SELECT COUNT(*) FROM {file_table_c} c WHERE c.{folder_id_col_c} = $1) AS {cnt_files_col}, \
               (SELECT COUNT(*) FROM {folder_table_c} ch WHERE ch.{parent_id_col_c} = $2) AS {cnt_children_col}",
                file_table_c = file_table_c,
                folder_table_c = folder_table_c,
                folder_id_col_c = folder_id_col_c,
                parent_id_col_c = parent_id_col_c,
                cnt_files_col = cnt_files_col,
                cnt_children_col = cnt_children_col)
        } else {
            "SELECT \
               (SELECT COUNT(*) FROM File c WHERE c.folderId = ?) AS cntFiles, \
               (SELECT COUNT(*) FROM Folder ch WHERE ch.parentId = ?) AS cntChildren"
                .to_string()
        };
        let counts = sqlx::query(&counts_sql)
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

    let mut files_out: Vec<Value> = file_rows.iter().map(serialize::file_json).collect();

    // Penanda visual shared/starred untuk badge di grid & list.
    crate::files::routes::share::attach_share_marks(
        &state,
        &user.id,
        &mut files_out,
        &mut folders_out,
    )
    .await?;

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
