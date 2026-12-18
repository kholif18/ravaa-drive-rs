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
#[cfg(feature = "postgres")]
use crate::files::serialize::pg_dt_str;
use crate::state::AppState;

#[derive(Debug, Deserialize)]
pub struct CreateGroupBody {
    name: Option<String>,
    description: Option<String>,
}

/// GroupMember columns: 0=id, 1=groupId, 2=userId, 3=role, 4=createdAt, 5=u_email, 6=u_fullName
#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
fn member_json(row: &sqlx::sqlite::SqliteRow, with_user: bool) -> Value {
    let mut o = Map::new();
    o.insert("id".into(), json!(row.get::<String, _>(0)));
    o.insert("groupId".into(), json!(row.get::<String, _>(1)));
    o.insert("userId".into(), json!(row.get::<String, _>(2)));
    o.insert("role".into(), json!(row.get::<String, _>(3)));
    o.insert(
        "createdAt".into(),
        json!(dt_to_iso(&row.get::<String, _>(4))),
    );
    // `GroupMember` tak punya kolom `updatedAt` (schema Prisma lama).
    if with_user {
        o.insert(
            "user".into(),
            json!({
                "id": row.get::<String, _>(2),
                "email": row.get::<String, _>(5),
                "fullName": row.get::<Option<String>, _>(6),
            }),
        );
    }
    Value::Object(o)
}

#[cfg(feature = "postgres")]
fn member_json(row: &sqlx::postgres::PgRow, with_user: bool) -> Value {
    let mut o = Map::new();
    o.insert("id".into(), json!(row.get::<String, _>(0)));
    o.insert("groupId".into(), json!(row.get::<String, _>(1)));
    o.insert("userId".into(), json!(row.get::<String, _>(2)));
    o.insert("role".into(), json!(row.get::<String, _>(3)));
    // `createdAt` TIMESTAMPTZ (PG) → decode `DateTime<Utc>`, bukan String.
    o.insert(
        "createdAt".into(),
        json!(pg_dt_str(row.get::<chrono::DateTime<chrono::Utc>, _>(4))),
    );
    // `GroupMember` tak punya kolom `updatedAt` (schema Prisma lama).
    if with_user {
        o.insert(
            "user".into(),
            json!({
                "id": row.get::<String, _>(2),
                "email": row.get::<String, _>(5),
                "fullName": row.get::<Option<String>, _>(6),
            }),
        );
    }
    Value::Object(o)
}

