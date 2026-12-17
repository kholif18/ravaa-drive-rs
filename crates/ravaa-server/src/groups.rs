//! `GET/POST /api/groups` — mirror `app/api/groups/route.ts`.
//!
//! List = grup tempat user menjadi anggota (join `GroupMember`), terurut
//! `createdAt` DESC, tiap grup memuat `members` (dengan relasi `user`
//! select `id/email/fullName`) + `_count.members` — bentuk persis include
//! Prisma. Create: nama di-trim lalu dipotong 50 karakter, duplikat global
//! → 409, pembuat jadi member role `admin`.

use axum::{
    extract::{Extension, State},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use sqlx::Row;

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::files::serialize::dt_to_iso;
use crate::state::AppState;

#[derive(Debug, Deserialize)]
pub struct CreateGroupBody {
    name: Option<String>,
    description: Option<String>,
}

fn member_json(row: &sqlx::sqlite::SqliteRow, with_user: bool) -> Value {
    let mut o = Map::new();
    o.insert("id".into(), json!(row.get::<String, _>("id")));
    o.insert("groupId".into(), json!(row.get::<String, _>("groupId")));
    o.insert("userId".into(), json!(row.get::<String, _>("userId")));
    o.insert("role".into(), json!(row.get::<String, _>("role")));
    o.insert(
        "createdAt".into(),
        json!(dt_to_iso(&row.get::<String, _>("createdAt"))),
    );
    // `GroupMember` tak punya kolom `updatedAt` (schema Prisma lama).
    if with_user {
        o.insert(
            "user".into(),
            json!({
                "id": row.get::<String, _>("userId"),
                "email": row.get::<String, _>("u_email"),
                "fullName": row.get::<Option<String>, _>("u_fullName"),
            }),
        );
    }
    Value::Object(o)
}

/// `GET /api/groups`.
pub async fn list(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> ApiResult<Json<Value>> {
    let rows = sqlx::query(
        "SELECT g.id, g.name, g.description, g.createdAt, g.updatedAt \
         FROM \"Group\" g \
         JOIN GroupMember m ON m.groupId = g.id \
         WHERE m.userId = ? \
         ORDER BY g.createdAt DESC",
    )
    .bind(&user.id)
    .fetch_all(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;

    let mut groups = Vec::with_capacity(rows.len());
    for g in &rows {
        let gid: String = g.get("id");
        let members = sqlx::query(
            "SELECT gm.id, gm.groupId, gm.userId, gm.role, gm.createdAt, \
                    u.email AS u_email, u.fullName AS u_fullName \
             FROM GroupMember gm \
             JOIN User u ON u.id = gm.userId \
             WHERE gm.groupId = ?",
        )
        .bind(&gid)
        .fetch_all(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;

        let mut o = Map::new();
        o.insert("id".into(), json!(gid));
        o.insert("name".into(), json!(g.get::<String, _>("name")));
        o.insert(
            "description".into(),
            g.get::<Option<String>, _>("description")
                .map_or(Value::Null, |v| json!(v)),
        );
        o.insert(
            "createdAt".into(),
            json!(dt_to_iso(&g.get::<String, _>("createdAt"))),
        );
        o.insert(
            "updatedAt".into(),
            json!(dt_to_iso(&g.get::<String, _>("updatedAt"))),
        );
        o.insert(
            "members".into(),
            Value::Array(members.iter().map(|m| member_json(m, true)).collect()),
        );
        o.insert("_count".into(), json!({ "members": members.len() }));
        groups.push(Value::Object(o));
    }

    Ok(Json(
        json!({ "success": true, "data": { "groups": groups } }),
    ))
}

/// `POST /api/groups`.
pub async fn create(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Json(body): Json<CreateGroupBody>,
) -> ApiResult<Json<Value>> {
    // `String(body.name || "").trim().slice(0, 50)`
    let raw = body.name.unwrap_or_default();
    let name: String = raw.trim().chars().take(50).collect();
    if name.is_empty() {
        return Err(ApiError::bad_request("Name required"));
    }

    let existing = sqlx::query("SELECT id FROM \"Group\" WHERE name = ? LIMIT 1")
        .bind(&name)
        .fetch_optional(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
    if existing.is_some() {
        return Err(ApiError::conflict("Group already exists"));
    }

    let now = crate::db::prisma_now();
    let group_id = crate::util::new_id();
    let mut tx = state.db.begin().await.map_err(ApiError::Sqlx)?;
    sqlx::query(
        "INSERT INTO \"Group\" (id, name, description, createdAt, updatedAt) \
         VALUES (?, ?, ?, ?, ?)",
    )
    .bind(&group_id)
    .bind(&name)
    .bind(&body.description)
    .bind(&now)
    .bind(&now)
    .execute(&mut *tx)
    .await
    .map_err(ApiError::Sqlx)?;
    sqlx::query(
        "INSERT INTO GroupMember (id, groupId, userId, role, createdAt) \
         VALUES (?, ?, ?, 'admin', ?)",
    )
    .bind(crate::util::new_id())
    .bind(&group_id)
    .bind(&user.id)
    .bind(&now)
    .execute(&mut *tx)
    .await
    .map_err(ApiError::Sqlx)?;
    tx.commit().await.map_err(ApiError::Sqlx)?;

    // `include: { members: true }` — member tanpa join `user`.
    let members = sqlx::query(
        "SELECT id, groupId, userId, role, createdAt \
         FROM GroupMember WHERE groupId = ?",
    )
    .bind(&group_id)
    .fetch_all(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;

    let desc: Option<String> = body.description;
    let group = json!({
        "id": group_id,
        "name": name,
        "description": desc,
        "createdAt": dt_to_iso(&now),
        "updatedAt": dt_to_iso(&now),
        "members": members.iter().map(|m| member_json(m, false)).collect::<Vec<_>>(),
    });

    Ok(Json(json!({ "success": true, "data": { "group": group } })))
}
