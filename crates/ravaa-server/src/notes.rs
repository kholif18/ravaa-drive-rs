//! Rute `/api/notebooks` + `/api/notes` — mirror `app/api/notebooks/*` dan
//! `app/api/notes/*` (termasuk quirk-nya).
//!
//! Quirk yang dipertahankan:
//! - gate `requirePlugin("notes")` di collection routes; rute `[id]` TANPA
//!   plugin check (hanya sesi);
//! - `GET /api/notes`: catch lama membalas 500 `"Internal error"` (beda dari
//!   rute lain), `limit` = `Math.min(parseInt(x||"100"), 100)` → `NaN` → 500,
//!   negatif → `|n|` LIMIT (empiris Prisma), `limit=0` → `nextCursor` kunci
//!   dilepas (undefined JSON.stringify), cursor tak ada di hasil → kosong;
//! - `PATCH /api/notebooks` (collection): self-check SEBELUM cek parent;
//!   `PATCH /api/notebooks/{id}`: urutan kebalikan (parent dulu, self belakang)
//!   dan tanpa `slice` pada name/color;
//! - `DELETE /api/notebooks/{id}`: note → All Notes, anak → pindah ke parent;
//! - `DELETE /api/notes/{id}` = soft trash; `restore`/`permanent` terpisah;
//! - `updatedAt` selalu di-bump (`@updatedAt`) di setiap update.

use axum::{
    body::Bytes,
    extract::{Extension, Path, Query, State},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use sqlx::Row;

use crate::auth::AuthUser;
use crate::db::prisma_now;
use crate::error::{ApiError, ApiResult};
use crate::files::routes::list::js_parse_int;
use crate::files::serialize::dt_to_iso;
use crate::plugin::require_plugin;
use crate::state::AppState;
use crate::util::new_id;

// ────────────────────────────── util JS ──────────────────────────────

/// Truthiness JS (untuk `body.x || fallback` / `Boolean(body.x)`).
fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Number(n)) => n.as_f64().map(|f| f != 0.0 && !f.is_nan()).unwrap_or(false),
        Some(_) => true, // array / object
    }
}

/// `String(v)` JS.
fn js_string(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => match n.as_i64() {
            Some(i) => i.to_string(),
            None => n.to_string(),
        },
        Value::Null => "null".to_string(),
        Value::Array(_) => "[object Array]".to_string(),
        Value::Object(_) => "[object Object]".to_string(),
    }
}

/// `String(v || fallback)` — fallback dipakai bila `v` falsy.
fn js_string_or(v: Option<&Value>, fallback: &str) -> String {
    if truthy(v) {
        js_string(v.unwrap())
    } else {
        fallback.to_string()
    }
}

/// `req.json()` lama: body bukan JSON valid → unhandled → 500 leaky.
fn parse_body(bytes: &Bytes) -> ApiResult<Value> {
    serde_json::from_slice(bytes).map_err(|e| {
        tracing::error!(error = %e, "notes: bad json");
        ApiError::internal_leaky("Internal Server Error")
    })
}

/// `String(v)` pada field yang wajib string (Prisma validation → 500 lama).
fn js_string_strict(v: Option<&Value>) -> ApiResult<String> {
    match v {
        Some(Value::String(s)) => Ok(s.clone()),
        _ => Err(ApiError::internal_leaky("Internal Server Error")),
    }
}

// ─────────────────────────── serialisasi ───────────────────────────

/// Urutan key = urutan model Prisma `Notebook` (+ `children` bila include).
fn notebook_json(r: &sqlx::sqlite::SqliteRow, children: Option<Vec<Value>>) -> Value {
    let mut m = Map::new();
    m.insert("id".into(), json!(r.get::<String, _>("id")));
    m.insert("name".into(), json!(r.get::<String, _>("name")));
    m.insert("color".into(), json!(r.get::<String, _>("color")));
    m.insert("ownerId".into(), json!(r.get::<String, _>("ownerId")));
    m.insert(
        "parentId".into(),
        json!(r.get::<Option<String>, _>("parentId")),
    );
    m.insert("position".into(), json!(r.get::<i64, _>("position")));
    m.insert(
        "createdAt".into(),
        json!(dt_to_iso(&r.get::<String, _>("createdAt"))),
    );
    m.insert(
        "updatedAt".into(),
        json!(dt_to_iso(&r.get::<String, _>("updatedAt"))),
    );
    if let Some(ch) = children {
        m.insert("children".into(), json!(ch));
    }
    Value::Object(m)
}

