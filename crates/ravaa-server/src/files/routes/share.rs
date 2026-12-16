//! Rute share: `/api/share` (GET/POST), `/api/share/{shareId}` (DELETE),
//! `/api/share/bulk-remove` (POST), `/api/files/shared` (GET).
//!
//! Mirror `app/api/share/route.ts`, `app/api/share/[shareId]/route.ts`,
//! `app/api/share/bulk-remove/route.ts`, `app/api/files/shared/route.ts`.
//!
//! Quirk yang dipertahankan secara sadar (jangan "diperbaiki"):
//! - `POST /api/share` MENGABAIKAN body `visibility`, `password`,
//!   `expiresAt`, `maxViews` — hanya `permission` yang dipakai; share LINK
//!   dibuat dengan `visibility` default `PRIVATE` (variabel mati di lama);
//! - shareToken LINK = `randomBytes(16)` hex (32 char), BUKAN
//!   `generateShareToken()` 43-char (helper itu dipakai jalur lain);
//! - cek truthiness JS: `fileId`/`email` string kosong dianggap absen;
//! - `attachUsers` menyertakan kolom `passwordHash` di response (spread
//!   penuh tanpa sanitasi);
//! - DELETE share balas `{success:true}` tanpa `data`;
//! - DELETE: `visibility=="LINK" || (shareToken && !sharedWithId)` → soft
//!   revoke `revokedAt`, selain itu hapus baris;
//! - `GET /api/files/shared`: file dalam folder-share ikut tersembunyi,
//!   file dengan `folderId` NULL tetap tampil.

use axum::{
    extract::{Path, Query, State},
    Extension, Json,
};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use sqlx::Row;

use crate::auth::AuthUser;
use crate::db;
use crate::error::{ApiError, ApiResult};
use crate::files::serialize::{dt_to_iso, file_json};
use crate::state::AppState;
use crate::util;

/// `attachUsers` — resolve `sharedBy`/`sharedWith` via query terpisah
/// (model Share tidak punya relasi User). Hanya `id, fullName, email`.
async fn attach_users(state: &AppState, shares: Vec<Value>) -> ApiResult<Vec<Value>> {
    let mut ids: Vec<String> = Vec::new();
    for s in &shares {
        for key in ["sharedById", "sharedWithId"] {
            if let Some(v) = s.get(key).and_then(|v| v.as_str()) {
                if !ids.iter().any(|i| i == v) {
                    ids.push(v.to_string());
                }
            }
        }
    }
    if ids.is_empty() {
        return Ok(shares);
    }

    let mut users: Vec<(String, String, Option<String>)> = Vec::new();
    for id in &ids {
        let row = sqlx::query("SELECT id, fullName, email FROM User WHERE id = ?")
            .bind(id)
            .fetch_optional(&state.db)
            .await
            .map_err(ApiError::Sqlx)?;
        if let Some(r) = row {
            users.push((
                r.get::<String, _>("id"),
                r.get::<String, _>("fullName"),
                r.get::<Option<String>, _>("email"),
            ));
        }
    }

    Ok(shares
        .into_iter()
        .map(|mut s| {
            let by = s
                .get("sharedById")
                .and_then(|v| v.as_str())
                .map(|v| v.to_string());
            let with = s
                .get("sharedWithId")
                .and_then(|v| v.as_str())
                .map(|v| v.to_string());
            let lookup = |want: Option<String>| -> Value {
                match want.and_then(|w| users.iter().find(|u| u.0 == w)) {
                    Some(u) => {
                        let mut o = Map::new();
                        o.insert("id".into(), json!(u.0));
                        o.insert("fullName".into(), json!(u.1));
                        o.insert(
                            "email".into(),
                            u.2.clone().map_or(Value::Null, |e| json!(e)),
                        );
                        Value::Object(o)
                    }
                    None => Value::Null,
                }
            };
            s.as_object_mut()
                .expect("share object")
                .insert("sharedBy".into(), lookup(by));
            s.as_object_mut()
                .expect("share object")
                .insert("sharedWith".into(), lookup(with));
            s
        })
        .collect())
}

