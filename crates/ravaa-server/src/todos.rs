//! Rute `/api/todo-lists` + `/api/todos` — mirror `app/api/todo-lists/*` dan
//! `app/api/todos/*` (termasuk quirk-nya).
//!
//! Quirk yang dipertahankan:
//! - gate `requirePlugin("tasks")` hanya di collection routes; rute `[id]`
//!   TANPA plugin check;
//! - `GET /api/todos` tanpa pagination; urutan
//!   `isCompleted ASC, priority DESC, dueDate ASC, createdAt DESC` —
//!   `priority` kolom teks → DESC = urutan leksikografik (MEDIUM, LOW, HIGH);
//! - `dueDate` → `new Date(...)`; nilai tak terparse → 500 (lalu Prisma
//!   melempar Invalid Date); `dueDate` falsy saat PATCH → NULL;
//! - `POST /api/todos` menulis activity `create`/`todo` (hasil diabaikan);
//! - `DELETE /api/todo-lists/{id}` → `Todo.listId` ikut NULL (FK SET NULL).

use axum::{
    body::Bytes,
    extract::{Extension, Path, Query, State},
    Json,
};
use chrono::{DateTime, NaiveDate, NaiveDateTime, TimeZone, Utc};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::Row;

use crate::activity::{log as log_activity, ActivityEvent};
use crate::auth::AuthUser;
use crate::db::prisma_now;
use crate::error::{ApiError, ApiResult};
#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
use crate::files::serialize::dt_to_iso;
#[cfg(feature = "postgres")]
use crate::files::serialize::pg_dt_str;
use crate::js::{js_string, js_string_or, js_string_strict, truthy};
use crate::plugin::require_plugin;
use crate::state::AppState;
use crate::util::new_id;

/// `req.json()` lama → unhandled 500 (rute tulis di sini tanpa try/catch).
fn parse_body(bytes: &Bytes) -> ApiResult<Value> {
    serde_json::from_slice(bytes).map_err(|e| {
        tracing::error!(error = %e, "todos: bad json");
        ApiError::internal_leaky("Internal Server Error")
    })
}

/// `new Date(v)` JS — angka = epoch ms; string = ISO (offset-less → UTC,
/// sama dengan Node ber-TZ UTC). Tak terparse → `Invalid Date`.
fn js_date(v: &Value) -> Option<DateTime<Utc>> {
    match v {
        Value::Number(n) => {
            let ms = n.as_f64()?;
            if ms.is_finite() {
                Utc.timestamp_millis_opt(ms as i64).single()
            } else {
                None
            }
        }
        Value::String(s) => {
            let s = s.trim();
            if let Ok(d) = DateTime::parse_from_rfc3339(s) {
                return Some(d.with_timezone(&Utc));
            }
            for fmt in ["%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%d %H:%M:%S%.f"] {
                if let Ok(n) = NaiveDateTime::parse_from_str(s, fmt) {
                    return Some(Utc.from_utc_datetime(&n));
                }
            }
            if let Ok(d) = NaiveDate::parse_from_str(s, "%Y-%m-%d") {
                return d.and_hms_opt(0, 0, 0).map(|n| Utc.from_utc_datetime(&n));
            }
            None
        }
        _ => None,
    }
}

/// `new Date(v)` bila truthy; gagal parse → 500 (Invalid Date lama).
fn parse_due(v: Option<&Value>) -> ApiResult<Option<DateTime<Utc>>> {
    if !truthy(v) {
        return Ok(None);
    }
    js_date(v.unwrap()).map(Some).ok_or_else(|| {
        tracing::error!("dueDate Invalid Date");
        ApiError::internal_leaky("Internal Server Error")
    })
}

// ─────────────────────────── serialisasi ───────────────────────────

