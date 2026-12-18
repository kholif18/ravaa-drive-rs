//! `GET|PATCH|DELETE /api/files/trash` — daftar sampah, restore/hapus permanen
//! massal, dan kosongkan sampah.

use axum::{
    extract::{Extension, State},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::Row;

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::files::{content_index, lifecycle, permission, serialize};
use crate::state::AppState;

fn json_arr(ids: &[String]) -> String {
    serde_json::to_string(ids).unwrap_or_else(|_| "[]".into())
}

/// `GET /api/files/trash` — bersihkan (30 hari) dulu, lalu daftar milik user.
#[utoipa::path(
    get,
    path = "/api/files/trash",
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
) -> ApiResult<Json<Value>> {
    // Side effect: hapus permanen yang sudah lewat masa retensi.
    let _ = lifecycle::clean_trash(&state, state.config.trash_retention_days)
        .await
        .map_err(ApiError::Sqlx)?;

    // Folder trashed milik user → pohonnya.
    let trashed_folders = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"id\" FROM \"Folder\" WHERE \"ownerId\" = $1 AND \"isTrashed\" = true ORDER BY \"updatedAt\" DESC"
    } else {
        "SELECT id FROM Folder WHERE ownerId = ? AND isTrashed = 1 ORDER BY updatedAt DESC"
    })
    .bind(&user.id)
    .fetch_all(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;
    let root_ids: Vec<String> = trashed_folders
        .iter()
        .map(|r| r.get::<String, _>("id"))
        .collect();
    let tree = permission::collect_folder_tree(&state, &root_ids)
        .await
        .map_err(ApiError::Sqlx)?;
    let tree_json = json_arr(&tree);

    // folders: baris penuh + _count (orderBy updatedAt desc).
    let folder_rows = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT * FROM \"Folder\" WHERE \"ownerId\" = $1 AND \"isTrashed\" = true ORDER BY \"updatedAt\" DESC"
    } else {
        "SELECT * FROM Folder WHERE ownerId = ? AND isTrashed = 1 ORDER BY updatedAt DESC"
    })
    .bind(&user.id)
    .fetch_all(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;

    let mut folders_out: Vec<Value> = Vec::with_capacity(folder_rows.len());
    for r in &folder_rows {
        let id: String = r.get("id");
        let counts = sqlx::query(if cfg!(feature = "postgres") {
            "SELECT \
               (SELECT COUNT(*) FROM \"File\" c WHERE c.\"folderId\" = $1) AS \"cntFiles\", \
               (SELECT COUNT(*) FROM \"Folder\" ch WHERE ch.\"parentId\" = $2) AS \"cntChildren\""
        } else {
            "SELECT \
               (SELECT COUNT(*) FROM File c WHERE c.folderId = ?) AS cntFiles, \
               (SELECT COUNT(*) FROM Folder ch WHERE ch.parentId = ?) AS cntChildren"
        })
        .bind(&id)
        .bind(&id)
        .fetch_one(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
        folders_out.push(serialize::with_count(
            serialize::folder_json(r),
            counts.get::<i64, _>("cntFiles"),
            counts.get::<i64, _>("cntChildren"),
        ));
    }

    // files: trashed sendiri ATAU berada di dalam pohon folder trashed.
    let file_rows = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT * FROM \"File\" \
         WHERE \"ownerId\" = $1 AND (\"isTrashed\" = true OR \"folderId\" IN (SELECT json_array_elements_text($2::json))) \
         ORDER BY \"updatedAt\" DESC"
    } else {
        "SELECT * FROM File \
         WHERE ownerId = ? AND (isTrashed = 1 OR folderId IN (SELECT value FROM json_each(?))) \
         ORDER BY updatedAt DESC"
    })
    .bind(&user.id)
    .bind(&tree_json)
    .fetch_all(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;
    let files_out: Vec<Value> = file_rows.iter().map(serialize::file_json).collect();

    Ok(Json(json!({
        "success": true,
        "data": { "files": files_out, "folders": folders_out }
    })))
}

#[derive(Debug, Deserialize)]
pub struct TrashPatchBody {
    pub ids: Option<Vec<String>>,
    pub action: Option<String>,
}

