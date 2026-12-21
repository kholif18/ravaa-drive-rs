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
use std::collections::HashMap;

use crate::auth::AuthUser;
use crate::db;
use crate::error::{ApiError, ApiResult};
#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
use crate::files::serialize::dt_to_iso;
use crate::files::serialize::file_json;
#[cfg(feature = "postgres")]
use crate::files::serialize::pg_dt_str;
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
        let row = sqlx::query(if cfg!(feature = "postgres") {
            "SELECT \"id\", \"fullName\", \"email\" FROM \"User\" WHERE \"id\" = $1"
        } else {
            "SELECT id, fullName, email FROM User WHERE id = ?"
        })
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
            if let Some(o) = s.as_object_mut() {
                o.insert("sharedBy".into(), lookup(by));
                o.insert("sharedWith".into(), lookup(with));
            }
            s
        })
        .collect())
}

/// `attachItems` — resolve nama item (`item`) + nama grup (`group`) per
/// share untuk halaman My Shares. Aditif: kunci baru di akhir objek,
/// `null` bila item sudah terhapus permanen / share bukan ke grup.
/// Item file membawa `mimeType` + `fileSize` (string) untuk ikon UI.
async fn attach_items(state: &AppState, shares: Vec<Value>) -> ApiResult<Vec<Value>> {
    let pg = cfg!(feature = "postgres");
    let mut file_ids: Vec<String> = Vec::new();
    let mut folder_ids: Vec<String> = Vec::new();
    let mut group_ids: Vec<String> = Vec::new();
    for s in &shares {
        match s.get("shareableType").and_then(|v| v.as_str()) {
            Some("file") => {
                if let Some(id) = s.get("shareableId").and_then(|v| v.as_str()) {
                    if !file_ids.iter().any(|i| i == id) {
                        file_ids.push(id.to_string());
                    }
                }
            }
            Some("folder") => {
                if let Some(id) = s.get("shareableId").and_then(|v| v.as_str()) {
                    if !folder_ids.iter().any(|i| i == id) {
                        folder_ids.push(id.to_string());
                    }
                }
            }
            _ => {}
        }
        if let Some(gid) = s.get("sharedWithGroupId").and_then(|v| v.as_str()) {
            if !group_ids.iter().any(|i| i == gid) {
                group_ids.push(gid.to_string());
            }
        }
    }

    let mut items: HashMap<String, Value> = HashMap::new();
    for id in &file_ids {
        let row = sqlx::query(if pg {
            "SELECT \"id\", \"name\", \"ownerId\", \"mimeType\", \"fileSize\" FROM \"File\" WHERE \"id\" = $1"
        } else {
            "SELECT id, name, ownerId, mimeType, fileSize FROM File WHERE id = ?"
        })
        .bind(id)
        .fetch_optional(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
        if let Some(r) = row {
            items.insert(
                id.clone(),
                json!({
                    "id": r.get::<String, _>("id"),
                    "name": r.get::<String, _>("name"),
                    "type": "file",
                    "ownerId": r.get::<String, _>("ownerId"),
                    "mimeType": r.get::<String, _>("mimeType"),
                    "fileSize": r.get::<i64, _>("fileSize").to_string(),
                }),
            );
        }
    }
    for id in &folder_ids {
        let row = sqlx::query(if pg {
            "SELECT \"id\", \"name\", \"ownerId\" FROM \"Folder\" WHERE \"id\" = $1"
        } else {
            "SELECT id, name, ownerId FROM Folder WHERE id = ?"
        })
        .bind(id)
        .fetch_optional(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
        if let Some(r) = row {
            items.insert(
                id.clone(),
                json!({
                    "id": r.get::<String, _>("id"),
                    "name": r.get::<String, _>("name"),
                    "type": "folder",
                    "ownerId": r.get::<String, _>("ownerId"),
                }),
            );
        }
    }

    let mut groups: HashMap<String, Value> = HashMap::new();
    for id in &group_ids {
        let row = sqlx::query(if pg {
            "SELECT \"id\", \"name\" FROM \"Group\" WHERE \"id\" = $1"
        } else {
            "SELECT id, name FROM \"Group\" WHERE id = ?"
        })
        .bind(id)
        .fetch_optional(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
        if let Some(r) = row {
            groups.insert(
                id.clone(),
                json!({
                    "id": r.get::<String, _>("id"),
                    "name": r.get::<String, _>("name"),
                }),
            );
        }
    }

    Ok(shares
        .into_iter()
        .map(|mut s| {
            let item_id = s
                .get("shareableId")
                .and_then(|v| v.as_str())
                .map(|v| v.to_string());
            let item = item_id
                .as_ref()
                .and_then(|id| items.get(id))
                .cloned()
                .unwrap_or(Value::Null);
            let group_id = s
                .get("sharedWithGroupId")
                .and_then(|v| v.as_str())
                .map(|v| v.to_string());
            let group = group_id
                .as_ref()
                .and_then(|id| groups.get(id))
                .cloned()
                .unwrap_or(Value::Null);
            if let Some(o) = s.as_object_mut() {
                o.insert("item".into(), item);
                o.insert("group".into(), group);
            }
            s
        })
        .collect())
}

/// Penanda visual shared untuk listing file/folder: sisipkan
/// `"shared": true` + `"shareTypes": [...]` (`link`/`user`/`group`) ke
/// item yang punya share AKTIF dan melibatkan pengguna sesi ini
/// (dibuat olehnya, dikirim ke dia, atau ke grupnya). Satu query batch
/// untuk seluruh halaman (hindari N+1). Item tanpa share tidak diubah.
pub(crate) async fn attach_share_marks(
    state: &AppState,
    user_id: &str,
    files: &mut [Value],
    folders: &mut [Value],
) -> ApiResult<()> {
    let mut keys: Vec<(String, String)> = Vec::new();
    {
        let mut push_ids = |kind: &str, items: &[Value]| {
            for item in items.iter() {
                if let Some(id) = item.get("id").and_then(|v| v.as_str()) {
                    let key = (kind.to_string(), id.to_string());
                    if !keys.contains(&key) {
                        keys.push(key);
                    }
                }
            }
        };
        push_ids("file", files);
        push_ids("folder", folders);
    }
    if keys.is_empty() {
        return Ok(());
    }
    let pg = cfg!(feature = "postgres");

    let group_rows = sqlx::query(if pg {
        "SELECT \"groupId\" FROM \"GroupMember\" WHERE \"userId\" = $1"
    } else {
        "SELECT groupId FROM GroupMember WHERE userId = ?"
    })
    .bind(user_id)
    .fetch_all(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;
    let my_groups: Vec<String> = group_rows
        .iter()
        .map(|r| r.get::<String, _>("groupId"))
        .collect();

    let ids: Vec<String> = keys.iter().map(|(_, id)| id.clone()).collect();
    let placeholders = if pg {
        (1..=ids.len())
            .map(|i| format!("${i}"))
            .collect::<Vec<_>>()
            .join(", ")
    } else {
        vec!["?"; ids.len()].join(", ")
    };
    let sql = if pg {
        format!(
            "SELECT \"shareableType\", \"shareableId\", \"sharedById\", \"sharedWithId\", \
             \"sharedWithGroupId\", \"shareToken\", \"revokedAt\", \"expiresAt\", \"recipientRemovedAt\" \
             FROM \"Share\" WHERE \"shareableId\" IN ({placeholders})"
        )
    } else {
        format!(
            "SELECT shareableType, shareableId, sharedById, sharedWithId, \
             sharedWithGroupId, shareToken, revokedAt, expiresAt, recipientRemovedAt \
             FROM Share WHERE shareableId IN ({placeholders})"
        )
    };
    let mut query = sqlx::query(&sql);
    for id in &ids {
        query = query.bind(id);
    }
    let rows = query.fetch_all(&state.db).await.map_err(ApiError::Sqlx)?;

    let now = chrono::Utc::now();
    let mut marks: HashMap<(String, String), Vec<String>> = HashMap::new();
    for r in &rows {
        let dt_of = |col: &str| -> Option<chrono::DateTime<chrono::Utc>> {
            if pg {
                r.try_get::<Option<chrono::DateTime<chrono::Utc>>, _>(col)
                    .ok()
                    .flatten()
            } else {
                r.try_get::<Option<String>, _>(col)
                    .ok()
                    .flatten()
                    .and_then(|s| crate::db::parse_dt(&s))
            }
        };
        if dt_of("revokedAt").is_some() {
            continue;
        }
        if let Some(exp) = dt_of("expiresAt") {
            if exp <= now {
                continue;
            }
        }
        let shared_by = r
            .try_get::<Option<String>, _>("sharedById")
            .ok()
            .flatten()
            .unwrap_or_default();
        let shared_with = r
            .try_get::<Option<String>, _>("sharedWithId")
            .ok()
            .flatten();
        let shared_group = r
            .try_get::<Option<String>, _>("sharedWithGroupId")
            .ok()
            .flatten();
        let involves = shared_by == user_id
            || (shared_with.as_deref() == Some(user_id) && dt_of("recipientRemovedAt").is_none())
            || shared_group
                .as_ref()
                .map(|g| my_groups.contains(g))
                .unwrap_or(false);
        if !involves {
            continue;
        }
        let kind = if shared_group.is_some() {
            "group"
        } else if shared_with.is_none()
            && r.try_get::<Option<String>, _>("shareToken")
                .ok()
                .flatten()
                .is_some()
        {
            "link"
        } else {
            "user"
        };
        let key = (
            r.get::<String, _>("shareableType"),
            r.get::<String, _>("shareableId"),
        );
        let entry = marks.entry(key).or_default();
        if !entry.iter().any(|k| k == kind) {
            entry.push(kind.to_string());
        }
    }
    if marks.is_empty() {
        return Ok(());
    }

    let apply =
        |items: &mut [Value], kind: &str, marks: &HashMap<(String, String), Vec<String>>| {
            for item in items.iter_mut() {
                let Some(id) = item
                    .get("id")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string())
                else {
                    continue;
                };
                let Some(types) = marks.get(&(kind.to_string(), id)) else {
                    continue;
                };
                let mut sorted = types.clone();
                sorted.sort();
                if let Some(o) = item.as_object_mut() {
                    o.insert("shared".into(), json!(true));
                    o.insert("shareTypes".into(), json!(sorted));
                }
            }
        };
    apply(files, "file", &marks);
    apply(folders, "folder", &marks);
    Ok(())
}

/// Baris Share → JSON dengan urutan kolom schema.prisma (+ `sharedBy`/
/// `sharedWith` di akhir — hasil spread `{...s, sharedBy, sharedWith}`).
/// Share columns: 0=id, 1=shareableType, 2=shareableId, 3=sharedById, 4=sharedWithId,
/// 5=sharedWithGroupId, 6=shareToken, 7=visibility, 8=permission, 9=passwordHash,
/// 10=maxViews, 11=viewCount, 12=allowDownload, 13=revokedAt, 14=expiresAt,
/// 15=recipientRemovedAt, 16=createdAt, 17=updatedAt
#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
pub(crate) fn share_json(row: &sqlx::sqlite::SqliteRow) -> Value {
    let mut o = Map::new();
    o.insert("id".into(), json!(row.get::<String, _>(0)));
    o.insert("shareableType".into(), json!(row.get::<String, _>(1)));
    o.insert("shareableId".into(), json!(row.get::<String, _>(2)));
    o.insert("sharedById".into(), json!(row.get::<String, _>(3)));
    o.insert(
        "sharedWithId".into(),
        row.get::<Option<String>, _>(4)
            .map_or(Value::Null, |v| json!(v)),
    );
    o.insert(
        "sharedWithGroupId".into(),
        row.get::<Option<String>, _>(5)
            .map_or(Value::Null, |v| json!(v)),
    );
    o.insert(
        "shareToken".into(),
        row.get::<Option<String>, _>(6)
            .map_or(Value::Null, |v| json!(v)),
    );
    o.insert("visibility".into(), json!(row.get::<String, _>(7)));
    o.insert("permission".into(), json!(row.get::<String, _>(8)));
    o.insert(
        "passwordHash".into(),
        row.get::<Option<String>, _>(9)
            .map_or(Value::Null, |v| json!(v)),
    );
    o.insert(
        "maxViews".into(),
        row.get::<Option<i64>, _>(10)
            .map_or(Value::Null, |v| json!(v)),
    );
    o.insert("viewCount".into(), json!(row.get::<i64, _>(11)));
    o.insert("allowDownload".into(), json!(row.get::<bool, _>(12)));
    o.insert(
        "revokedAt".into(),
        row.get::<Option<String>, _>(13)
            .map_or(Value::Null, |v| json!(dt_to_iso(&v))),
    );
    o.insert(
        "expiresAt".into(),
        row.get::<Option<String>, _>(14)
            .map_or(Value::Null, |v| json!(dt_to_iso(&v))),
    );
    o.insert(
        "recipientRemovedAt".into(),
        row.get::<Option<String>, _>(15)
            .map_or(Value::Null, |v| json!(dt_to_iso(&v))),
    );
    o.insert(
        "createdAt".into(),
        json!(dt_to_iso(&row.get::<String, _>(16))),
    );
    o.insert(
        "updatedAt".into(),
        json!(dt_to_iso(&row.get::<String, _>(17))),
    );
    Value::Object(o)
}

#[cfg(feature = "postgres")]
pub(crate) fn share_json(row: &sqlx::postgres::PgRow) -> Value {
    // Kolom TIMESTAMPTZ di-decode sebagai DateTime (bukan String).
    fn dt(r: &sqlx::postgres::PgRow, i: usize) -> Value {
        match r.try_get::<Option<chrono::DateTime<chrono::Utc>>, _>(i) {
            Ok(Some(v)) => json!(pg_dt_str(v)),
            _ => Value::Null,
        }
    }
    let mut o = Map::new();
    o.insert("id".into(), json!(row.get::<String, _>(0)));
    o.insert("shareableType".into(), json!(row.get::<String, _>(1)));
    o.insert("shareableId".into(), json!(row.get::<String, _>(2)));
    o.insert("sharedById".into(), json!(row.get::<String, _>(3)));
    o.insert(
        "sharedWithId".into(),
        row.get::<Option<String>, _>(4)
            .map_or(Value::Null, |v| json!(v)),
    );
    o.insert(
        "sharedWithGroupId".into(),
        row.get::<Option<String>, _>(5)
            .map_or(Value::Null, |v| json!(v)),
    );
    o.insert(
        "shareToken".into(),
        row.get::<Option<String>, _>(6)
            .map_or(Value::Null, |v| json!(v)),
    );
    o.insert("visibility".into(), json!(row.get::<String, _>(7)));
    o.insert("permission".into(), json!(row.get::<String, _>(8)));
    o.insert(
        "passwordHash".into(),
        row.get::<Option<String>, _>(9)
            .map_or(Value::Null, |v| json!(v)),
    );
    o.insert(
        "maxViews".into(),
        row.get::<Option<i64>, _>(10)
            .map_or(Value::Null, |v| json!(v)),
    );
    o.insert("viewCount".into(), json!(row.get::<i64, _>(11)));
    o.insert("allowDownload".into(), json!(row.get::<bool, _>(12)));
    o.insert("revokedAt".into(), dt(row, 13));
    o.insert("expiresAt".into(), dt(row, 14));
    o.insert("recipientRemovedAt".into(), dt(row, 15));
    o.insert("createdAt".into(), dt(row, 16));
    o.insert("updatedAt".into(), dt(row, 17));
    Value::Object(o)
}

/// `createdAt` baris → JSON: SQLite menyimpan TEXT, PostgreSQL TIMESTAMPTZ.
#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
fn created_at_json(row: &sqlx::sqlite::SqliteRow) -> Value {
    json!(dt_to_iso(&row.get::<String, _>("createdAt")))
}

#[cfg(feature = "postgres")]
fn created_at_json(row: &sqlx::postgres::PgRow) -> Value {
    match row.try_get::<Option<chrono::DateTime<chrono::Utc>>, _>("createdAt") {
        Ok(Some(dt)) => json!(pg_dt_str(dt)),
        _ => Value::Null,
    }
}

/// `GET /api/share?fileId=&folderId=&noteId=`
#[utoipa::path(
    get,
    path = "/api/share",
    tag = "share",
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
    if q.note_id.is_some() {
        return Err(ApiError::gone(
            "Notes moved to Ravaa-Note service (port 3003)",
        ));
    }

    // Arah list (ekstensi My Shares, kompatibel): tanpa `scope` perilaku
    // lama dipertahankan — (sharedById = user) OR (sharedWithId = user AND
    // recipientRemovedAt IS NULL) — dipakai share-dialog per item.
    // `scope=mine` → hanya yang saya bagikan (sharedById = user);
    // `scope=with-me` → hanya yang dibagikan ke saya.
    let pg = cfg!(feature = "postgres");
    let scope = q.scope.as_deref().unwrap_or("");
    let mut binds: Vec<String> = Vec::new();
    let mut sql = String::from("SELECT * FROM ");
    sql.push_str(if pg {
        "\"Share\" WHERE "
    } else {
        "Share WHERE "
    });
    match scope {
        "mine" => {
            binds.push(user.id.clone());
            // Tab Aktif di My Shares: yang sudah direvoke disembunyikan
            // (link di-revoke secara soft → barisnya masih ada).
            sql.push_str(if pg {
                "\"sharedById\" = $1 AND \"revokedAt\" IS NULL"
            } else {
                "sharedById = ? AND revokedAt IS NULL"
            });
        }
        "mine-revoked" => {
            binds.push(user.id.clone());
            // Tab Revoked di My Shares: khusus riwayat yang sudah dicabut.
            sql.push_str(if pg {
                "\"sharedById\" = $1 AND \"revokedAt\" IS NOT NULL"
            } else {
                "sharedById = ? AND revokedAt IS NOT NULL"
            });
        }
        "with-me" => {
            binds.push(user.id.clone());
            sql.push_str(if pg {
                "\"sharedWithId\" = $1 AND \"recipientRemovedAt\" IS NULL"
            } else {
                "sharedWithId = ? AND recipientRemovedAt IS NULL"
            });
        }
        _ => {
            binds.push(user.id.clone());
            binds.push(user.id.clone());
            sql.push_str(if pg {
                "(\"sharedById\" = $1 OR (\"sharedWithId\" = $2 AND \"recipientRemovedAt\" IS NULL))"
            } else {
                "(sharedById = ? OR (sharedWithId = ? AND recipientRemovedAt IS NULL))"
            });
        }
    }
    let mut n = binds.len();
    if let Some(fid) = q.file_id.filter(|s| !s.is_empty()) {
        n += 1;
        sql.push_str(&if pg {
            format!(" AND \"shareableType\" = 'file' AND \"shareableId\" = ${n}")
        } else {
            " AND shareableType = 'file' AND shareableId = ?".to_string()
        });
        binds.push(fid);
    } else if let Some(fid) = q.folder_id.filter(|s| !s.is_empty()) {
        n += 1;
        sql.push_str(&if pg {
            format!(" AND \"shareableType\" = 'folder' AND \"shareableId\" = ${n}")
        } else {
            " AND shareableType = 'folder' AND shareableId = ?".to_string()
        });
        binds.push(fid);
    }
    sql.push_str(if pg {
        " ORDER BY \"createdAt\" DESC"
    } else {
        " ORDER BY createdAt DESC"
    });

    let mut query = sqlx::query(&sql);
    for b in &binds {
        query = query.bind(b);
    }
    let rows = query.fetch_all(&state.db).await.map_err(ApiError::Sqlx)?;

    let shares: Vec<Value> = rows.iter().map(share_json).collect();
    let shares = attach_users(&state, shares).await?;
    // Enrichment aditif untuk halaman My Shares: nama item + nama grup.
    // share-dialog mengabaikan kunci baru ini.
    let shares = attach_items(&state, shares).await?;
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
    /// Arah list: `mine` (aktif) | `mine-revoked` | `with-me` (kosong = lama).
    scope: Option<String>,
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
#[utoipa::path(
    post,
    path = "/api/share",
    tag = "share",
    security(("ravaa_session" = [])),
    request_body = Value,
    responses(
        (status = 200, description = "Berhasil", body = Value),
        (status = 400, description = "Permintaan tidak valid", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
        (status = 404, description = "Tidak ditemukan", body = Value),
    )
)]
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
        let row = sqlx::query(if cfg!(feature = "postgres") {
            "SELECT \"ownerId\" FROM \"File\" WHERE \"id\" = $1"
        } else {
            "SELECT ownerId FROM File WHERE id = ?"
        })
        .bind(&fid)
        .fetch_optional(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
        match row {
            Some(r) if r.get::<String, _>("ownerId") == user.id => ("file", fid),
            _ => return Err(ApiError::forbidden("Access denied")),
        }
    } else if let Some(fid) = folder_id {
        let row = sqlx::query(if cfg!(feature = "postgres") {
            "SELECT \"ownerId\" FROM \"Folder\" WHERE \"id\" = $1"
        } else {
            "SELECT ownerId FROM Folder WHERE id = ?"
        })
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
        let row = sqlx::query(if cfg!(feature = "postgres") {
            "SELECT \"id\" FROM \"User\" WHERE \"email\" = $1"
        } else {
            "SELECT id FROM User WHERE email = ?"
        })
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

        let existing = sqlx::query(if cfg!(feature = "postgres") {
            "SELECT \"id\" FROM \"Share\" WHERE \"shareableType\" = $1 AND \"shareableId\" = $2 \
             AND \"sharedWithId\" = $3 LIMIT 1"
        } else {
            "SELECT id FROM Share WHERE shareableType = ? AND shareableId = ? \
             AND sharedWithId = ? LIMIT 1"
        })
        .bind(shareable_type)
        .bind(&shareable_id)
        .bind(&target_id)
        .fetch_optional(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;

        let share_id = if let Some(ex) = existing {
            let id = ex.get::<String, _>("id");
            sqlx::query(if cfg!(feature = "postgres") {
                "UPDATE \"Share\" SET \"permission\" = $1, \"recipientRemovedAt\" = NULL, \"updatedAt\" = $2::timestamptz \
                 WHERE \"id\" = $3"
            } else {
                "UPDATE Share SET permission = ?, recipientRemovedAt = NULL, updatedAt = ? \
                 WHERE id = ?"
            })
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
            sqlx::query(if cfg!(feature = "postgres") {
                "INSERT INTO \"Share\" (\"id\", \"shareableType\", \"shareableId\", \"sharedById\", \"sharedWithId\", \
                 \"permission\", \"createdAt\", \"updatedAt\") VALUES ($1, $2, $3, $4, $5, $6, $7::timestamptz, $8::timestamptz)"
            } else {
                "INSERT INTO Share (id, shareableType, shareableId, sharedById, sharedWithId, \
                 permission, createdAt, updatedAt) VALUES (?, ?, ?, ?, ?, ?, ?, ?)"
            })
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
            sqlx::query(if cfg!(feature = "postgres") {
                "SELECT \"id\" FROM \"Group\" WHERE \"id\" = $1"
            } else {
                "SELECT id FROM \"Group\" WHERE id = ?"
            })
            .bind(gid)
            .fetch_optional(&state.db)
            .await
            .map_err(ApiError::Sqlx)?
        } else {
            sqlx::query(if cfg!(feature = "postgres") {
                "SELECT \"id\" FROM \"Group\" WHERE \"name\" = $1"
            } else {
                "SELECT id FROM \"Group\" WHERE name = ?"
            })
            .bind(group_name.as_deref().unwrap_or(""))
            .fetch_optional(&state.db)
            .await
            .map_err(ApiError::Sqlx)?
        };
        let Some(group) = group else {
            return Err(ApiError::not_found("Group not found"));
        };
        let gid = group.get::<String, _>("id");

        let existing = sqlx::query(if cfg!(feature = "postgres") {
            "SELECT \"id\" FROM \"Share\" WHERE \"shareableType\" = $1 AND \"shareableId\" = $2 \
             AND \"sharedWithGroupId\" = $3 LIMIT 1"
        } else {
            "SELECT id FROM Share WHERE shareableType = ? AND shareableId = ? \
             AND sharedWithGroupId = ? LIMIT 1"
        })
        .bind(shareable_type)
        .bind(&shareable_id)
        .bind(&gid)
        .fetch_optional(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;

        let share_id = if let Some(ex) = existing {
            let id = ex.get::<String, _>("id");
            sqlx::query(if cfg!(feature = "postgres") {
                "UPDATE \"Share\" SET \"permission\" = $1, \"updatedAt\" = $2::timestamptz WHERE \"id\" = $3"
            } else {
                "UPDATE Share SET permission = ?, updatedAt = ? WHERE id = ?"
            })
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
            sqlx::query(if cfg!(feature = "postgres") {
                "INSERT INTO \"Share\" (\"id\", \"shareableType\", \"shareableId\", \"sharedById\", \
                 \"sharedWithGroupId\", \"permission\", \"createdAt\", \"updatedAt\") VALUES ($1, $2, $3, $4, $5, $6, $7::timestamptz, $8::timestamptz)"
            } else {
                "INSERT INTO Share (id, shareableType, shareableId, sharedById, \
                 sharedWithGroupId, permission, createdAt, updatedAt) VALUES (?, ?, ?, ?, ?, ?, ?, ?)"
            })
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
    sqlx::query(if cfg!(feature = "postgres") {
        "INSERT INTO \"Share\" (\"id\", \"shareableType\", \"shareableId\", \"sharedById\", \"shareToken\", \
         \"permission\", \"createdAt\", \"updatedAt\") VALUES ($1, $2, $3, $4, $5, $6, $7::timestamptz, $8::timestamptz)"
    } else {
        "INSERT INTO Share (id, shareableType, shareableId, sharedById, shareToken, \
         permission, createdAt, updatedAt) VALUES (?, ?, ?, ?, ?, ?, ?, ?)"
    })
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
    let row = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT * FROM \"Share\" WHERE \"id\" = $1"
    } else {
        "SELECT * FROM Share WHERE id = ?"
    })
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
#[utoipa::path(
    delete,
    path = "/api/share/{shareId}",
    tag = "share",
    security(("ravaa_session" = [])),
    responses(
        (status = 200, description = "Berhasil", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
        (status = 404, description = "Tidak ditemukan", body = Value),
    )
)]
pub async fn remove(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(share_id): Path<String>,
) -> ApiResult<Json<Value>> {
    let pg = cfg!(feature = "postgres");
    let row = sqlx::query(if pg {
        "SELECT \"sharedById\", \"visibility\", \"shareToken\", \"sharedWithId\", \"revokedAt\" FROM \"Share\" WHERE \"id\" = $1"
    } else {
        "SELECT sharedById, visibility, shareToken, sharedWithId, revokedAt FROM Share WHERE id = ?"
    })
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

    // Sudah direvoke sebelumnya (tab Revoked di My Shares): DELETE lagi
    // berarti hapus permanen dari riwayat — baris benar-benar dibuang.
    // (Masih satu jalur autentikasi pemilik; respons tetap tanpa data.)
    let already_revoked = if pg {
        row.try_get::<Option<chrono::DateTime<chrono::Utc>>, _>("revokedAt")
            .map(|v| v.is_some())
            .unwrap_or(false)
    } else {
        row.try_get::<Option<String>, _>("revokedAt")
            .map(|v| v.is_some())
            .unwrap_or(false)
    };
    if already_revoked {
        sqlx::query(if pg {
            "DELETE FROM \"Share\" WHERE \"id\" = $1"
        } else {
            "DELETE FROM Share WHERE id = ?"
        })
        .bind(&share_id)
        .execute(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
        return Ok(Json(json!({ "success": true })));
    }

    let visibility = row.get::<String, _>("visibility");
    let share_token: Option<String> = row.get("shareToken");
    let shared_with_id: Option<String> = row.get("sharedWithId");

    // Home 3-Level: LINK → soft revoke (set revokedAt), lainnya → delete.
    if visibility == "LINK" || (share_token.is_some() && shared_with_id.is_none()) {
        sqlx::query(if cfg!(feature = "postgres") {
            "UPDATE \"Share\" SET \"revokedAt\" = $1::timestamptz, \"updatedAt\" = $2::timestamptz WHERE \"id\" = $3"
        } else {
            "UPDATE Share SET revokedAt = ?, updatedAt = ? WHERE id = ?"
        })
            .bind(db::prisma_now())
            .bind(db::prisma_now())
            .bind(&share_id)
            .execute(&state.db)
            .await
            .map_err(ApiError::Sqlx)?;
    } else {
        sqlx::query(if cfg!(feature = "postgres") {
            "DELETE FROM \"Share\" WHERE \"id\" = $1"
        } else {
            "DELETE FROM Share WHERE id = ?"
        })
        .bind(&share_id)
        .execute(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
    }

    // Quirk: response tanpa `data`/`message`.
    Ok(Json(json!({ "success": true })))
}

// Body dibaca sebagai `Value` supaya `expiresAt` bisa dibedakan tiga
// keadaan: kunci absen (biarkan), `null` (hapus expiry), string (set) —
// `Option<Option<String>>` serde tidak membedakan null vs absen.

/// Normalisasi `expiresAt` dari client (RFC3339 atau tanggal `YYYY-MM-DD`
/// dari `<input type="date">` → akhir hari UTC) ke format Prisma.
fn normalize_expires(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    if let Some(dt) = db::parse_dt(raw) {
        return Some(dt.format("%Y-%m-%dT%H:%M:%S%.3f+00:00").to_string());
    }
    if let Ok(d) = chrono::NaiveDate::parse_from_str(raw, "%Y-%m-%d") {
        let dt = d.and_hms_opt(23, 59, 59)?;
        return Some(
            chrono::DateTime::<chrono::Utc>::from_naive_utc_and_offset(dt, chrono::Utc)
                .format("%Y-%m-%dT%H:%M:%S%.3f+00:00")
                .to_string(),
        );
    }
    None
}

/// `PATCH /api/share/{shareId}` — ubah permission & masa berlaku share.
/// Ekstensi baru untuk halaman My Shares (route lama tidak punya PATCH):
/// hanya pemilik (`sharedById`) yang boleh; share yang sudah direvoke
/// (link) ditolak 409. Field absen dibiarkan, `expiresAt: null` menghapus.
#[utoipa::path(
    patch,
    path = "/api/share/{shareId}",
    tag = "share",
    security(("ravaa_session" = [])),
    request_body = Value,
    responses(
        (status = 200, description = "Share diperbarui", body = Value),
        (status = 400, description = "Tidak ada field yang diubah / nilai tidak valid", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
        (status = 403, description = "Bukan pemilik share", body = Value),
        (status = 404, description = "Share tidak ditemukan", body = Value),
        (status = 409, description = "Share sudah direvoke", body = Value),
    )
)]
pub async fn update(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(share_id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<Json<Value>> {
    let permission: Option<String> = body
        .get("permission")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let has_expires_key = body
        .as_object()
        .map(|o| o.contains_key("expiresAt"))
        .unwrap_or(false);
    if permission.is_none() && !has_expires_key {
        return Err(ApiError::bad_request("Nothing to update"));
    }
    if let Some(p) = &permission {
        if !["view", "comment", "edit"].contains(&p.as_str()) {
            return Err(ApiError::bad_request(
                "Invalid permission — must be view, comment, or edit",
            ));
        }
    }
    // expiresAt: kunci absen = biarkan, null = hapus, string = set.
    let (exp_present, exp_value): (bool, Option<String>) = match body.get("expiresAt") {
        None => (false, None),
        Some(Value::Null) => (true, None),
        Some(v) => {
            let s = v
                .as_str()
                .ok_or_else(|| ApiError::bad_request("Invalid expiresAt"))?;
            let v =
                normalize_expires(s).ok_or_else(|| ApiError::bad_request("Invalid expiresAt"))?;
            (true, Some(v))
        }
    };

    let pg = cfg!(feature = "postgres");
    let row = sqlx::query(if pg {
        "SELECT \"sharedById\", \"revokedAt\" FROM \"Share\" WHERE \"id\" = $1"
    } else {
        "SELECT sharedById, revokedAt FROM Share WHERE id = ?"
    })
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
    let revoked = if pg {
        row.try_get::<Option<chrono::DateTime<chrono::Utc>>, _>("revokedAt")
            .map(|v| v.is_some())
            .unwrap_or(false)
    } else {
        row.try_get::<Option<String>, _>("revokedAt")
            .map(|v| v.is_some())
            .unwrap_or(false)
    };
    if revoked {
        return Err(ApiError::conflict("Share already revoked"));
    }

    let now = db::prisma_now();
    if pg {
        sqlx::query(
            "UPDATE \"Share\" SET \"permission\" = COALESCE($1, \"permission\"), \
             \"expiresAt\" = CASE WHEN $2 THEN $3::timestamptz ELSE \"expiresAt\" END, \
             \"updatedAt\" = $4::timestamptz WHERE \"id\" = $5",
        )
        .bind(permission.clone())
        .bind(exp_present)
        .bind(exp_value)
        .bind(&now)
        .bind(&share_id)
        .execute(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
    } else {
        sqlx::query(
            "UPDATE Share SET permission = COALESCE(?, permission), \
             expiresAt = CASE WHEN ? = 1 THEN ? ELSE expiresAt END, \
             updatedAt = ? WHERE id = ?",
        )
        .bind(permission.clone())
        .bind(if exp_present { 1i64 } else { 0i64 })
        .bind(exp_value)
        .bind(&now)
        .bind(&share_id)
        .execute(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
    }

    finish_create(&state, &share_id).await
}

/// `POST /api/share/bulk-remove`
#[utoipa::path(
    post,
    path = "/api/share/bulk-remove",
    tag = "share",
    security(("ravaa_session" = [])),
    request_body = Value,
    responses(
        (status = 200, description = "Berhasil", body = Value),
        (status = 400, description = "Permintaan tidak valid", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
    )
)]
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

    let pg = cfg!(feature = "postgres");
    let mut clauses: Vec<String> = Vec::new();
    let mut binds: Vec<String> = Vec::new();
    // Penomoran placeholder lintas-klausa (PG $n berurutan penuh).
    let mut n = 3usize; // $1,$2 = recipientRemovedAt & updatedAt, $3 = sharedWithId
    if !file_ids.is_empty() {
        let ph = if pg {
            (0..file_ids.len())
                .map(|_| {
                    n += 1;
                    format!("${n}")
                })
                .collect::<Vec<_>>()
                .join(", ")
        } else {
            (0..file_ids.len())
                .map(|_| "?")
                .collect::<Vec<_>>()
                .join(", ")
        };
        clauses.push(format!(
            "(\"shareableType\" = 'file' AND \"shareableId\" IN ({ph}))"
        ));
        binds.extend(file_ids);
    }
    if !folder_ids.is_empty() {
        let ph = if pg {
            (0..folder_ids.len())
                .map(|_| {
                    n += 1;
                    format!("${n}")
                })
                .collect::<Vec<_>>()
                .join(", ")
        } else {
            (0..folder_ids.len())
                .map(|_| "?")
                .collect::<Vec<_>>()
                .join(", ")
        };
        clauses.push(format!(
            "(\"shareableType\" = 'folder' AND \"shareableId\" IN ({ph}))"
        ));
        binds.extend(folder_ids);
    }
    // Klausa WHERE non-PG memakai identifier telanjang.
    if !pg {
        for c in clauses.iter_mut() {
            *c = c.replace("\"", "");
        }
    }

    let sql = if pg {
        format!(
            "UPDATE \"Share\" SET \"recipientRemovedAt\" = $1::timestamptz, \"updatedAt\" = $2::timestamptz \
             WHERE \"sharedWithId\" = $3 AND \"recipientRemovedAt\" IS NULL AND ({})",
            clauses.join(" OR ")
        )
    } else {
        format!(
            "UPDATE Share SET recipientRemovedAt = ?, updatedAt = ? \
             WHERE sharedWithId = ? AND recipientRemovedAt IS NULL AND ({})",
            clauses.join(" OR ")
        )
    };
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
#[utoipa::path(
    get,
    path = "/api/files/shared",
    tag = "share",
    security(("ravaa_session" = [])),
    responses(
        (status = 200, description = "Berhasil", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
    )
)]
pub async fn shared_list(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> ApiResult<Json<Value>> {
    let pg = cfg!(feature = "postgres");

    // Metadata share per item (untuk enrichment "Shared with me"):
    // pemilik, izin, dan via grup — diambil dari share LANGSUNG ke user
    // ditambah share ke GRUP tempat user berada (paritas OxiCloud:
    // share grup muncul di Shared with me anggota grup).
    struct ShareMeta {
        kind: String,
        item_id: String,
        share_id: String,
        shared_by_id: String,
        permission: String,
        created_at: Value,
        group_id: Option<String>,
    }
    let cols_pg = "\"id\", \"shareableType\", \"shareableId\", \"sharedById\", \"sharedWithGroupId\", \"permission\", \"createdAt\"";
    let cols_lite =
        "id, shareableType, shareableId, sharedById, sharedWithGroupId, permission, createdAt";

    let direct_sql = if pg {
        format!("SELECT {cols_pg} FROM \"Share\" WHERE \"sharedWithId\" = $1 AND \"recipientRemovedAt\" IS NULL")
    } else {
        format!(
            "SELECT {cols_lite} FROM Share WHERE sharedWithId = ? AND recipientRemovedAt IS NULL"
        )
    };
    let mut all_rows = sqlx::query(&direct_sql)
        .bind(&user.id)
        .fetch_all(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;

    let group_rows = sqlx::query(if pg {
        "SELECT \"groupId\" FROM \"GroupMember\" WHERE \"userId\" = $1"
    } else {
        "SELECT groupId FROM GroupMember WHERE userId = ?"
    })
    .bind(&user.id)
    .fetch_all(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;
    for g in &group_rows {
        let gid = g.get::<String, _>("groupId");
        let group_sql = if pg {
            format!("SELECT {cols_pg} FROM \"Share\" WHERE \"sharedWithGroupId\" = $1 AND \"revokedAt\" IS NULL")
        } else {
            format!(
                "SELECT {cols_lite} FROM Share WHERE sharedWithGroupId = ? AND revokedAt IS NULL"
            )
        };
        let rows = sqlx::query(&group_sql)
            .bind(&gid)
            .fetch_all(&state.db)
            .await
            .map_err(ApiError::Sqlx)?;
        all_rows.extend(rows);
    }

    let mut metas: Vec<ShareMeta> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    for s in &all_rows {
        let kind = s.get::<String, _>("shareableType");
        if kind != "file" && kind != "folder" {
            continue;
        }
        let item_id = s.get::<String, _>("shareableId");
        if !seen.insert(format!("{kind}:{item_id}")) {
            continue; // direct menang atas grup (loop direct lebih dulu)
        }
        metas.push(ShareMeta {
            kind,
            item_id,
            share_id: s.get::<String, _>("id"),
            shared_by_id: s.get::<String, _>("sharedById"),
            permission: s.get::<String, _>("permission"),
            created_at: created_at_json(s),
            group_id: s
                .try_get::<Option<String>, _>("sharedWithGroupId")
                .unwrap_or(None),
        });
    }

    // Pemilik share (sharedBy) untuk enrichment `share.sharedBy`.
    let mut owners: HashMap<String, Value> = HashMap::new();
    for m in &metas {
        if owners.contains_key(&m.shared_by_id) {
            continue;
        }
        let row = sqlx::query(if pg {
            "SELECT \"id\", \"fullName\", \"email\" FROM \"User\" WHERE \"id\" = $1"
        } else {
            "SELECT id, fullName, email FROM User WHERE id = ?"
        })
        .bind(&m.shared_by_id)
        .fetch_optional(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
        if let Some(r) = row {
            owners.insert(
                m.shared_by_id.clone(),
                json!({
                    "id": r.get::<String, _>("id"),
                    "fullName": r.get::<Option<String>, _>("fullName"),
                    "email": r.get::<Option<String>, _>("email"),
                }),
            );
        }
    }
    let share_value = |m: &ShareMeta| -> Value {
        json!({
            "id": m.share_id,
            "permission": m.permission,
            "createdAt": m.created_at,
            "sharedBy": owners.get(&m.shared_by_id).cloned().unwrap_or(Value::Null),
            "sharedWithGroupId": m.group_id,
        })
    };

    let mut file_share_ids: Vec<String> = Vec::new();
    let mut folder_share_ids: Vec<String> = Vec::new();
    for m in &metas {
        match m.kind.as_str() {
            "file" => file_share_ids.push(m.item_id.clone()),
            "folder" => folder_share_ids.push(m.item_id.clone()),
            _ => {}
        }
    }

    // Files shared directly (id IN (...) AND isTrashed = false)
    let mut shared_files_raw: Vec<Value> = Vec::new();
    if !file_share_ids.is_empty() {
        let mut n = 0usize;
        let ph = if pg {
            (0..file_share_ids.len())
                .map(|_| {
                    n += 1;
                    format!("${n}")
                })
                .collect::<Vec<_>>()
                .join(", ")
        } else {
            (0..file_share_ids.len())
                .map(|_| "?")
                .collect::<Vec<_>>()
                .join(", ")
        };
        let sql = if pg {
            format!("SELECT * FROM \"File\" WHERE \"id\" IN ({ph}) AND \"isTrashed\" = false")
        } else {
            format!("SELECT * FROM File WHERE id IN ({ph}) AND isTrashed = false")
        };
        let mut query = sqlx::query(&sql);
        for id in &file_share_ids {
            query = query.bind(id);
        }
        let rows = query.fetch_all(&state.db).await.map_err(ApiError::Sqlx)?;
        shared_files_raw = rows
            .iter()
            .map(|row| {
                let mut v = file_json(row);
                let fid: String = row.get("id");
                if let Some(m) = metas.iter().find(|m| m.kind == "file" && m.item_id == fid) {
                    if let Some(o) = v.as_object_mut() {
                        o.insert("share".into(), share_value(m));
                    }
                }
                v
            })
            .collect();
    }

    // Folders shared (id IN (...) AND isTrashed = false) + jumlah files
    // non-trashed sebagai `_count.files`.
    let mut shared_folders: Vec<Value> = Vec::new();
    let mut shared_folder_ids: Vec<String> = Vec::new();
    if !folder_share_ids.is_empty() {
        let mut n = 0usize;
        let ph = if pg {
            (0..folder_share_ids.len())
                .map(|_| {
                    n += 1;
                    format!("${n}")
                })
                .collect::<Vec<_>>()
                .join(", ")
        } else {
            (0..folder_share_ids.len())
                .map(|_| "?")
                .collect::<Vec<_>>()
                .join(", ")
        };
        let sql = if pg {
            format!("SELECT * FROM \"Folder\" WHERE \"id\" IN ({ph}) AND \"isTrashed\" = false")
        } else {
            format!("SELECT * FROM Folder WHERE id IN ({ph}) AND isTrashed = false")
        };
        let mut query = sqlx::query(&sql);
        for id in &folder_share_ids {
            query = query.bind(id);
        }
        let rows = query.fetch_all(&state.db).await.map_err(ApiError::Sqlx)?;
        for row in &rows {
            let folder_id = row.get::<String, _>("id");
            let count_row = sqlx::query(if pg {
                "SELECT COUNT(*) AS n FROM \"File\" WHERE \"folderId\" = $1 AND \"isTrashed\" = false"
            } else {
                "SELECT COUNT(*) AS n FROM File WHERE folderId = ? AND isTrashed = false"
            })
            .bind(&folder_id)
            .fetch_one(&state.db)
            .await
            .map_err(ApiError::Sqlx)?;
            let n = count_row.get::<i64, _>("n");
            let mut o = Map::new();
            o.insert("id".into(), json!(folder_id));
            o.insert("name".into(), json!(row.get::<String, _>("name")));
            o.insert("createdAt".into(), created_at_json(row));
            o.insert("_count".into(), json!({ "files": n, "children": 0 }));
            if let Some(m) = metas
                .iter()
                .find(|m| m.kind == "folder" && m.item_id == folder_id)
            {
                o.insert("share".into(), share_value(m));
            }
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