/// Urutan key = urutan model Prisma `TodoList` (+ `_count` bila include).
/// TodoList columns: 0=id, 1=name, 2=color, 3=ownerId, 4=position, 5=createdAt, 6=updatedAt
#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
fn todo_list_json(r: &sqlx::sqlite::SqliteRow, count: Option<i64>) -> Value {
    let mut m = serde_json::Map::new();
    m.insert("id".into(), json!(r.get::<String, _>("id")));
    m.insert("name".into(), json!(r.get::<String, _>("name")));
    m.insert("color".into(), json!(r.get::<String, _>("color")));
    m.insert("ownerId".into(), json!(r.get::<String, _>("ownerId")));
    m.insert("position".into(), json!(r.get::<i64, _>("position")));
    m.insert(
        "createdAt".into(),
        json!(dt_to_iso(&r.get::<String, _>("createdAt"))),
    );
    m.insert(
        "updatedAt".into(),
        json!(dt_to_iso(&r.get::<String, _>("updatedAt"))),
    );
    if let Some(c) = count {
        m.insert("_count".into(), json!({ "todos": c }));
    }
    Value::Object(m)
}

#[cfg(feature = "postgres")]
fn todo_list_json(r: &sqlx::postgres::PgRow, count: Option<i64>) -> Value {
    let mut m = serde_json::Map::new();
    m.insert("id".into(), json!(r.get::<String, _>("id")));
    m.insert("name".into(), json!(r.get::<String, _>("name")));
    m.insert("color".into(), json!(r.get::<String, _>("color")));
    m.insert("ownerId".into(), json!(r.get::<String, _>("ownerId")));
    m.insert("position".into(), json!(r.get::<i64, _>("position")));
    // TIMESTAMPTZ → DateTime<Utc>, diformat identik `dt_to_iso`.
    let created: chrono::DateTime<chrono::Utc> = r.get("createdAt");
    let updated: chrono::DateTime<chrono::Utc> = r.get("updatedAt");
    m.insert("createdAt".into(), json!(pg_dt_str(created)));
    m.insert("updatedAt".into(), json!(pg_dt_str(updated)));
    if let Some(c) = count {
        m.insert("_count".into(), json!({ "todos": c }));
    }
    Value::Object(m)
}

/// Urutan key = urutan model Prisma `Todo`.
/// Todo columns: 0=id, 1=title, 2=description, 3=isCompleted, 4=priority, 5=dueDate, 6=listId, 7=ownerId, 8=position, 9=createdAt, 10=updatedAt
#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
fn todo_json(r: &sqlx::sqlite::SqliteRow) -> Value {
    let due: Option<String> = r.get("dueDate");
    json!({
        "id": r.get::<String, _>("id"),
        "title": r.get::<String, _>("title"),
        "description": r.get::<Option<String>, _>("description"),
        "isCompleted": r.get::<bool, _>("isCompleted"),
        "priority": r.get::<String, _>("priority"),
        "dueDate": due.as_deref().map(dt_to_iso),
        "listId": r.get::<Option<String>, _>("listId"),
        "ownerId": r.get::<String, _>("ownerId"),
        "position": r.get::<i64, _>("position"),
        "createdAt": dt_to_iso(&r.get::<String, _>("createdAt")),
        "updatedAt": dt_to_iso(&r.get::<String, _>("updatedAt")),
    })
}

#[cfg(feature = "postgres")]
fn todo_json(r: &sqlx::postgres::PgRow) -> Value {
    // `dueDate` TIMESTAMPTZ di PostgreSQL (TEXT di SQLite).
    let due: Option<chrono::DateTime<chrono::Utc>> = r.get("dueDate");
    let created: chrono::DateTime<chrono::Utc> = r.get("createdAt");
    let updated: chrono::DateTime<chrono::Utc> = r.get("updatedAt");
    json!({
        "id": r.get::<String, _>("id"),
        "title": r.get::<String, _>("title"),
        "description": r.get::<Option<String>, _>("description"),
        "isCompleted": r.get::<bool, _>("isCompleted"),
        "priority": r.get::<String, _>("priority"),
        "dueDate": due.map(pg_dt_str),
        "listId": r.get::<Option<String>, _>("listId"),
        "ownerId": r.get::<String, _>("ownerId"),
        "position": r.get::<i64, _>("position"),
        "createdAt": pg_dt_str(created),
        "updatedAt": pg_dt_str(updated),
    })
}