/// Baris Share → JSON dengan urutan kolom schema.prisma (+ `sharedBy`/
/// `sharedWith` di akhir — hasil spread `{...s, sharedBy, sharedWith}`).
pub(crate) fn share_json(row: &sqlx::sqlite::SqliteRow) -> Value {
    let mut o = Map::new();
    o.insert("id".into(), json!(row.get::<String, _>("id")));
    o.insert(
        "shareableType".into(),
        json!(row.get::<String, _>("shareableType")),
    );
    o.insert(
        "shareableId".into(),
        json!(row.get::<String, _>("shareableId")),
    );
    o.insert(
        "sharedById".into(),
        json!(row.get::<String, _>("sharedById")),
    );
    o.insert(
        "sharedWithId".into(),
        row.get::<Option<String>, _>("sharedWithId")
            .map_or(Value::Null, |v| json!(v)),
    );
    o.insert(
        "sharedWithGroupId".into(),
        row.get::<Option<String>, _>("sharedWithGroupId")
            .map_or(Value::Null, |v| json!(v)),
    );
    o.insert(
        "shareToken".into(),
        row.get::<Option<String>, _>("shareToken")
            .map_or(Value::Null, |v| json!(v)),
    );
    o.insert(
        "visibility".into(),
        json!(row.get::<String, _>("visibility")),
    );
    o.insert(
        "permission".into(),
        json!(row.get::<String, _>("permission")),
    );
    o.insert(
        "passwordHash".into(),
        row.get::<Option<String>, _>("passwordHash")
            .map_or(Value::Null, |v| json!(v)),
    );
    o.insert(
        "maxViews".into(),
        row.get::<Option<i64>, _>("maxViews")
            .map_or(Value::Null, |v| json!(v)),
    );
    o.insert("viewCount".into(), json!(row.get::<i64, _>("viewCount")));
    o.insert(
        "allowDownload".into(),
        json!(row.get::<bool, _>("allowDownload")),
    );
    o.insert(
        "revokedAt".into(),
        row.get::<Option<String>, _>("revokedAt")
            .map_or(Value::Null, |v| json!(dt_to_iso(&v))),
    );
    o.insert(
        "expiresAt".into(),
        row.get::<Option<String>, _>("expiresAt")
            .map_or(Value::Null, |v| json!(dt_to_iso(&v))),
    );
    o.insert(
        "recipientRemovedAt".into(),
        row.get::<Option<String>, _>("recipientRemovedAt")
            .map_or(Value::Null, |v| json!(dt_to_iso(&v))),
    );
    o.insert(
        "createdAt".into(),
        json!(dt_to_iso(&row.get::<String, _>("createdAt"))),
    );
    o.insert(
        "updatedAt".into(),
        json!(dt_to_iso(&row.get::<String, _>("updatedAt"))),
    );
    Value::Object(o)
}

