//! `GET /api/shared/{token}` — resolve share link publik (tanpa sesi).
//!
//! Mirror `app/api/shared/[token]/route.ts`. Quirk dipertahankan:
//! - cek HANYA `expiresAt` di awal — `revokedAt`/`maxViews`/`visibility`
//!   TIDAK diperiksa di rute ini (hanya `resolveFolderToken` untuk `?folder=`);
//! - `note` selalu `null` (key ikut hadir);
//! - dua bentuk urutan key berbeda: branch `?file=` → `file, folder, note`,
//!   response utama → `folder, file, note`;
//! - `folder` include `files` + `children` TANPA filter `isTrashed`;
//! - `?folder=` memanggil `resolveFolderToken(token, folder, requireEdit=false)`;
//! - walk `getAncestors`/`isFileInFolderTree` cap kedalaman 100.

use axum::{
    extract::{Path, Query, State},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use sqlx::Row;

use crate::db;
use crate::error::{ApiError, ApiResult};
use crate::files::routes::api_error_from;
#[cfg(not(feature = "postgres"))]
use crate::files::serialize::dt_to_iso;
#[cfg(feature = "postgres")]
use crate::files::serialize::pg_dt_str;
use crate::files::serialize::{file_json, folder_json};
use crate::files::share_link::resolve_folder_token;
use crate::state::AppState;

const MAX_DEPTH: i32 = 100;

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct ResolveQuery {
    folder: Option<String>,
    file: Option<String>,
}

/// `getAncestors(folderId)` — rantai {id, name} dari akar ke folder itu
/// sendiri (unshift per level, cap 100).
async fn get_ancestors(state: &AppState, folder_id: &str) -> ApiResult<Vec<Value>> {
    let mut current: Option<(String, String, Option<String>)> = {
        let row = sqlx::query(if cfg!(feature = "postgres") {
            "SELECT \"id\", \"name\", \"parentId\" FROM \"Folder\" WHERE \"id\" = $1"
        } else {
            "SELECT id, name, parentId FROM Folder WHERE id = ?"
        })
        .bind(folder_id)
        .fetch_optional(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
        row.map(|r| {
            (
                r.get::<String, _>("id"),
                r.get::<String, _>("name"),
                r.get::<Option<String>, _>("parentId"),
            )
        })
    };
    let mut ancestors: Vec<Value> = Vec::new();
    let mut depth = 0;
    while let Some((id, name, parent_id)) = current {
        if depth >= MAX_DEPTH {
            break;
        }
        // unshift → insert di depan
        ancestors.insert(0, json!({ "id": id, "name": name }));
        if parent_id.is_none() {
            break;
        }
        current = match parent_id {
            Some(pid) => {
                let row = sqlx::query(if cfg!(feature = "postgres") {
                    "SELECT \"id\", \"name\", \"parentId\" FROM \"Folder\" WHERE \"id\" = $1"
                } else {
                    "SELECT id, name, parentId FROM Folder WHERE id = ?"
                })
                .bind(pid)
                .fetch_optional(&state.db)
                .await
                .map_err(ApiError::Sqlx)?;
                row.map(|r| {
                    (
                        r.get::<String, _>("id"),
                        r.get::<String, _>("name"),
                        r.get::<Option<String>, _>("parentId"),
                    )
                })
            }
            None => None,
        };
        depth += 1;
    }
    Ok(ancestors)
}

/// `isFileInFolderTree(fileFolderId, rootFolderId)` — naik dari folder file,
/// cocokkan id, cap 100 (loop `while (current && depth < 100)`).
async fn is_file_in_folder_tree(
    state: &AppState,
    file_folder_id: &str,
    root_folder_id: &str,
) -> ApiResult<bool> {
    let mut current: Option<(String, Option<String>)> = {
        let row = sqlx::query(if cfg!(feature = "postgres") {
            "SELECT \"id\", \"parentId\" FROM \"Folder\" WHERE \"id\" = $1"
        } else {
            "SELECT id, parentId FROM Folder WHERE id = ?"
        })
        .bind(file_folder_id)
        .fetch_optional(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
        row.map(|r| {
            (
                r.get::<String, _>("id"),
                r.get::<Option<String>, _>("parentId"),
            )
        })
    };
    let mut depth = 0;
    while let Some((id, parent_id)) = current {
        if depth >= MAX_DEPTH {
            return Ok(false);
        }
        if id == root_folder_id {
            return Ok(true);
        }
        if parent_id.is_none() {
            return Ok(false);
        }
        current = match parent_id {
            Some(pid) => {
                let row = sqlx::query(if cfg!(feature = "postgres") {
                    "SELECT \"id\", \"parentId\" FROM \"Folder\" WHERE \"id\" = $1"
                } else {
                    "SELECT id, parentId FROM Folder WHERE id = ?"
                })
                .bind(pid)
                .fetch_optional(&state.db)
                .await
                .map_err(ApiError::Sqlx)?;
                row.map(|r| {
                    (
                        r.get::<String, _>("id"),
                        r.get::<Option<String>, _>("parentId"),
                    )
                })
            }
            None => None,
        };
        depth += 1;
    }
    Ok(false)
}

/// `findUnique({id}) + include {files, children}` → kolom Folder + relasi.
///
/// DIPERBAIKI (bug versi lama): relasi `files`/`children` kini difilter
/// `isTrashed = 0` — file/folder yang di-trash owner tak lagi terlihat
/// oleh pemegang link share.
#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
async fn folder_full(state: &AppState, row: &sqlx::sqlite::SqliteRow) -> ApiResult<Value> {
    let mut v = folder_json(row);
    let folder_id: String = row.try_get(0usize).ok().unwrap_or_default();

    let files = sqlx::query("SELECT * FROM File WHERE folderId = ? AND isTrashed = 0")
        .bind(&folder_id)
        .fetch_all(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
    let children = sqlx::query("SELECT * FROM Folder WHERE parentId = ? AND isTrashed = 0")
        .bind(&folder_id)
        .fetch_all(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;

    if let Value::Object(o) = &mut v {
        o.insert(
            "files".into(),
            Value::Array(files.iter().map(file_json).collect()),
        );
        o.insert(
            "children".into(),
            Value::Array(children.iter().map(folder_json).collect()),
        );
    }
    Ok(v)
}

#[cfg(feature = "postgres")]
async fn folder_full(state: &AppState, row: &sqlx::postgres::PgRow) -> ApiResult<Value> {
    let mut v = folder_json(row);
    let folder_id: String = row.try_get(0usize).ok().unwrap_or_default();

    let files =
        sqlx::query("SELECT * FROM \"File\" WHERE \"folderId\" = $1 AND \"isTrashed\" = false")
            .bind(&folder_id)
            .fetch_all(&state.db)
            .await
            .map_err(ApiError::Sqlx)?;
    let children =
        sqlx::query("SELECT * FROM \"Folder\" WHERE \"parentId\" = $1 AND \"isTrashed\" = false")
            .bind(&folder_id)
            .fetch_all(&state.db)
            .await
            .map_err(ApiError::Sqlx)?;

    if let Value::Object(o) = &mut v {
        o.insert(
            "files".into(),
            Value::Array(files.iter().map(file_json).collect()),
        );
        o.insert(
            "children".into(),
            Value::Array(children.iter().map(folder_json).collect()),
        );
    }
    Ok(v)
}

/// `include {files}` saja (untuk containingFolder pada branch `?file=`).
/// `isTrashed = 0` — lihat catatan DIPERBAIKI di `folder_full`.
#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
async fn folder_with_files(state: &AppState, row: &sqlx::sqlite::SqliteRow) -> ApiResult<Value> {
    let mut v = folder_json(row);
    let folder_id: String = row.try_get(0usize).ok().unwrap_or_default();
    let files = sqlx::query("SELECT * FROM File WHERE folderId = ? AND isTrashed = 0")
        .bind(&folder_id)
        .fetch_all(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
    if let Value::Object(o) = &mut v {
        o.insert(
            "files".into(),
            Value::Array(files.iter().map(file_json).collect()),
        );
    }
    Ok(v)
}

#[cfg(feature = "postgres")]
async fn folder_with_files(state: &AppState, row: &sqlx::postgres::PgRow) -> ApiResult<Value> {
    let mut v = folder_json(row);
    let folder_id: String = row.try_get(0usize).ok().unwrap_or_default();
    let files =
        sqlx::query("SELECT * FROM \"File\" WHERE \"folderId\" = $1 AND \"isTrashed\" = false")
            .bind(&folder_id)
            .fetch_all(&state.db)
            .await
            .map_err(ApiError::Sqlx)?;
    if let Value::Object(o) = &mut v {
        o.insert(
            "files".into(),
            Value::Array(files.iter().map(file_json).collect()),
        );
    }
    Ok(v)
}

/// `GET /api/shared/{token}?folder=&file=`
#[utoipa::path(
    get,
    path = "/api/shared/{token}",
    tag = "share",
    summary = "Resolve link berbagi publik",
    params(("token" = String, Path, description = "Token share")),
    responses(
        (status = 200, description = "Isi share (file/folder)", body = Value),
        (status = 404, description = "Token tidak dikenal/dicabut", body = Value)
    )
)]
pub async fn resolve(
    State(state): State<AppState>,
    Path(token): Path<String>,
    Query(q): Query<ResolveQuery>,
) -> ApiResult<Json<Value>> {
    // Mirror `app/shared/layout.tsx` (server layout): maintenance_mode=1 +
    // maintenance_block_shares=1 → pengunjung link publik diarahkan ke
    // /maintenance SEBELUM share di-resolve (layout berjalan untuk token
    // apa pun, termasuk yang tidak valid). 503 = penanda agar FE SPA
    // melakukan navigate("/maintenance") — di repo lama ini HTTP redirect.
    if crate::admin::get_setting(&state, "maintenance_mode").await == "1"
        && crate::admin::get_setting(&state, "maintenance_block_shares").await == "1"
    {
        return Err(ApiError::maintenance("Maintenance"));
    }

    let folder_param = q.folder.filter(|s| !s.is_empty());
    let file_param = q.file.filter(|s| !s.is_empty());

    let share_row = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT * FROM \"Share\" WHERE \"shareToken\" = $1"
    } else {
        "SELECT * FROM Share WHERE shareToken = ?"
    })
    .bind(&token)
    .fetch_optional(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;
    let Some(share_row) = share_row else {
        return Err(ApiError::not_found("Share not found"));
    };

    // sharedBy di-resolve manual (model Share tanpa relasi User).
    let shared_by_id = share_row.get::<String, _>("sharedById");
    let user_row = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"id\", \"fullName\", \"email\" FROM \"User\" WHERE \"id\" = $1"
    } else {
        "SELECT id, fullName, email FROM User WHERE id = ?"
    })
    .bind(&shared_by_id)
    .fetch_optional(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;
    let shared_by = user_row.map_or(Value::Null, |u| {
        let mut o = Map::new();
        o.insert("id".into(), json!(u.get::<String, _>("id")));
        o.insert("fullName".into(), json!(u.get::<String, _>("fullName")));
        o.insert(
            "email".into(),
            u.get::<Option<String>, _>("email")
                .map_or(Value::Null, |e| json!(e)),
        );
        Value::Object(o)
    });

    // {...share, sharedBy}
    let mut share_obj = crate::files::routes::share::share_json(&share_row);
    share_obj
        .as_object_mut()
        .expect("share object")
        .insert("sharedBy".into(), shared_by);

    // Cek expiry saja di awal (revokedAt/maxViews tidak — quirk).
    // `expiresAt`: TEXT (SQLite) vs TIMESTAMPTZ (PG) → seragamkan ke String ISO.
    #[cfg(feature = "postgres")]
    let exp: Option<String> = share_row
        .get::<Option<chrono::DateTime<chrono::Utc>>, _>("expiresAt")
        .map(pg_dt_str);
    #[cfg(not(feature = "postgres"))]
    let exp: Option<String> = share_row.get::<Option<String>, _>("expiresAt");
    if let Some(exp) = exp {
        if let Some(exp_dt) = db::parse_dt(&exp) {
            if exp_dt < chrono::Utc::now() {
                return Err(ApiError::gone("Share link expired"));
            }
        }
    }

    let shareable_type: String = share_row.get("shareableType");
    let shareable_id: String = share_row.get("shareableId");

    let mut folder: Option<Value> = None;
    let mut file: Option<Value> = None;
    // note: selalu null (key diisi di response)

    match shareable_type.as_str() {
        "folder" => {
            let row = sqlx::query(if cfg!(feature = "postgres") {
                "SELECT * FROM \"Folder\" WHERE \"id\" = $1"
            } else {
                "SELECT * FROM Folder WHERE id = ?"
            })
            .bind(&shareable_id)
            .fetch_optional(&state.db)
            .await
            .map_err(ApiError::Sqlx)?;
            if let Some(row) = row {
                // DIPERBAIKI: root share yang di-trash → link tak berlaku lagi.
                if row.get::<bool, _>("isTrashed") {
                    return Err(ApiError::not_found("Folder not found"));
                }
                folder = Some(folder_full(&state, &row).await?);
            }
        }
        "file" => {
            let row = sqlx::query(if cfg!(feature = "postgres") {
                "SELECT * FROM \"File\" WHERE \"id\" = $1"
            } else {
                "SELECT * FROM File WHERE id = ?"
            })
            .bind(&shareable_id)
            .fetch_optional(&state.db)
            .await
            .map_err(ApiError::Sqlx)?;
            if let Some(row) = row {
                // DIPERBAIKI: file yang di-trash tak terlihat via link.
                if row.get::<bool, _>("isTrashed") {
                    return Err(ApiError::not_found("Share not found"));
                }
                file = Some(file_json(&row));
            }
        }
        "note" => return Err(ApiError::gone("Notes moved")),
        _ => {}
    }

    // Branch preview file di dalam folder-share: `?file=<id>`.
    if file_param.is_some() && shareable_type == "folder" && folder.is_some() {
        let file_param = file_param.unwrap_or_default();
        let preview_row = sqlx::query(if cfg!(feature = "postgres") {
            "SELECT \"id\", \"name\", \"mimeType\", \"fileSize\", \"folderId\", \"updatedAt\", \"isTrashed\" FROM \"File\" WHERE \"id\" = $1"
        } else {
            "SELECT id, name, mimeType, fileSize, folderId, updatedAt, isTrashed FROM File WHERE id = ?"
        })
        .bind(&file_param)
        .fetch_optional(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
        let Some(preview_row) = preview_row else {
            return Err(ApiError::not_found("File not found"));
        };
        // DIPERBAIKI: file yang di-trash tak bisa di-preview lewat link.
        if preview_row.get::<bool, _>("isTrashed") {
            return Err(ApiError::not_found("File not found"));
        }
        let preview_folder: Option<String> = preview_row.get("folderId");
        let Some(preview_folder) = preview_folder else {
            return Err(ApiError::not_found("File not found"));
        };
        if !is_file_in_folder_tree(&state, &preview_folder, &shareable_id).await? {
            return Err(ApiError::not_found("File not found"));
        }
        // DIPERBAIKI: seluruh rantai folder (bukan hanya pembungkus langsung)
        // harus bebas trash — file dalam sub-folder yang terkubur tak boleh
        // tampil.
        if crate::files::permission::folder_hidden_by_trash(&state, &preview_folder).await {
            return Err(ApiError::not_found("File not found"));
        }
        let containing_row = sqlx::query(if cfg!(feature = "postgres") {
            "SELECT * FROM \"Folder\" WHERE \"id\" = $1"
        } else {
            "SELECT * FROM Folder WHERE id = ?"
        })
        .bind(&preview_folder)
        .fetch_optional(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
        let Some(containing_row) = containing_row else {
            return Err(ApiError::not_found("File not found"));
        };
        let containing = folder_with_files(&state, &containing_row).await?;
        let ancestors = get_ancestors(&state, &preview_folder).await?;

        // Urutan key: ...share, sharedBy, file, folder, note.
        // `updatedAt`: TEXT (SQLite) vs TIMESTAMPTZ (PG).
        #[cfg(feature = "postgres")]
        let preview_updated =
            pg_dt_str(preview_row.get::<chrono::DateTime<chrono::Utc>, _>("updatedAt"));
        #[cfg(not(feature = "postgres"))]
        let preview_updated = dt_to_iso(&preview_row.get::<String, _>("updatedAt"));
        let mut o = share_obj.as_object().expect("share object").clone();
        o.insert(
            "file".into(),
            json!({
                "id": preview_row.get::<String, _>("id"),
                "name": preview_row.get::<String, _>("name"),
                "mimeType": preview_row.get::<String, _>("mimeType"),
                "fileSize": preview_row.get::<i64, _>("fileSize").to_string(),
                "folderId": preview_folder,
                "updatedAt": preview_updated,
            }),
        );
        o.insert("folder".into(), containing);
        o.insert("note".into(), Value::Null);
        return Ok(Json(json!({
            "success": true,
            "data": { "share": Value::Object(o), "ancestors": ancestors },
        })));
    }

    // Navigasi sub-folder: `?folder=<id>` → validasi via resolveFolderToken.
    if let Some(folder_param) = folder_param {
        if shareable_type == "folder" && folder.is_some() {
            let access = resolve_folder_token(&state, Some(&token), Some(&folder_param), false)
                .await
                .map_err(|(status, msg)| api_error_from(status, msg))?;
            let _ = access;
            let sub_row = sqlx::query(if cfg!(feature = "postgres") {
                "SELECT * FROM \"Folder\" WHERE \"id\" = $1"
            } else {
                "SELECT * FROM Folder WHERE id = ?"
            })
            .bind(&folder_param)
            .fetch_optional(&state.db)
            .await
            .map_err(ApiError::Sqlx)?;
            let Some(sub_row) = sub_row else {
                return Err(ApiError::not_found("Folder not found"));
            };
            folder = Some(folder_full(&state, &sub_row).await?);
        }
    }

    let mut ancestors: Vec<Value> = Vec::new();
    if let Some(ref f) = folder {
        if let Some(id) = f.get("id").and_then(|v| v.as_str()) {
            ancestors = get_ancestors(&state, id).await?;
        }
    }

    // Urutan key: ...share, sharedBy, folder, file, note.
    let mut o = share_obj.as_object().expect("share object").clone();
    o.insert("folder".into(), folder.unwrap_or(Value::Null));
    o.insert("file".into(), file.unwrap_or(Value::Null));
    o.insert("note".into(), Value::Null);
    Ok(Json(json!({
        "success": true,
        "data": { "share": Value::Object(o), "ancestors": ancestors },
    })))
}