#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
async fn fetch_list(
    state: &AppState,
    id: &str,
) -> Result<Option<sqlx::sqlite::SqliteRow>, sqlx::Error> {
    sqlx::query("SELECT * FROM TodoList WHERE id = ?")
        .bind(id)
        .fetch_optional(&state.db)
        .await
}

#[cfg(feature = "postgres")]
async fn fetch_list(
    state: &AppState,
    id: &str,
) -> Result<Option<sqlx::postgres::PgRow>, sqlx::Error> {
    sqlx::query("SELECT * FROM \"TodoList\" WHERE \"id\" = $1")
        .bind(id)
        .fetch_optional(&state.db)
        .await
}

#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
async fn fetch_todo(
    state: &AppState,
    id: &str,
) -> Result<Option<sqlx::sqlite::SqliteRow>, sqlx::Error> {
    sqlx::query("SELECT * FROM Todo WHERE id = ?")
        .bind(id)
        .fetch_optional(&state.db)
        .await
}

#[cfg(feature = "postgres")]
async fn fetch_todo(
    state: &AppState,
    id: &str,
) -> Result<Option<sqlx::postgres::PgRow>, sqlx::Error> {
    sqlx::query("SELECT * FROM \"Todo\" WHERE \"id\" = $1")
        .bind(id)
        .fetch_optional(&state.db)
        .await
}

// ─────────────────────────── todo-lists ───────────────────────────

/// `GET /api/todo-lists` — orderBy position + `_count.todos`.
#[utoipa::path(
    get,
    path = "/api/todo-lists",
    tag = "todos",
    security(("ravaa_session" = [])),
    responses(
        (status = 200, description = "Berhasil", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
    )
)]
pub async fn lists_get(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> ApiResult<Json<Value>> {
    require_plugin(&state, &user, "tasks").await?;
    let rows = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT * FROM \"TodoList\" WHERE \"ownerId\" = $1 ORDER BY \"position\" ASC"
    } else {
        "SELECT * FROM TodoList WHERE ownerId = ? ORDER BY position ASC"
    })
    .bind(&user.id)
    .fetch_all(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "GET /api/todo-lists");
        ApiError::internal_leaky("Internal Server Error")
    })?;

    let mut lists = Vec::with_capacity(rows.len());
    for r in &rows {
        let id: String = r.get("id");
        let cnt = sqlx::query(if cfg!(feature = "postgres") {
            "SELECT COUNT(*) AS c FROM \"Todo\" WHERE \"listId\" = $1"
        } else {
            "SELECT COUNT(*) AS c FROM Todo WHERE listId = ?"
        })
        .bind(&id)
        .fetch_one(&state.db)
        .await
        .map_err(|e| {
            tracing::error!(error = %e, "count todos");
            ApiError::internal_leaky("Internal Server Error")
        })?;
        lists.push(todo_list_json(r, Some(cnt.get::<i64, _>("c"))));
    }
    Ok(Json(json!({ "success": true, "data": { "lists": lists } })))
}

/// `POST /api/todo-lists` — `name || "Untitled List"` slice 100.
#[utoipa::path(
    post,
    path = "/api/todo-lists",
    tag = "todos",
    security(("ravaa_session" = [])),
    request_body = Value,
    responses(
        (status = 200, description = "Berhasil", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
        (status = 400, description = "Nama daftar kosong", body = Value),
    )
)]
pub async fn lists_create(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    body_bytes: Bytes,
) -> ApiResult<Json<Value>> {
    require_plugin(&state, &user, "tasks").await?;
    let body = parse_body(&body_bytes)?;

    let mut name = js_string_or(body.get("name"), "Untitled List");
    name = name.chars().take(100).collect();
    let color_v = body.get("color").filter(|v| truthy(Some(v)));
    let color = match color_v {
        // `const color = body.color || "#4F8EF7"` — mentah; non-string →
        // Prisma validation → unhandled 500 (rute ini tanpa try/catch).
        Some(Value::String(s)) => s.clone(),
        Some(_) => return Err(ApiError::internal_leaky("Internal Server Error")),
        None => "#4F8EF7".to_string(),
    };

    let now = prisma_now();
    let id = new_id();
    sqlx::query(if cfg!(feature = "postgres") {
        "INSERT INTO \"TodoList\" (\"id\", \"name\", \"color\", \"ownerId\", \"position\", \"createdAt\", \"updatedAt\") \
         VALUES ($1, $2, $3, $4, 0, $5::timestamptz, $6::timestamptz)"
    } else {
        "INSERT INTO TodoList (id, name, color, ownerId, position, createdAt, updatedAt) \
         VALUES (?, ?, ?, ?, 0, ?, ?)"
    })
    .bind(&id)
    .bind(&name)
    .bind(&color)
    .bind(&user.id)
    .bind(&now)
    .bind(&now)
    .execute(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "POST /api/todo-lists");
        ApiError::internal_leaky("Internal Server Error")
    })?;

    let row = fetch_list(&state, &id)
        .await
        .map_err(ApiError::Sqlx)?
        .unwrap();
    Ok(Json(
        json!({ "success": true, "data": { "list": todo_list_json(&row, None) } }),
    ))
}