/// `PATCH /api/files/trash` — `action: "restore" | "delete"`.
#[utoipa::path(
    patch,
    path = "/api/files/trash",
    tag = "files",
    security(("ravaa_session" = [])),
    request_body = Value,
    responses(
        (status = 200, description = "Berhasil", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
    )
)]
pub async fn patch(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Json(body): Json<TrashPatchBody>,
) -> ApiResult<Json<Value>> {
    let Some(ids) = body.ids.filter(|v| !v.is_empty()) else {
        return Err(ApiError::bad_request("No items specified"));
    };
    let action = body.action.unwrap_or_default();

    // Klasifikasi: file milik user → fileIds; folder milik user → folderIds;
    // id asing/tidak dikenal **dibuang diam-diam** (ikut lama).
    let mut file_ids: Vec<String> = Vec::new();
    let mut folder_ids: Vec<String> = Vec::new();
    for id in &ids {
        let is_file = sqlx::query(if cfg!(feature = "postgres") {
            "SELECT \"id\" FROM \"File\" WHERE \"id\" = $1 AND \"ownerId\" = $2"
        } else {
            "SELECT id FROM File WHERE id = ? AND ownerId = ?"
        })
        .bind(id)
        .bind(&user.id)
        .fetch_optional(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
        if is_file.is_some() {
            file_ids.push(id.clone());
            continue;
        }
        let is_folder = sqlx::query(if cfg!(feature = "postgres") {
            "SELECT \"id\" FROM \"Folder\" WHERE \"id\" = $1 AND \"ownerId\" = $2"
        } else {
            "SELECT id FROM Folder WHERE id = ? AND ownerId = ?"
        })
        .bind(id)
        .bind(&user.id)
        .fetch_optional(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
        if is_folder.is_some() {
            folder_ids.push(id.clone());
        }
    }

    match action.as_str() {
        "restore" => {
            // Waktu restore: String ISO (`prisma_now`) untuk kedua backend —
            // SQL PG memakai cast `$n::timestamptz`.
            let now = crate::db::prisma_now();
            // Lembah folder trashed di atas tiap target (folder: dirinya sendiri
            // bila trashed; file: leluhur folder-nya).
            let mut ancestors: Vec<String> = Vec::new();
            for fid in &folder_ids {
                for a in permission::collect_trashed_ancestors(&state, fid)
                    .await
                    .map_err(ApiError::Sqlx)?
                {
                    if !ancestors.contains(&a) {
                        ancestors.push(a);
                    }
                }
            }
            if !ancestors.is_empty() {
                sqlx::query(if cfg!(feature = "postgres") {
                    "UPDATE \"Folder\" SET \"isTrashed\" = false, \"updatedAt\" = $1::timestamptz \
                     WHERE \"id\" IN (SELECT json_array_elements_text($2::json)) AND \"ownerId\" = $3"
                } else {
                    "UPDATE Folder SET isTrashed = 0, updatedAt = ? \
                     WHERE id IN (SELECT value FROM json_each(?)) AND ownerId = ?"
                })
                .bind(now.as_str())
                .bind(json_arr(&ancestors))
                .bind(&user.id)
                .execute(&state.db)
                .await
                .map_err(ApiError::Sqlx)?;
            }

            // Lembah folder trashed di atas file yang direstore juga.
            let mut file_ancestors: Vec<String> = Vec::new();
            for fid in &file_ids {
                let folder: Option<String> = sqlx::query(if cfg!(feature = "postgres") {
                    "SELECT \"folderId\" FROM \"File\" WHERE \"id\" = $1"
                } else {
                    "SELECT folderId FROM File WHERE id = ?"
                })
                .bind(fid)
                .fetch_optional(&state.db)
                .await
                .map_err(ApiError::Sqlx)?
                .and_then(|r| r.get::<Option<String>, _>("folderId"));
                if let Some(folder) = folder {
                    for a in permission::collect_trashed_ancestors(&state, &folder)
                        .await
                        .map_err(ApiError::Sqlx)?
                    {
                        if !file_ancestors.contains(&a) {
                            file_ancestors.push(a);
                        }
                    }
                }
            }
            if !file_ancestors.is_empty() {
                sqlx::query(if cfg!(feature = "postgres") {
                    "UPDATE \"Folder\" SET \"isTrashed\" = false, \"updatedAt\" = $1::timestamptz \
                     WHERE \"id\" IN (SELECT json_array_elements_text($2::json)) AND \"ownerId\" = $3"
                } else {
                    "UPDATE Folder SET isTrashed = 0, updatedAt = ? \
                     WHERE id IN (SELECT value FROM json_each(?)) AND ownerId = ?"
                })
                .bind(now.as_str())
                .bind(json_arr(&file_ancestors))
                .bind(&user.id)
                .execute(&state.db)
                .await
                .map_err(ApiError::Sqlx)?;
            }

            if !file_ids.is_empty() {
                sqlx::query(if cfg!(feature = "postgres") {
                    "UPDATE \"File\" SET \"isTrashed\" = false, \"updatedAt\" = $1::timestamptz \
                     WHERE \"id\" IN (SELECT json_array_elements_text($2::json)) AND \"ownerId\" = $3"
                } else {
                    "UPDATE File SET isTrashed = 0, updatedAt = ? \
                     WHERE id IN (SELECT value FROM json_each(?)) AND ownerId = ?"
                })
                .bind(now)
                .bind(json_arr(&file_ids))
                .bind(&user.id)
                .execute(&state.db)
                .await
                .map_err(ApiError::Sqlx)?;

                // Re-index konten yang direstore (best effort).
                for id in &file_ids {
                    if let Some(row) = super::item::fetch_file_row_raw(&state, id).await? {
                        let fp: String = row.get("filePath");
                        let nm: String = row.get("name");
                        let mt: String = row.get("mimeType");
                        let sz: i64 = row.get("fileSize");
                        let _ = content_index::index_file_content(
                            &state,
                            &content_index::FileIndexInput {
                                id,
                                file_path: &fp,
                                name: &nm,
                                mime_type: &mt,
                                file_size: sz,
                            },
                        )
                        .await;
                    }
                }
            }

            Ok(Json(
                json!({ "success": true, "message": "Items restored" }),
            ))
        }
        "delete" => {
            content_index::remove_file_content_index_many(&state, &file_ids).await;
            for id in &file_ids {
                if let Some(row) = sqlx::query(if cfg!(feature = "postgres") {
                    "SELECT \"filePath\", \"storageLocation\" FROM \"File\" WHERE \"id\" = $1"
                } else {
                    "SELECT filePath, storageLocation FROM File WHERE id = ?"
                })
                .bind(id)
                .fetch_optional(&state.db)
                .await
                .map_err(ApiError::Sqlx)?
                {
                    let fp: String = row.get("filePath");
                    let loc: Option<String> = row.get("storageLocation");
                    lifecycle::delete_file_and_versions(&state, id, &fp, loc.as_deref()).await;
                }
            }
            if !file_ids.is_empty() {
                sqlx::query(if cfg!(feature = "postgres") {
                    "DELETE FROM \"File\" WHERE \"id\" IN (SELECT json_array_elements_text($1::json)) AND \"ownerId\" = $2"
                } else {
                    "DELETE FROM File WHERE id IN (SELECT value FROM json_each(?)) AND ownerId = ?"
                })
                .bind(json_arr(&file_ids))
                .bind(&user.id)
                .execute(&state.db)
                .await
                .map_err(ApiError::Sqlx)?;
            }
            lifecycle::delete_folder_tree(&state, &folder_ids)
                .await
                .map_err(ApiError::Sqlx)?;
            // updateUserStorage = no-op di lama → dilewati.

            Ok(Json(
                json!({ "success": true, "message": "Items permanently deleted" }),
            ))
        }
        _ => Err(ApiError::bad_request("Invalid action")),
    }
}

/// `DELETE /api/files/trash` — kosongkan seluruh sampah milik user.
#[utoipa::path(
    delete,
    path = "/api/files/trash",
    tag = "files",
    security(("ravaa_session" = [])),
    request_body = Value,
    responses(
        (status = 200, description = "Berhasil", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
    )
)]
pub async fn delete(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> ApiResult<Json<Value>> {
    // Folder trashed user → seluruh pohon.
    let trashed = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"id\" FROM \"Folder\" WHERE \"ownerId\" = $1 AND \"isTrashed\" = true"
    } else {
        "SELECT id FROM Folder WHERE ownerId = ? AND isTrashed = 1"
    })
    .bind(&user.id)
    .fetch_all(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;
    let root_ids: Vec<String> = trashed.iter().map(|r| r.get::<String, _>("id")).collect();
    let tree = permission::collect_folder_tree(&state, &root_ids)
        .await
        .map_err(ApiError::Sqlx)?;
    let tree_json = json_arr(&tree);

    let file_rows = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"id\", \"filePath\" FROM \"File\" \
         WHERE \"ownerId\" = $1 AND (\"isTrashed\" = true OR \"folderId\" IN (SELECT json_array_elements_text($2::json)))"
    } else {
        "SELECT id, filePath FROM File \
         WHERE ownerId = ? AND (isTrashed = 1 OR folderId IN (SELECT value FROM json_each(?)))"
    })
    .bind(&user.id)
    .bind(&tree_json)
    .fetch_all(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;

    let file_ids: Vec<String> = file_rows.iter().map(|r| r.get("id")).collect();
    content_index::remove_file_content_index_many(&state, &file_ids).await;
    for r in &file_rows {
        let id: String = r.get("id");
        let fp: String = r.get("filePath");
        lifecycle::delete_file_and_versions(&state, &id, &fp, None).await;
    }
    if !file_ids.is_empty() {
        sqlx::query(if cfg!(feature = "postgres") {
            "DELETE FROM \"File\" WHERE \"id\" IN (SELECT json_array_elements_text($1::json)) AND \"ownerId\" = $2"
        } else {
            "DELETE FROM File WHERE id IN (SELECT value FROM json_each(?)) AND ownerId = ?"
        })
        .bind(json_arr(&file_ids))
        .bind(&user.id)
        .execute(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
    }
    if !tree.is_empty() {
        sqlx::query(if cfg!(feature = "postgres") {
            "DELETE FROM \"Folder\" WHERE \"id\" IN (SELECT json_array_elements_text($1::json)) AND \"ownerId\" = $2"
        } else {
            "DELETE FROM Folder WHERE id IN (SELECT value FROM json_each(?)) AND ownerId = ?"
        })
        .bind(&tree_json)
        .bind(&user.id)
        .execute(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
    }

    Ok(Json(json!({ "success": true, "message": "Trash emptied" })))
}