/// Urutan key = urutan model Prisma `Note`.
fn note_json(r: &sqlx::sqlite::SqliteRow) -> Value {
    json!({
        "id": r.get::<String, _>("id"),
        "title": r.get::<String, _>("title"),
        "content": r.get::<String, _>("content"),
        "notebookId": r.get::<Option<String>, _>("notebookId"),
        "ownerId": r.get::<String, _>("ownerId"),
        "isPinned": r.get::<bool, _>("isPinned"),
        "isTrashed": r.get::<bool, _>("isTrashed"),
        "isStarred": r.get::<bool, _>("isStarred"),
        "tags": r.get::<Option<String>, _>("tags"),
        "createdAt": dt_to_iso(&r.get::<String, _>("createdAt")),
        "updatedAt": dt_to_iso(&r.get::<String, _>("updatedAt")),
    })
}

async fn fetch_notebook(
    state: &AppState,
    id: &str,
) -> Result<Option<sqlx::sqlite::SqliteRow>, sqlx::Error> {
    sqlx::query("SELECT * FROM Notebook WHERE id = ?")
        .bind(id)
        .fetch_optional(&state.db)
        .await
}

// ─────────────────────────── notebooks ───────────────────────────

/// `GET /api/notebooks` — daftar notebook (orderBy position) + `children`.
pub async fn notebooks_get(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> ApiResult<Json<Value>> {
    require_plugin(&state, &user, "notes").await?;
    let rows = sqlx::query("SELECT * FROM Notebook WHERE ownerId = ? ORDER BY position ASC")
        .bind(&user.id)
        .fetch_all(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;

    let mut lists = Vec::with_capacity(rows.len());
    for r in &rows {
        let id: String = r.get("id");
        let child_rows = sqlx::query("SELECT * FROM Notebook WHERE parentId = ?")
            .bind(&id)
            .fetch_all(&state.db)
            .await
            .map_err(ApiError::Sqlx)?;
        let children: Vec<Value> = child_rows.iter().map(|c| notebook_json(c, None)).collect();
        lists.push(notebook_json(r, Some(children)));
    }
    Ok(Json(json!({ "success": true, "data": { "lists": lists } })))
}

/// `POST /api/notebooks` — `if (!body.name)` → 400, validasi kedalaman 2 level.
pub async fn notebooks_post(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    body_bytes: Bytes,
) -> ApiResult<Json<Value>> {
    require_plugin(&state, &user, "notes").await?;
    let body = parse_body(&body_bytes)?;

    if !truthy(body.get("name")) {
        return Err(ApiError::bad_request("Name required"));
    }
    let mut parent_id: Option<String> = None;
    if let Some(pid) = body.get("parentId").filter(|v| truthy(Some(v))) {
        let pid = js_string(pid);
        let parent = fetch_notebook(&state, &pid).await.map_err(ApiError::Sqlx)?;
        let parent = match parent {
            Some(p) if p.get::<String, _>("ownerId") == user.id => p,
            _ => return Err(ApiError::not_found("Parent not found")),
        };
        // Cek level parent: root=0, child=1, cucu=2 — cucu tak boleh anak.
        if let Some(gpid) = parent.get::<Option<String>, _>("parentId") {
            let gp = fetch_notebook(&state, &gpid)
                .await
                .map_err(ApiError::Sqlx)?;
            if gp
                .and_then(|g| g.get::<Option<String>, _>("parentId"))
                .is_some()
            {
                return Err(ApiError::bad_request(
                    "Maximum depth reached — this notebook cannot have children",
                ));
            }
        }
        parent_id = Some(pid);
    }

    // Prisma strict: field non-string → validation error → 500 lama.
    let name = js_string_strict(body.get("name"))?;
    let color = match body.get("color").filter(|v| truthy(Some(v))) {
        Some(v) => js_string_strict(Some(v))?,
        None => "#4F8EF7".to_string(),
    };

    let now = prisma_now();
    let id = new_id();
    sqlx::query(
        "INSERT INTO Notebook (id, name, color, ownerId, parentId, position, createdAt, updatedAt) \
         VALUES (?, ?, ?, ?, ?, 0, ?, ?)",
    )
    .bind(&id)
    .bind(&name)
    .bind(&color)
    .bind(&user.id)
    .bind(&parent_id)
    .bind(&now)
    .bind(&now)
    .execute(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;

    let row = fetch_notebook(&state, &id)
        .await
        .map_err(ApiError::Sqlx)?
        .unwrap();
    let nb = notebook_json(&row, None);
    Ok(Json(
        json!({ "success": true, "data": { "notebook": nb, "list": nb } }),
    ))
}

/// `PATCH /api/notebooks` (collection) — self-check dulu, lalu parent, ada
/// `slice(0,100)`/`slice(0,20)` pada name/color.
pub async fn notebooks_patch(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    body_bytes: Bytes,
) -> ApiResult<Json<Value>> {
    require_plugin(&state, &user, "notes").await?;
    let body = parse_body(&body_bytes)?;

    let id_val = match body.get("id") {
        Some(v) if truthy(Some(v)) => v,
        _ => return Err(ApiError::bad_request("id required")),
    };
    let id = js_string(id_val);
    let existing = fetch_notebook(&state, &id).await.map_err(ApiError::Sqlx)?;
    match existing {
        Some(e) if e.get::<String, _>("ownerId") == user.id => {}
        _ => return Err(ApiError::not_found("Not found")),
    }

    let mut new_parent: Option<String> = None;
    let mut set_parent = false;
    if let Some(pid) = body.get("parentId") {
        set_parent = true;
        if truthy(Some(pid)) {
            let pid = js_string(pid);
            if pid == id {
                return Err(ApiError::bad_request("Tidak bisa pindah ke diri sendiri"));
            }
            let parent = fetch_notebook(&state, &pid).await.map_err(ApiError::Sqlx)?;
            let parent = match parent {
                Some(p) if p.get::<String, _>("ownerId") == user.id => p,
                _ => return Err(ApiError::not_found("Parent not found")),
            };
            if let Some(gpid) = parent.get::<Option<String>, _>("parentId") {
                let gp = fetch_notebook(&state, &gpid)
                    .await
                    .map_err(ApiError::Sqlx)?;
                if gp
                    .and_then(|g| g.get::<Option<String>, _>("parentId"))
                    .is_some()
                {
                    return Err(ApiError::bad_request("Maximum depth reached"));
                }
            }
            new_parent = Some(pid);
        } // falsy → null (tanpa validasi)
    }

    apply_notebook_patch(&state, &id, &body, set_parent, new_parent, true).await?;
    let row = fetch_notebook(&state, &id)
        .await
        .map_err(ApiError::Sqlx)?
        .unwrap();
    let nb = notebook_json(&row, None);
    Ok(Json(
        json!({ "success": true, "data": { "notebook": nb, "list": nb } }),
    ))
}

/// Terapkan field yang disediakan + bump `updatedAt` (`@updatedAt`).
/// `slice` = true hanya untuk rute collection (`String(x).slice(0,100/20)`);
/// rute `[id]` memakai `String(x)` mentah (quirk beda).
async fn apply_notebook_patch(
    state: &AppState,
    id: &str,
    body: &Value,
    set_parent: bool,
    parent: Option<String>,
    slice: bool,
) -> ApiResult<()> {
    let mut sets: Vec<String> = Vec::new();
    let mut name: Option<String> = None;
    let mut color: Option<String> = None;
    if let Some(v) = body.get("name") {
        sets.push("name = ?".into());
        let n = js_string(v);
        name = Some(if slice {
            n.chars().take(100).collect()
        } else {
            n
        });
    }
    if let Some(v) = body.get("color") {
        sets.push("color = ?".into());
        let c = js_string(v);
        color = Some(if slice {
            c.chars().take(20).collect()
        } else {
            c
        });
    }
    if set_parent {
        sets.push("parentId = ?".into());
    }
    sets.push("updatedAt = ?".into());

    let sql = format!("UPDATE Notebook SET {} WHERE id = ?", sets.join(", "));
    let mut q = sqlx::query(&sql);
    if let Some(n) = &name {
        q = q.bind(n);
    }
    if let Some(c) = &color {
        q = q.bind(c);
    }
    if set_parent {
        q = q.bind(parent);
    }
    q = q.bind(prisma_now()).bind(id);
    q.execute(&state.db).await.map_err(ApiError::Sqlx)?;
    Ok(())
}

/// `PATCH /api/notebooks/{id}` — tanpa slice name/color; urutan validasi
/// parent → self (kebalikan collection route).
pub async fn notebook_patch(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(id): Path<String>,
    body_bytes: Bytes,
) -> ApiResult<Json<Value>> {
    require_plugin(&state, &user, "notes").await?;
    // Urutan lama: `req.json()` dulu, baru lookup (404 sesudah parse).
    let body = parse_body(&body_bytes)?;
    let existing = fetch_notebook(&state, &id).await.map_err(ApiError::Sqlx)?;
    match existing {
        Some(e) if e.get::<String, _>("ownerId") == user.id => {}
        _ => return Err(ApiError::not_found("Not found")),
    }

    let mut new_parent: Option<String> = None;
    let mut set_parent = false;
    if let Some(pid) = body.get("parentId") {
        set_parent = true;
        if truthy(Some(pid)) {
            let pid = js_string(pid);
            let parent = fetch_notebook(&state, &pid).await.map_err(ApiError::Sqlx)?;
            let parent = match parent {
                Some(p) if p.get::<String, _>("ownerId") == user.id => p,
                _ => return Err(ApiError::not_found("Parent not found")),
            };
            if let Some(gpid) = parent.get::<Option<String>, _>("parentId") {
                let gp = fetch_notebook(&state, &gpid)
                    .await
                    .map_err(ApiError::Sqlx)?;
                if gp
                    .and_then(|g| g.get::<Option<String>, _>("parentId"))
                    .is_some()
                {
                    return Err(ApiError::bad_request("Maximum depth"));
                }
            }
            if pid == id {
                return Err(ApiError::bad_request("Tidak bisa pindah ke diri sendiri"));
            }
            new_parent = Some(pid);
        }
    }
    apply_notebook_patch(&state, &id, &body, set_parent, new_parent, false).await?;

    let row = fetch_notebook(&state, &id)
        .await
        .map_err(ApiError::Sqlx)?
        .unwrap();
    let nb = notebook_json(&row, None);
    Ok(Json(json!({ "success": true, "data": { "notebook": nb } })))
}

/// `DELETE /api/notebooks/{id}` — note → All Notes, anak → pindah ke parent.
pub async fn notebook_delete(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    require_plugin(&state, &user, "notes").await?;
    let existing = fetch_notebook(&state, &id).await.map_err(ApiError::Sqlx)?;
    let nb = match existing {
        Some(e) if e.get::<String, _>("ownerId") == user.id => e,
        _ => return Err(ApiError::not_found("Not found")),
    };

    sqlx::query("UPDATE Note SET notebookId = NULL WHERE notebookId = ?")
        .bind(&id)
        .execute(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
    sqlx::query("UPDATE Notebook SET parentId = ? WHERE parentId = ?")
        .bind(nb.get::<Option<String>, _>("parentId"))
        .bind(&id)
        .execute(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
    sqlx::query("DELETE FROM Notebook WHERE id = ?")
        .bind(&id)
        .execute(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
    Ok(Json(json!({ "success": true })))
}

// ────────────────────────────── notes ──────────────────────────────

#[derive(Debug, Deserialize)]
pub struct NotesQuery {
    #[serde(rename = "notebookId")]
    notebook_id: Option<String>,
    q: Option<String>,
    pinned: Option<String>,
    tag: Option<String>,
    trash: Option<String>,
    limit: Option<String>,
    cursor: Option<String>,
}

/// `GET /api/notes` — filter + cursor pagination + quirk limit/nextCursor.
pub async fn notes_get(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Query(q): Query<NotesQuery>,
) -> ApiResult<Json<Value>> {
    require_plugin(&state, &user, "notes").await?;

    // WHERE dinamis — urutan bind = urutan placeholder.
    enum Arg {
        S(String),
        I(i64),
    }
    let mut conds: Vec<String> = vec!["ownerId = ?".into(), "isTrashed = ?".into()];
    let mut args: Vec<Arg> = vec![
        Arg::S(user.id.clone()),
        Arg::I(if q.trash.as_deref() == Some("true") {
            1
        } else {
            0
        }),
    ];

    if let Some(nb) = q.notebook_id.as_deref().filter(|s| !s.is_empty()) {
        if nb == "none" {
            conds.push("notebookId IS NULL".into());
        } else {
            conds.push("notebookId = ?".into());
            args.push(Arg::S(nb.to_string()));
        }
    }
    if q.pinned.as_deref() == Some("true") {
        conds.push("isPinned = 1".into());
    }
    let tag = q.tag.as_deref().unwrap_or("");
    let tag: String = tag.chars().take(50).collect();
    if !tag.is_empty() {
        conds.push("tags LIKE ?".into());
        args.push(Arg::S(format!("%{tag}%")));
    }
    // `q`: trim dulu, lalu slice(0,100).
    let search = q.q.as_deref().unwrap_or("").trim();
    let search: String = search.chars().take(100).collect();
    if !search.is_empty() {
        conds.push("(title LIKE ? OR content LIKE ?)".into());
        let pat = format!("%{search}%");
        args.push(Arg::S(pat.clone()));
        args.push(Arg::S(pat));
    }

    // limit — identik `Math.min(parseInt(raw || "100"), 100)`.
    let limit: i64 = match q.limit.as_deref().filter(|s| !s.is_empty()) {
        None => 100,
        Some(raw) => match js_parse_int(raw) {
            // NaN → Prisma take NaN → error → catch lama 500 "Internal error".
            None => return Err(ApiError::internal_leaky("Internal error")),
            Some(n) if n < 0 => n.unsigned_abs() as i64,
            Some(n) => n.min(100),
        },
    };

    let where_sql = conds.join(" AND ");
    let sql = format!(
        "WITH filt AS (SELECT * FROM Note WHERE {where_sql}), \
         ord AS (SELECT *, ROW_NUMBER() OVER (ORDER BY isPinned DESC, updatedAt DESC) AS rn FROM filt) \
         SELECT * FROM ord \
         WHERE rn > COALESCE((SELECT rn FROM ord WHERE id = ?), ?) \
         ORDER BY rn ASC LIMIT ?"
    );
    let mut query = sqlx::query(&sql);
    for a in args {
        query = match a {
            Arg::S(s) => query.bind(s),
            Arg::I(i) => query.bind(i),
        };
    }
    let query = query
        .bind(q.cursor.as_deref())
        .bind(if q.cursor.is_some() {
            999999999999i64
        } else {
            0
        })
        .bind(limit);
    let rows = query.fetch_all(&state.db).await.map_err(|e| {
        tracing::error!(error = %e, "GET /api/notes");
        ApiError::internal_leaky("Internal error")
    })?;

    let notes: Vec<Value> = rows.iter().map(note_json).collect();

    // nextCursor — `notes.length === limit ? last.id : null`; `limit=0`
    // → array kosong → `undefined` → kunci TIDAK diterbitkan (quirk JSON).
    let mut data = Map::new();
    data.insert("notes".into(), json!(notes));
    if notes.len() as i64 == limit {
        if let Some(last) = notes.last() {
            data.insert(
                "nextCursor".into(),
                last.get("id").cloned().unwrap_or(Value::Null),
            );
        }
    } else {
        data.insert("nextCursor".into(), Value::Null);
    }
    Ok(Json(
        json!({ "success": true, "data": Value::Object(data) }),
    ))
}

/// `POST /api/notes` — `title || "Untitled"` slice 200, content slice 100000.
pub async fn notes_post(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    body_bytes: Bytes,
) -> ApiResult<Json<Value>> {
    require_plugin(&state, &user, "notes").await?;
    let body = parse_body(&body_bytes)?;

    let mut title = js_string_or(body.get("title"), "Untitled");
    title = title.chars().take(200).collect();
    let title = if title.is_empty() {
        "Untitled".to_string()
    } else {
        title
    };
    let content = js_string_or(body.get("content"), "");
    let content: String = content.chars().take(100_000).collect();
    let tags = body
        .get("tags")
        .filter(|v| truthy(Some(v)))
        .map(|v| js_string(v).chars().take(500).collect::<String>());
    let mut notebook_id: Option<String> = None;
    if let Some(nb) = body.get("notebookId").filter(|v| truthy(Some(v))) {
        let nb = js_string(nb);
        let row = fetch_notebook(&state, &nb).await.map_err(ApiError::Sqlx)?;
        match row {
            Some(r) if r.get::<String, _>("ownerId") == user.id => notebook_id = Some(nb),
            _ => return Err(ApiError::bad_request("Invalid notebook")),
        }
    }
    let is_pinned = truthy(body.get("isPinned"));

    let now = prisma_now();
    let id = new_id();
    sqlx::query(
        "INSERT INTO Note (id, title, content, notebookId, ownerId, isPinned, isTrashed, isStarred, tags, createdAt, updatedAt) \
         VALUES (?, ?, ?, ?, ?, ?, 0, 0, ?, ?, ?)",
    )
    .bind(&id)
    .bind(&title)
    .bind(&content)
    .bind(&notebook_id)
    .bind(&user.id)
    .bind(is_pinned)
    .bind(&tags)
    .bind(&now)
    .bind(&now)
    .execute(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;

    let row = sqlx::query("SELECT * FROM Note WHERE id = ?")
        .bind(&id)
        .fetch_one(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
    Ok(Json(
        json!({ "success": true, "data": { "note": note_json(&row) } }),
    ))
}

/// `GET /api/notes/{id}` — include `notebook {id,name,color}` (tanpa plugin).
pub async fn note_get(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let note = sqlx::query("SELECT * FROM Note WHERE id = ?")
        .bind(&id)
        .fetch_optional(&state.db)
        .await
        .map_err(|e| {
            tracing::error!(error = %e, "GET note");
            ApiError::internal_leaky("Internal server error")
        })?;
    let note = match note {
        Some(n) if n.get::<String, _>("ownerId") == user.id => n,
        _ => return Err(ApiError::not_found("Not found")),
    };

    let mut out = note_json(&note);
    // Prisma include pada relasi nullable → kunci selalu ada (`null` bila
    // note tidak punya notebook).
    let notebook = match note.get::<Option<String>, _>("notebookId") {
        Some(nb) => {
            let row = sqlx::query("SELECT id, name, color FROM Notebook WHERE id = ?")
                .bind(nb)
                .fetch_optional(&state.db)
                .await
                .map_err(|e| {
                    tracing::error!(error = %e, "GET note notebook");
                    ApiError::internal_leaky("Internal server error")
                })?;
            row.map(|r| {
                json!({
                    "id": r.get::<String, _>("id"),
                    "name": r.get::<String, _>("name"),
                    "color": r.get::<String, _>("color"),
                })
            })
        }
        None => None,
    };
    if let Some(obj) = out.as_object_mut() {
        obj.insert("notebook".into(), notebook.unwrap_or(Value::Null));
    }
    Ok(Json(json!({ "success": true, "data": { "note": out } })))
}

/// `PATCH /api/notes/{id}` — lookup dulu (404 sebelum baca body), `trim` pada
/// title, validasi notebook, tanpa include relasi pada balasan.
pub async fn note_patch(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(id): Path<String>,
    body_bytes: Bytes,
) -> ApiResult<Json<Value>> {
    let existing = sqlx::query("SELECT * FROM Note WHERE id = ?")
        .bind(&id)
        .fetch_optional(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
    match existing {
        Some(e) if e.get::<String, _>("ownerId") == user.id => {}
        _ => return Err(ApiError::not_found("Not found")),
    }
    let body = parse_body(&body_bytes)?;

    // (placeholder, bind) — urutan kolom update bebas, urutan bind = placeholder.
    enum B {
        S(Option<String>),
        I(i64),
    }
    let mut sets: Vec<String> = Vec::new();
    let mut binds: Vec<B> = Vec::new();

    if let Some(v) = body.get("title") {
        let mut t: String = js_string(v).trim().to_string().chars().take(200).collect();
        if t.is_empty() {
            t = "Untitled".into();
        }
        sets.push("title = ?".into());
        binds.push(B::S(Some(t)));
    }
    if let Some(v) = body.get("content") {
        let c: String = js_string(v).chars().take(100_000).collect();
        sets.push("content = ?".into());
        binds.push(B::S(Some(c)));
    }
    if let Some(v) = body.get("notebookId") {
        sets.push("notebookId = ?".into());
        if v.is_null() || v.as_str() == Some("") {
            binds.push(B::S(None));
        } else {
            let nb = js_string(v);
            let row = fetch_notebook(&state, &nb).await.map_err(ApiError::Sqlx)?;
            match row {
                Some(r) if r.get::<String, _>("ownerId") == user.id => binds.push(B::S(Some(nb))),
                _ => return Err(ApiError::bad_request("Invalid notebook")),
            }
        }
    }
    if let Some(v) = body.get("isPinned") {
        sets.push("isPinned = ?".into());
        binds.push(B::I(if truthy(Some(v)) { 1 } else { 0 }));
    }
    if let Some(v) = body.get("tags") {
        sets.push("tags = ?".into());
        if truthy(Some(v)) {
            let t: String = js_string(v).chars().take(500).collect();
            binds.push(B::S(Some(t)));
        } else {
            binds.push(B::S(None));
        }
    }
    sets.push("updatedAt = ?".into());
    binds.push(B::S(Some(prisma_now())));

    let sql = format!("UPDATE Note SET {} WHERE id = ?", sets.join(", "));
    let mut q = sqlx::query(&sql);
    for b in binds {
        q = match b {
            B::S(s) => q.bind(s),
            B::I(i) => q.bind(i),
        };
    }
    q = q.bind(&id);
    q.execute(&state.db).await.map_err(|e| {
        tracing::error!(error = %e, "PATCH note");
        ApiError::internal_leaky("Internal server error")
    })?;

    let row = sqlx::query("SELECT * FROM Note WHERE id = ?")
        .bind(&id)
        .fetch_one(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
    Ok(Json(
        json!({ "success": true, "data": { "note": note_json(&row) } }),
    ))
}

/// `DELETE /api/notes/{id}` — soft trash.
pub async fn note_delete(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let existing = sqlx::query("SELECT * FROM Note WHERE id = ?")
        .bind(&id)
        .fetch_optional(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
    match existing {
        Some(e) if e.get::<String, _>("ownerId") == user.id => {}
        _ => return Err(ApiError::not_found("Not found")),
    }
    sqlx::query("UPDATE Note SET isTrashed = 1, updatedAt = ? WHERE id = ?")
        .bind(prisma_now())
        .bind(&id)
        .execute(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
    Ok(Json(json!({ "success": true })))
}

/// `DELETE /api/notes/{id}/permanent` — hapus baris (cascade versi/komentar).
pub async fn note_permanent(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let existing = sqlx::query("SELECT * FROM Note WHERE id = ?")
        .bind(&id)
        .fetch_optional(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
    match existing {
        Some(e) if e.get::<String, _>("ownerId") == user.id => {}
        _ => return Err(ApiError::not_found("Not found")),
    }
    sqlx::query("DELETE FROM Note WHERE id = ?")
        .bind(&id)
        .execute(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
    Ok(Json(json!({ "success": true })))
}

/// `POST /api/notes/{id}/restore` — keluar dari trash.
pub async fn note_restore(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let existing = sqlx::query("SELECT * FROM Note WHERE id = ?")
        .bind(&id)
        .fetch_optional(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
    match existing {
        Some(e) if e.get::<String, _>("ownerId") == user.id => {}
        _ => return Err(ApiError::not_found("Not found")),
    }
    sqlx::query("UPDATE Note SET isTrashed = 0, updatedAt = ? WHERE id = ?")
        .bind(prisma_now())
        .bind(&id)
        .execute(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
    let row = sqlx::query("SELECT * FROM Note WHERE id = ?")
        .bind(&id)
        .fetch_one(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
    Ok(Json(
        json!({ "success": true, "data": { "note": note_json(&row) } }),
    ))
}