/// `PATCH /api/todo-lists/{id}` — lookup dulu, `name` slice 100, `color` mentah.
#[utoipa::path(
    patch,
    path = "/api/todo-lists/{id}",
    tag = "todos",
    security(("ravaa_session" = [])),
    request_body = Value,
    responses(
        (status = 200, description = "Berhasil", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
        (status = 404, description = "Tidak ditemukan", body = Value),
    )
)]
pub async fn list_patch(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(id): Path<String>,
    body_bytes: Bytes,
) -> ApiResult<Json<Value>> {
    let existing = fetch_list(&state, &id).await.map_err(ApiError::Sqlx)?;
    match existing {
        Some(e) if e.get::<String, _>("ownerId") == user.id => {}
        _ => return Err(ApiError::not_found("Not found")),
    }
    let body = parse_body(&body_bytes)?;

    let mut sets: Vec<String> = Vec::new();
    let mut strs: Vec<String> = Vec::new();
    let pg = cfg!(feature = "postgres");
    let mut n = 0usize; // jumlah placeholder yang sudah dipakai
    if let Some(v) = body.get("name") {
        let mut name_val = js_string(v);
        name_val = name_val.chars().take(100).collect();
        n += 1;
        sets.push(if pg {
            format!("\"name\" = ${n}")
        } else {
            "name = ?".to_string()
        });
        strs.push(name_val);
    }
    if let Some(v) = body.get("color") {
        // `data.color = body.color` mentah — Prisma String wajib string,
        // non-string → PrismaClientValidationError → catch 500.
        n += 1;
        sets.push(if pg {
            format!("\"color\" = ${n}")
        } else {
            "color = ?".to_string()
        });
        strs.push(js_string_strict(Some(v))?);
    }
    n += 1;
    sets.push(if pg {
        format!("\"updatedAt\" = ${n}::timestamptz")
    } else {
        "updatedAt = ?".to_string()
    });
    strs.push(prisma_now());

    n += 1; // placeholder WHERE (id)
    let sql = if pg {
        format!(
            "UPDATE \"TodoList\" SET {} WHERE \"id\" = ${n}",
            sets.join(", ")
        )
    } else {
        format!("UPDATE TodoList SET {} WHERE id = ?", sets.join(", "))
    };
    let mut q = sqlx::query(&sql);
    for s in &strs {
        q = q.bind(s);
    }
    q.bind(&id).execute(&state.db).await.map_err(|e| {
        tracing::error!(error = %e, "PATCH todo-list");
        ApiError::internal_leaky("Internal server error")
    })?;

    let row = fetch_list(&state, &id)
        .await
        .map_err(ApiError::Sqlx)?
        .unwrap();
    Ok(Json(
        json!({ "success": true, "data": { "list": todo_list_json(&row, None) } }),
    ))
}