/// `GET /api/share?fileId=&folderId=&noteId=`
pub async fn list(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Query(q): Query<ListQuery>,
) -> ApiResult<Json<Value>> {
    if q.note_id.is_some() {
        return Err(ApiError::gone(
            "Notes moved to Ravaa-Note service (port 3003)",
        ));
    }

    // WHERE (sharedById = user) OR (sharedWithId = user AND recipientRemovedAt IS NULL)
    let mut sql = String::from(
        "SELECT * FROM Share WHERE \
         (sharedById = ? OR (sharedWithId = ? AND recipientRemovedAt IS NULL))",
    );
    let mut binds: Vec<String> = vec![user.id.clone(), user.id.clone()];
    if let Some(fid) = q.file_id.filter(|s| !s.is_empty()) {
        sql.push_str(" AND shareableType = 'file' AND shareableId = ?");
        binds.push(fid);
    } else if let Some(fid) = q.folder_id.filter(|s| !s.is_empty()) {
        sql.push_str(" AND shareableType = 'folder' AND shareableId = ?");
        binds.push(fid);
    }
    sql.push_str(" ORDER BY createdAt DESC");

    let mut query = sqlx::query(&sql);
    for b in &binds {
        query = query.bind(b);
    }
    let rows = query.fetch_all(&state.db).await.map_err(ApiError::Sqlx)?;

    let shares: Vec<Value> = rows.iter().map(share_json).collect();
    let shares = attach_users(&state, shares).await?;
    Ok(Json(
        json!({ "success": true, "data": { "shares": shares } }),
    ))
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct ListQuery {
    #[serde(rename = "fileId")]
    file_id: Option<String>,
    #[serde(rename = "folderId")]
    folder_id: Option<String>,
    #[serde(rename = "noteId")]
    note_id: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct CreateBody {
    #[serde(rename = "fileId")]
    file_id: Option<String>,
    #[serde(rename = "folderId")]
    folder_id: Option<String>,
    email: Option<String>,
    #[serde(rename = "groupId")]
    group_id: Option<String>,
    #[serde(rename = "groupName")]
    group_name: Option<String>,
    permission: Option<String>,
}

fn default_permission() -> String {
    "view".to_string()
}

/// `POST /api/share`
pub async fn create(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Json(body): Json<CreateBody>,
) -> ApiResult<Json<Value>> {
    // Truthiness JS: string kosong = absen.
    let file_id = body.file_id.filter(|s| !s.is_empty());
    let folder_id = body.folder_id.filter(|s| !s.is_empty());
    let email = body.email.filter(|s| !s.is_empty());
    let group_id = body.group_id.filter(|s| !s.is_empty());
    let group_name = body.group_name.filter(|s| !s.is_empty());
    let permission = body
        .permission
        .filter(|s| !s.is_empty())
        .unwrap_or_else(default_permission);

    if !["view", "comment", "edit"].contains(&permission.as_str()) {
        return Err(ApiError::bad_request(
            "Invalid permission — must be view, comment, or edit",
        ));
    }
    if file_id.is_none() && folder_id.is_none() {
        return Err(ApiError::bad_request("fileId or folderId required"));
    }

    let (shareable_type, shareable_id) = if let Some(fid) = file_id {
        let row = sqlx::query("SELECT ownerId FROM File WHERE id = ?")
            .bind(&fid)
            .fetch_optional(&state.db)
            .await
            .map_err(ApiError::Sqlx)?;
        match row {
            Some(r) if r.get::<String, _>("ownerId") == user.id => ("file", fid),
            _ => return Err(ApiError::forbidden("Access denied")),
        }
    } else if let Some(fid) = folder_id {
        let row = sqlx::query("SELECT ownerId FROM Folder WHERE id = ?")
            .bind(&fid)
            .fetch_optional(&state.db)
            .await
            .map_err(ApiError::Sqlx)?;
        match row {
            Some(r) if r.get::<String, _>("ownerId") == user.id => ("folder", fid),
            _ => return Err(ApiError::forbidden("Access denied")),
        }
    } else {
        return Err(ApiError::gone("Notes moved to Ravaa-Note service"));
    };

    // Share with user by email
    if let Some(ref email) = email {
        let row = sqlx::query("SELECT id FROM User WHERE email = ?")
            .bind(email)
            .fetch_optional(&state.db)
            .await
            .map_err(ApiError::Sqlx)?;
        let Some(target) = row else {
            return Err(ApiError::not_found("User not found"));
        };
        let target_id = target.get::<String, _>("id");
        if target_id == user.id {
            return Err(ApiError::bad_request("Cannot share with yourself"));
        }

        let existing = sqlx::query(
            "SELECT id FROM Share WHERE shareableType = ? AND shareableId = ? \
             AND sharedWithId = ? LIMIT 1",
        )
        .bind(shareable_type)
        .bind(&shareable_id)
        .bind(&target_id)
        .fetch_optional(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;

        let share_id = if let Some(ex) = existing {
            let id = ex.get::<String, _>("id");
            sqlx::query(
                "UPDATE Share SET permission = ?, recipientRemovedAt = NULL, updatedAt = ? \
                 WHERE id = ?",
            )
            .bind(&permission)
            .bind(db::prisma_now())
            .bind(&id)
            .execute(&state.db)
            .await
            .map_err(ApiError::Sqlx)?;
            id
        } else {
            let id = util::new_id();
            let now = db::prisma_now();
            sqlx::query(
                "INSERT INTO Share (id, shareableType, shareableId, sharedById, sharedWithId, \
                 permission, createdAt, updatedAt) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(&id)
            .bind(shareable_type)
            .bind(&shareable_id)
            .bind(&user.id)
            .bind(&target_id)
            .bind(&permission)
            .bind(&now)
            .bind(&now)
            .execute(&state.db)
            .await
            .map_err(ApiError::Sqlx)?;
            id
        };
        return finish_create(&state, &share_id).await;
    }

    // Share with group
    if group_id.is_some() || group_name.is_some() {
        let group = if let Some(ref gid) = group_id {
            sqlx::query("SELECT id FROM \"Group\" WHERE id = ?")
                .bind(gid)
                .fetch_optional(&state.db)
                .await
                .map_err(ApiError::Sqlx)?
        } else {
            sqlx::query("SELECT id FROM \"Group\" WHERE name = ?")
                .bind(group_name.as_deref().unwrap_or(""))
                .fetch_optional(&state.db)
                .await
                .map_err(ApiError::Sqlx)?
        };
        let Some(group) = group else {
            return Err(ApiError::not_found("Group not found"));
        };
        let gid = group.get::<String, _>("id");

        let existing = sqlx::query(
            "SELECT id FROM Share WHERE shareableType = ? AND shareableId = ? \
             AND sharedWithGroupId = ? LIMIT 1",
        )
        .bind(shareable_type)
        .bind(&shareable_id)
        .bind(&gid)
        .fetch_optional(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;

        let share_id = if let Some(ex) = existing {
            let id = ex.get::<String, _>("id");
            sqlx::query("UPDATE Share SET permission = ?, updatedAt = ? WHERE id = ?")
                .bind(&permission)
                .bind(db::prisma_now())
                .bind(&id)
                .execute(&state.db)
                .await
                .map_err(ApiError::Sqlx)?;
            id
        } else {
            let id = util::new_id();
            let now = db::prisma_now();
            sqlx::query(
                "INSERT INTO Share (id, shareableType, shareableId, sharedById, \
                 sharedWithGroupId, permission, createdAt, updatedAt) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(&id)
            .bind(shareable_type)
            .bind(&shareable_id)
            .bind(&user.id)
            .bind(&gid)
            .bind(&permission)
            .bind(&now)
            .bind(&now)
            .execute(&state.db)
            .await
            .map_err(ApiError::Sqlx)?;
            id
        };
        return finish_create(&state, &share_id).await;
    }

    // Generate share link — `crypto.randomBytes(16).toString("hex")` (32 char).
    let mut bytes = [0u8; 16];
    rand::RngCore::fill_bytes(&mut rand::rng(), &mut bytes);
    let share_token: String = bytes.iter().map(|b| format!("{b:02x}")).collect();

    let id = util::new_id();
    let now = db::prisma_now();
    sqlx::query(
        "INSERT INTO Share (id, shareableType, shareableId, sharedById, shareToken, \
         permission, createdAt, updatedAt) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(shareable_type)
    .bind(&shareable_id)
    .bind(&user.id)
    .bind(&share_token)
    .bind(&permission)
    .bind(&now)
    .bind(&now)
    .execute(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;

    finish_create(&state, &id).await
}

/// SELECT baris share + attachUsers + balas `{success:true,data:{share}}`.
async fn finish_create(state: &AppState, share_id: &str) -> ApiResult<Json<Value>> {
    let row = sqlx::query("SELECT * FROM Share WHERE id = ?")
        .bind(share_id)
        .fetch_one(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
    let share = share_json(&row);
    let shares = attach_users(state, vec![share]).await?;
    Ok(Json(
        json!({ "success": true, "data": { "share": shares[0] } }),
    ))
}

/// `DELETE /api/share/{shareId}`
pub async fn remove(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(share_id): Path<String>,
) -> ApiResult<Json<Value>> {
    let row = sqlx::query(
        "SELECT sharedById, visibility, shareToken, sharedWithId FROM Share WHERE id = ?",
    )
    .bind(&share_id)
    .fetch_optional(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;
    let Some(row) = row else {
        return Err(ApiError::not_found("Share not found"));
    };
    if row.get::<String, _>("sharedById") != user.id {
        return Err(ApiError::forbidden("Access denied"));
    }

    let visibility = row.get::<String, _>("visibility");
    let share_token: Option<String> = row.get("shareToken");
    let shared_with_id: Option<String> = row.get("sharedWithId");

    // Home 3-Level: LINK → soft revoke (set revokedAt), lainnya → delete.
    if visibility == "LINK" || (share_token.is_some() && shared_with_id.is_none()) {
        sqlx::query("UPDATE Share SET revokedAt = ?, updatedAt = ? WHERE id = ?")
            .bind(db::prisma_now())
            .bind(db::prisma_now())
            .bind(&share_id)
            .execute(&state.db)
            .await
            .map_err(ApiError::Sqlx)?;
    } else {
        sqlx::query("DELETE FROM Share WHERE id = ?")
            .bind(&share_id)
            .execute(&state.db)
            .await
            .map_err(ApiError::Sqlx)?;
    }

    // Quirk: response tanpa `data`/`message`.
    Ok(Json(json!({ "success": true })))
}

/// `POST /api/share/bulk-remove`
pub async fn bulk_remove(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Json(body): Json<BulkRemoveBody>,
) -> ApiResult<Json<Value>> {
    let file_ids: Vec<String> = body.file_ids.unwrap_or_default();
    let folder_ids: Vec<String> = body.folder_ids.unwrap_or_default();

    if file_ids.is_empty() && folder_ids.is_empty() {
        return Err(ApiError::bad_request("No items provided"));
    }

    let mut clauses: Vec<String> = Vec::new();
    let mut binds: Vec<String> = Vec::new();
    if !file_ids.is_empty() {
        let ph = (0..file_ids.len())
            .map(|_| "?")
            .collect::<Vec<_>>()
            .join(", ");
        clauses.push(format!(
            "(shareableType = 'file' AND shareableId IN ({ph}))"
        ));
        binds.extend(file_ids);
    }
    if !folder_ids.is_empty() {
        let ph = (0..folder_ids.len())
            .map(|_| "?")
            .collect::<Vec<_>>()
            .join(", ");
        clauses.push(format!(
            "(shareableType = 'folder' AND shareableId IN ({ph}))"
        ));
        binds.extend(folder_ids);
    }

    let sql = format!(
        "UPDATE Share SET recipientRemovedAt = ?, updatedAt = ? \
         WHERE sharedWithId = ? AND recipientRemovedAt IS NULL AND ({})",
        clauses.join(" OR ")
    );
    let mut query = sqlx::query(&sql)
        .bind(db::prisma_now())
        .bind(db::prisma_now())
        // Urutan `?` di teks: SET recipientRemovedAt, SET updatedAt,
        // WHERE sharedWithId, lalu id-id IN (...) → user.id sebelum binds.
        .bind(&user.id);
    for b in &binds {
        query = query.bind(b);
    }
    let result = query.execute(&state.db).await.map_err(ApiError::Sqlx)?;

    Ok(Json(
        json!({ "success": true, "data": { "removed": result.rows_affected() } }),
    ))
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct BulkRemoveBody {
    #[serde(rename = "fileIds")]
    file_ids: Option<Vec<String>>,
    #[serde(rename = "folderIds")]
    folder_ids: Option<Vec<String>>,
}

/// `GET /api/files/shared`
pub async fn shared_list(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> ApiResult<Json<Value>> {
    let shares = sqlx::query(
        "SELECT shareableType, shareableId FROM Share \
         WHERE sharedWithId = ? AND recipientRemovedAt IS NULL",
    )
    .bind(&user.id)
    .fetch_all(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;

    let mut file_share_ids: Vec<String> = Vec::new();
    let mut folder_share_ids: Vec<String> = Vec::new();
    for s in &shares {
        match s.get::<String, _>("shareableType").as_str() {
            "file" => file_share_ids.push(s.get::<String, _>("shareableId")),
            "folder" => folder_share_ids.push(s.get::<String, _>("shareableId")),
            _ => {}
        }
    }

    // Files shared directly (id IN (...) AND isTrashed = false)
    let mut shared_files_raw: Vec<Value> = Vec::new();
    if !file_share_ids.is_empty() {
        let ph = (0..file_share_ids.len())
            .map(|_| "?")
            .collect::<Vec<_>>()
            .join(", ");
        let sql = format!("SELECT * FROM File WHERE id IN ({ph}) AND isTrashed = false");
        let mut query = sqlx::query(&sql);
        for id in &file_share_ids {
            query = query.bind(id);
        }
        let rows = query.fetch_all(&state.db).await.map_err(ApiError::Sqlx)?;
        shared_files_raw = rows.iter().map(file_json).collect();
    }

    // Folders shared (id IN (...) AND isTrashed = false) + jumlah files
    // non-trashed sebagai `_count.files`.
    let mut shared_folders: Vec<Value> = Vec::new();
    let mut shared_folder_ids: Vec<String> = Vec::new();
    if !folder_share_ids.is_empty() {
        let ph = (0..folder_share_ids.len())
            .map(|_| "?")
            .collect::<Vec<_>>()
            .join(", ");
        let sql = format!("SELECT * FROM Folder WHERE id IN ({ph}) AND isTrashed = false");
        let mut query = sqlx::query(&sql);
        for id in &folder_share_ids {
            query = query.bind(id);
        }
        let rows = query.fetch_all(&state.db).await.map_err(ApiError::Sqlx)?;
        for row in &rows {
            let folder_id = row.get::<String, _>("id");
            let count_row = sqlx::query(
                "SELECT COUNT(*) AS n FROM File WHERE folderId = ? AND isTrashed = false",
            )
            .bind(&folder_id)
            .fetch_one(&state.db)
            .await
            .map_err(ApiError::Sqlx)?;
            let n = count_row.get::<i64, _>("n");
            let mut o = Map::new();
            o.insert("id".into(), json!(folder_id));
            o.insert("name".into(), json!(row.get::<String, _>("name")));
            o.insert(
                "createdAt".into(),
                json!(dt_to_iso(&row.get::<String, _>("createdAt"))),
            );
            o.insert("_count".into(), json!({ "files": n, "children": 0 }));
            shared_folders.push(Value::Object(o));
            shared_folder_ids.push(row.get::<String, _>("id"));
        }
    }

    // File dalam folder-share tidak boleh tampil dua kali.
    let shared_files: Vec<Value> = shared_files_raw
        .into_iter()
        .filter(|f| {
            f.get("folderId")
                .and_then(|v| v.as_str())
                .map(|fid| !shared_folder_ids.iter().any(|x| x == fid))
                .unwrap_or(true)
        })
        .collect();

    Ok(Json(json!({
        "success": true,
        "data": { "files": shared_files, "folders": shared_folders },
    })))
}