/// `GET /api/groups`.
#[utoipa::path(
    get,
    path = "/api/groups",
    tag = "groups",
    security(("ravaa_session" = [])),
    responses(
        (status = 200, description = "Daftar grup milik pengguna", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value)
    )
)]
pub async fn list(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> ApiResult<Json<Value>> {
    let rows = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT g.\"id\", g.\"name\", g.\"description\", g.\"createdAt\", g.\"updatedAt\" \
             FROM \"Group\" g \
             JOIN \"GroupMember\" m ON m.\"groupId\" = g.\"id\" \
             WHERE m.\"userId\" = $1 \
             ORDER BY g.\"createdAt\" DESC"
    } else {
        "SELECT g.id, g.name, g.description, g.createdAt, g.updatedAt \
             FROM \"Group\" g \
             JOIN GroupMember m ON m.groupId = g.id \
             WHERE m.userId = ? \
             ORDER BY g.createdAt DESC"
    })
    .bind(&user.id)
    .fetch_all(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;

    let mut groups = Vec::with_capacity(rows.len());
    for g in &rows {
        let gid: String = g.get("id");
        let members = sqlx::query(if cfg!(feature = "postgres") {
            "SELECT gm.\"id\", gm.\"groupId\", gm.\"userId\", gm.\"role\", gm.\"createdAt\", \
                        u.\"email\" AS u_email, u.\"fullName\" AS \"u_fullName\" \
                 FROM \"GroupMember\" gm \
                 JOIN \"User\" u ON u.\"id\" = gm.\"userId\" \
                 WHERE gm.\"groupId\" = $1"
        } else {
            "SELECT gm.id, gm.groupId, gm.userId, gm.role, gm.createdAt, \
                        u.email AS u_email, u.fullName AS u_fullName \
                 FROM GroupMember gm \
                 JOIN User u ON u.id = gm.userId \
                 WHERE gm.groupId = ?"
        })
        .bind(&gid)
        .fetch_all(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;

        // Nama kolom hasil SELECT (tanpa alias) selalu unquoted di kedua backend.
        let mut o = Map::new();
        o.insert("id".into(), json!(gid));
        o.insert("name".into(), json!(g.get::<String, _>("name")));
        o.insert(
            "description".into(),
            g.get::<Option<String>, _>("description")
                .map_or(Value::Null, |v| json!(v)),
        );
        // Timestamp: PG `TIMESTAMPTZ` → decode `DateTime<Utc>`;
        // SQLite TEXT (format Prisma) → `dt_to_iso`.
        #[cfg(feature = "postgres")]
        {
            o.insert(
                "createdAt".into(),
                json!(pg_dt_str(
                    g.get::<chrono::DateTime<chrono::Utc>, _>("createdAt")
                )),
            );
            o.insert(
                "updatedAt".into(),
                json!(pg_dt_str(
                    g.get::<chrono::DateTime<chrono::Utc>, _>("updatedAt")
                )),
            );
        }
        #[cfg(not(feature = "postgres"))]
        {
            o.insert(
                "createdAt".into(),
                json!(dt_to_iso(&g.get::<String, _>("createdAt"))),
            );
            o.insert(
                "updatedAt".into(),
                json!(dt_to_iso(&g.get::<String, _>("updatedAt"))),
            );
        }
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
#[utoipa::path(
    post,
    path = "/api/groups",
    tag = "groups",
    security(("ravaa_session" = [])),
    request_body = Value,
    responses(
        (status = 200, description = "Grup dibuat (pembuat jadi admin)", body = Value),
        (status = 400, description = "Nama grup kosong", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value)
    )
)]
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

    let existing = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"id\" FROM \"Group\" WHERE \"name\" = $1 LIMIT 1"
    } else {
        "SELECT id FROM \"Group\" WHERE name = ? LIMIT 1"
    })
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
    sqlx::query(if cfg!(feature = "postgres") {
        "INSERT INTO \"Group\" (\"id\", \"name\", \"description\", \"createdAt\", \"updatedAt\") \
             VALUES ($1, $2, $3, $4::timestamptz, $5::timestamptz)"
    } else {
        "INSERT INTO \"Group\" (id, name, description, createdAt, updatedAt) \
             VALUES (?, ?, ?, ?, ?)"
    })
    .bind(&group_id)
    .bind(&name)
    .bind(&body.description)
    .bind(&now)
    .bind(&now)
    .execute(&mut *tx)
    .await
    .map_err(ApiError::Sqlx)?;
    sqlx::query(if cfg!(feature = "postgres") {
        "INSERT INTO \"GroupMember\" (\"id\", \"groupId\", \"userId\", \"role\", \"createdAt\") \
             VALUES ($1, $2, $3, 'admin', $4::timestamptz)"
    } else {
        "INSERT INTO GroupMember (id, groupId, userId, role, createdAt) \
             VALUES (?, ?, ?, 'admin', ?)"
    })
    .bind(crate::util::new_id())
    .bind(&group_id)
    .bind(&user.id)
    .bind(&now)
    .execute(&mut *tx)
    .await
    .map_err(ApiError::Sqlx)?;
    tx.commit().await.map_err(ApiError::Sqlx)?;

    // `include: { members: true }` — member tanpa join `user`.
    let members = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"id\", \"groupId\", \"userId\", \"role\", \"createdAt\" \
             FROM \"GroupMember\" WHERE \"groupId\" = $1"
    } else {
        "SELECT id, groupId, userId, role, createdAt \
             FROM GroupMember WHERE groupId = ?"
    })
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