/// `DELETE /api/todo-lists/{id}` — FK `ON DELETE SET NULL` untuk Todo.
#[utoipa::path(
    delete,
    path = "/api/todo-lists/{id}",
    tag = "todos",
    security(("ravaa_session" = [])),
    responses(
        (status = 200, description = "Berhasil", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
        (status = 404, description = "Tidak ditemukan", body = Value),
    )
)]
pub async fn list_delete(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let existing = fetch_list(&state, &id).await.map_err(ApiError::Sqlx)?;
    match existing {
        Some(e) if e.get::<String, _>("ownerId") == user.id => {}
        _ => return Err(ApiError::not_found("Not found")),
    }
    sqlx::query(if cfg!(feature = "postgres") {
        "DELETE FROM \"TodoList\" WHERE \"id\" = $1"
    } else {
        "DELETE FROM TodoList WHERE id = ?"
    })
    .bind(&id)
    .execute(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "DELETE todo-list");
        ApiError::internal_leaky("Internal server error")
    })?;
    Ok(Json(json!({ "success": true })))
}

// ────────────────────────────── todos ──────────────────────────────

#[derive(Debug, Deserialize)]
pub struct TodosQuery {
    #[serde(rename = "listId")]
    list_id: Option<String>,
}

/// `GET /api/todos` — filter `listId` (`none` → NULL), tanpa pagination.
#[utoipa::path(
    get,
    path = "/api/todos",
    tag = "todos",
    security(("ravaa_session" = [])),
    responses(
        (status = 200, description = "Berhasil", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
    )
)]
pub async fn todos_get(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Query(q): Query<TodosQuery>,
) -> ApiResult<Json<Value>> {
    require_plugin(&state, &user, "tasks").await?;

    let pg = cfg!(feature = "postgres");
    let mut conds = vec![if pg {
        "\"ownerId\" = $1".to_string()
    } else {
        "ownerId = ?".to_string()
    }];
    let mut list_bind: Option<String> = None;
    let mut n = 1usize;
    if let Some(l) = q.list_id.as_deref().filter(|s| !s.is_empty()) {
        if l == "none" {
            conds.push(if pg {
                "\"listId\" IS NULL".to_string()
            } else {
                "listId IS NULL".to_string()
            });
        } else {
            n += 1;
            conds.push(if pg {
                format!("\"listId\" = ${n}")
            } else {
                "listId = ?".to_string()
            });
            list_bind = Some(l.to_string());
        }
    }
    let sql = if pg {
        format!(
            "SELECT * FROM \"Todo\" WHERE {} ORDER BY \"isCompleted\" ASC, \"priority\" DESC, \"dueDate\" ASC, \"createdAt\" DESC",
            conds.join(" AND ")
        )
    } else {
        format!(
            "SELECT * FROM Todo WHERE {} ORDER BY isCompleted ASC, priority DESC, dueDate ASC, createdAt DESC",
            conds.join(" AND ")
        )
    };
    let mut query = sqlx::query(&sql).bind(&user.id);
    if let Some(l) = list_bind {
        query = query.bind(l);
    }
    let rows = query.fetch_all(&state.db).await.map_err(|e| {
        tracing::error!(error = %e, "GET /api/todos");
        ApiError::internal_leaky("Internal Server Error")
    })?;
    let todos: Vec<Value> = rows.iter().map(todo_json).collect();
    Ok(Json(json!({ "success": true, "data": { "todos": todos } })))
}

/// `POST /api/todos` — default title/priority, validasi list, activity log.
#[utoipa::path(
    post,
    path = "/api/todos",
    tag = "todos",
    security(("ravaa_session" = [])),
    request_body = Value,
    responses(
        (status = 200, description = "Berhasil", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
        (status = 400, description = "Judul tugas kosong", body = Value),
    )
)]
pub async fn todos_create(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    body_bytes: Bytes,
) -> ApiResult<Json<Value>> {
    require_plugin(&state, &user, "tasks").await?;
    let body = parse_body(&body_bytes)?;

    let mut title = js_string_or(body.get("title"), "Untitled Task");
    title = title.chars().take(200).collect();
    let description = body
        .get("description")
        .filter(|v| truthy(Some(v)))
        .map(|v| js_string(v).chars().take(1000).collect::<String>());
    let priority = match body.get("priority").and_then(|v| v.as_str()) {
        Some(p) if matches!(p, "LOW" | "MEDIUM" | "HIGH") => p.to_string(),
        _ => "MEDIUM".to_string(),
    };
    let due_date = parse_due(body.get("dueDate"))?;
    let mut list_id: Option<String> = None;
    if let Some(l) = body.get("listId").filter(|v| truthy(Some(v))) {
        let l = js_string(l);
        let row = fetch_list(&state, &l).await.map_err(ApiError::Sqlx)?;
        match row {
            Some(r) if r.get::<String, _>("ownerId") == user.id => list_id = Some(l),
            _ => return Err(ApiError::bad_request("Invalid list")),
        }
    }

    let now = prisma_now();
    let id = new_id();
    sqlx::query(if cfg!(feature = "postgres") {
        "INSERT INTO \"Todo\" (\"id\", \"title\", \"description\", \"isCompleted\", \"priority\", \"dueDate\", \"listId\", \"ownerId\", \"position\", \"createdAt\", \"updatedAt\") \
         VALUES ($1, $2, $3, false, $4, $5::timestamptz, $6, $7, 0, $8::timestamptz, $9::timestamptz)"
    } else {
        "INSERT INTO Todo (id, title, description, isCompleted, priority, dueDate, listId, ownerId, position, createdAt, updatedAt) \
         VALUES (?, ?, ?, 0, ?, ?, ?, ?, 0, ?, ?)"
    })
    .bind(&id)
    .bind(&title)
    .bind(&description)
    .bind(&priority)
    .bind(due_date.map(|d| d.format("%Y-%m-%dT%H:%M:%S%.3f+00:00").to_string()))
    .bind(&list_id)
    .bind(&user.id)
    .bind(&now)
    .bind(&now)
    .execute(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "POST /api/todos");
        ApiError::internal_leaky("Internal Server Error")
    })?;

    // Activity `create`/`todo` — lama di-await dalam try/catch (hasil abaikan).
    log_activity(
        &state,
        ActivityEvent {
            user_id: user.id.clone(),
            action: "create".into(),
            target_type: "todo".into(),
            target_id: Some(id.clone()),
            target_name: Some(title),
            details: None,
        },
    );

    let row = fetch_todo(&state, &id)
        .await
        .map_err(ApiError::Sqlx)?
        .unwrap();
    Ok(Json(
        json!({ "success": true, "data": { "todo": todo_json(&row) } }),
    ))
}

/// `PATCH /api/todos/{id}` — lookup dulu, whitelist priority, `dueDate`
/// falsy → NULL.
#[utoipa::path(
    patch,
    path = "/api/todos/{id}",
    tag = "todos",
    security(("ravaa_session" = [])),
    request_body = Value,
    responses(
        (status = 200, description = "Berhasil", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
        (status = 404, description = "Tidak ditemukan", body = Value),
    )
)]
pub async fn todo_patch(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(id): Path<String>,
    body_bytes: Bytes,
) -> ApiResult<Json<Value>> {
    let existing = fetch_todo(&state, &id).await.map_err(ApiError::Sqlx)?;
    match existing {
        Some(e) if e.get::<String, _>("ownerId") == user.id => {}
        _ => return Err(ApiError::not_found("Not found")),
    }
    let body = parse_body(&body_bytes)?;

    enum B {
        S(Option<String>),
        /// Boolean (SQLite INTEGER 0/1 vs PostgreSQL BOOLEAN).
        Bool(bool),
    }
    let pg = cfg!(feature = "postgres");
    let mut sets: Vec<String> = Vec::new();
    let mut binds: Vec<B> = Vec::new();
    let mut n = 0usize; // jumlah placeholder SET yang sudah dipakai

    if let Some(v) = body.get("title") {
        let t: String = js_string(v).chars().take(200).collect();
        n += 1;
        sets.push(if pg {
            format!("\"title\" = ${n}")
        } else {
            "title = ?".to_string()
        });
        binds.push(B::S(Some(t)));
    }
    if let Some(v) = body.get("description") {
        n += 1;
        sets.push(if pg {
            format!("\"description\" = ${n}")
        } else {
            "description = ?".to_string()
        });
        if truthy(Some(v)) {
            let d: String = js_string(v).chars().take(1000).collect();
            binds.push(B::S(Some(d)));
        } else {
            binds.push(B::S(None));
        }
    }
    if let Some(v) = body.get("isCompleted") {
        n += 1;
        sets.push(if pg {
            format!("\"isCompleted\" = ${n}")
        } else {
            "isCompleted = ?".to_string()
        });
        binds.push(B::Bool(truthy(Some(v))));
    }
    if let Some(v) = body.get("priority") {
        if let Some(p) = v.as_str() {
            if matches!(p, "LOW" | "MEDIUM" | "HIGH") {
                n += 1;
                sets.push(if pg {
                    format!("\"priority\" = ${n}")
                } else {
                    "priority = ?".to_string()
                });
                binds.push(B::S(Some(p.to_string())));
            }
        }
    }
    if let Some(v) = body.get("dueDate") {
        n += 1;
        // Kolom dueDate: TEXT di SQLite, TIMESTAMPTZ di PostgreSQL.
        sets.push(if pg {
            format!("\"dueDate\" = ${n}::timestamptz")
        } else {
            "dueDate = ?".to_string()
        });
        let due = parse_due(Some(v))?;
        binds.push(B::S(
            due.map(|d| d.format("%Y-%m-%dT%H:%M:%S%.3f+00:00").to_string()),
        ));
    }
    if let Some(v) = body.get("listId") {
        n += 1;
        sets.push(if pg {
            format!("\"listId\" = ${n}")
        } else {
            "listId = ?".to_string()
        });
        if v.is_null() || v.as_str() == Some("") {
            binds.push(B::S(None));
        } else {
            let l = js_string(v);
            let row = fetch_list(&state, &l).await.map_err(ApiError::Sqlx)?;
            match row {
                Some(r) if r.get::<String, _>("ownerId") == user.id => binds.push(B::S(Some(l))),
                _ => return Err(ApiError::bad_request("Invalid list")),
            }
        }
    }
    n += 1;
    sets.push(if pg {
        format!("\"updatedAt\" = ${n}::timestamptz")
    } else {
        "updatedAt = ?".to_string()
    });
    binds.push(B::S(Some(prisma_now())));

    n += 1; // placeholder WHERE (id)
    let sql = if pg {
        format!(
            "UPDATE \"Todo\" SET {} WHERE \"id\" = ${n}",
            sets.join(", ")
        )
    } else {
        format!("UPDATE Todo SET {} WHERE id = ?", sets.join(", "))
    };
    let mut q = sqlx::query(&sql);
    for b in binds {
        q = match b {
            B::S(s) => q.bind(s),
            B::Bool(b) => {
                if pg {
                    q.bind(b)
                } else {
                    q.bind(if b { 1i64 } else { 0 })
                }
            }
        };
    }
    q.bind(&id).execute(&state.db).await.map_err(|e| {
        tracing::error!(error = %e, "PATCH todo");
        ApiError::internal_leaky("Internal server error")
    })?;

    let row = fetch_todo(&state, &id)
        .await
        .map_err(ApiError::Sqlx)?
        .unwrap();
    Ok(Json(
        json!({ "success": true, "data": { "todo": todo_json(&row) } }),
    ))
}

/// `DELETE /api/todos/{id}` — hard delete.
#[utoipa::path(
    delete,
    path = "/api/todos/{id}",
    tag = "todos",
    security(("ravaa_session" = [])),
    responses(
        (status = 200, description = "Berhasil", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
        (status = 404, description = "Tidak ditemukan", body = Value),
    )
)]
pub async fn todo_delete(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let existing = fetch_todo(&state, &id).await.map_err(ApiError::Sqlx)?;
    match existing {
        Some(e) if e.get::<String, _>("ownerId") == user.id => {}
        _ => return Err(ApiError::not_found("Not found")),
    }
    sqlx::query(if cfg!(feature = "postgres") {
        "DELETE FROM \"Todo\" WHERE \"id\" = $1"
    } else {
        "DELETE FROM Todo WHERE id = ?"
    })
    .bind(&id)
    .execute(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "DELETE todo");
        ApiError::internal_leaky("Internal server error")
    })?;
    Ok(Json(json!({ "success": true })))
}
