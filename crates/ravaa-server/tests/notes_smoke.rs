#![cfg(not(feature = "postgres"))]
//! Integration test rute notes/notebooks — mirror `app/api/notes/*` +
//! `app/api/notebooks/*`: gate plugin, kedalaman notebook 3 level, quirk
//! `limit`/`nextCursor`, soft-trash/restore/permanent, include relasi.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use ravaa_server::{
    build_app,
    config::{Config, CorsOrigins},
    db,
    state::AppState,
};
use serde_json::Value;
use sqlx::Row;
use std::path::PathBuf;
use std::sync::Arc;
use tower::ServiceExt;

fn test_config(db_path: PathBuf) -> Config {
    Config {
        storage_backend: Default::default(),
        s3_bucket: None,
        s3_region: "us-east-1".to_string(),
        s3_endpoint: None,
        s3_access_key_id: None,
        s3_secret_access_key: None,
        jwt_secret: b"test-secret-test-secret-test-secret".to_vec(),
        database_url: format!("file:{}", db_path.display()),
        database_path: db_path,
        upload_dir: std::env::temp_dir().join("ravaa-test-uploads"),
        static_dir: std::env::temp_dir().join("ravaa-test-dist-missing"),
        port: 0,
        is_production: false,
        trash_retention_days: 30,
        max_login_attempts: 5,
        login_lockout_minutes: 15,
        cors_origins: CorsOrigins::Any,
        max_body_size: 1024 * 1024,
        db_max_connections: 4,
    }
}

fn json_body(value: Value) -> Body {
    Body::from(serde_json::to_vec(&value).unwrap())
}

async fn body_json(res: axum::response::Response) -> Value {
    let bytes = to_bytes(res.into_body(), usize::MAX).await.unwrap();
    let text = String::from_utf8_lossy(&bytes);
    serde_json::from_str(&text).unwrap_or_else(|_| panic!("bukan JSON: {text}"))
}

async fn login(app: &axum::Router, email: &str, password: &str) -> String {
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/login")
                .header(header::CONTENT_TYPE, "application/json")
                .body(json_body(
                    serde_json::json!({ "email": email, "password": password }),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK, "login {email}");
    res.headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .find(|v| v.to_str().unwrap().starts_with("token="))
        .expect("cookie token")
        .to_str()
        .unwrap()
        .trim_start_matches("token=")
        .split(';')
        .next()
        .unwrap()
        .to_string()
}

async fn send(
    app: &axum::Router,
    method: &str,
    uri: &str,
    token: &str,
    body: Value,
) -> (StatusCode, Value) {
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method(method)
                .uri(uri)
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::COOKIE, format!("token={token}"))
                .body(json_body(body))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = res.status();
    (status, body_json(res).await)
}

async fn get(app: &axum::Router, uri: &str, token: &str) -> (StatusCode, Value) {
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(uri)
                .header(header::COOKIE, format!("token={token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let status = res.status();
    (status, body_json(res).await)
}

async fn insert_user(pool: &sqlx::SqlitePool, id: &str, email: &str) {
    let hash = bcrypt::hash("secret123", 12).unwrap();
    sqlx::query(
        "INSERT INTO User (id, email, password, fullName, role, storageLimit, storageUsed, isActive, createdAt, updatedAt) \
         VALUES (?, ?, ?, ?, 'user', 5368709120, 0, 1, ?, ?)",
    )
    .bind(id)
    .bind(email)
    .bind(&hash)
    .bind(id)
    .bind(db::prisma_now())
    .bind(db::prisma_now())
    .execute(pool)
    .await
    .expect("insert user");
}

#[tokio::test]
async fn notes_and_notebooks_flow() {
    let db_path =
        std::env::temp_dir().join(format!("ravaa-drive-test-notes-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&db_path);
    let pool = db::connect(&db_path).await.expect("buka db");
    insert_user(&pool, "n-1", "notes@ravaa.local").await;

    let app = build_app(AppState::new(
        Arc::new(test_config(db_path.clone())),
        pool.clone(),
    ));
    let t = login(&app, "notes@ravaa.local", "secret123").await;

    // ── 1. Plugin gate: tanpa UserPlugin → 403 pesan persis ──────────
    let (st, v) = get(&app, "/api/notes", &t).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "{v}");
    assert_eq!(v["error"], "Plugin notes not enabled for this user");
    let (st, v) = get(&app, "/api/notebooks", &t).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "{v}");
    // Rute [id] TANPA plugin check (quirk) → 404, bukan 403.
    let (st, v) = send(
        &app,
        "PATCH",
        "/api/notes/tidak-ada",
        &t,
        serde_json::json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND, "{v}");

    // Aktifkan plugin notes.
    sqlx::query(
        "INSERT INTO UserPlugin (id, userId, pluginId, enabled, createdAt, updatedAt) \
         VALUES ('up-n1', 'n-1', 'notes', 1, ?, ?)",
    )
    .bind(db::prisma_now())
    .bind(db::prisma_now())
    .execute(&pool)
    .await
    .unwrap();

    // ── 2. Notebooks: name wajib, kedalaman maks 3 level ──────────────
    let (st, v) = send(&app, "POST", "/api/notebooks", &t, serde_json::json!({})).await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"], "Name required");

    let mk =
        |name: &str, parent: Option<&str>| serde_json::json!({ "name": name, "parentId": parent });
    let (st, v) = send(&app, "POST", "/api/notebooks", &t, mk("Level0", None)).await;
    assert_eq!(st, StatusCode::OK, "create root: {v}");
    let a = v["data"]["notebook"]["id"].as_str().unwrap().to_string();
    // Bentuk balasan collection POST: `notebook` DAN `list` identik.
    assert_eq!(v["data"]["notebook"], v["data"]["list"]);
    assert_eq!(v["data"]["notebook"]["color"], "#4F8EF7");

    let (st, v) = send(&app, "POST", "/api/notebooks", &t, mk("Level1", Some(&a))).await;
    assert_eq!(st, StatusCode::OK, "create child: {v}");
    let b = v["data"]["notebook"]["id"].as_str().unwrap().to_string();
    let (st, v) = send(&app, "POST", "/api/notebooks", &t, mk("Level2", Some(&b))).await;
    assert_eq!(st, StatusCode::OK, "create grandchild: {v}");
    let c = v["data"]["notebook"]["id"].as_str().unwrap().to_string();

    // Cucu (Level2) tak boleh punya anak.
    let (st, v) = send(&app, "POST", "/api/notebooks", &t, mk("Level3", Some(&c))).await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(
        v["error"],
        "Maximum depth reached — this notebook cannot have children"
    );
    // Parent milik orang lain → 404 "Parent not found".
    let (st, v) = send(
        &app,
        "POST",
        "/api/notebooks",
        &t,
        mk("X", Some("notebook-orang-lain")),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND, "{v}");
    assert_eq!(v["error"], "Parent not found");

    // GET lists — root punya `children` berisi Level1.
    let (st, v) = get(&app, "/api/notebooks", &t).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let lists = v["data"]["lists"].as_array().unwrap();
    assert_eq!(
        lists.len(),
        3,
        "3 root? tidak — semua notebook milik sendiri: {}",
        lists.len()
    );
    let level0 = lists.iter().find(|l| l["id"] == a.as_str()).unwrap();
    let children = level0["children"].as_array().unwrap();
    assert_eq!(children.len(), 1);
    assert_eq!(children[0]["name"], "Level1");
    // Anak TANPA key `children` (include satu tingkat).
    assert!(children[0].get("children").is_none());

    // ── 3. PATCH collection: id wajib, self-move, slice(0,100) ────────
    let (st, v) = send(&app, "PATCH", "/api/notebooks", &t, serde_json::json!({})).await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"], "id required");
    let (st, v) = send(
        &app,
        "PATCH",
        "/api/notebooks",
        &t,
        serde_json::json!({ "id": a, "parentId": a }),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"], "Tidak bisa pindah ke diri sendiri");

    let long_name: String = "x".repeat(150);
    let (st, v) = send(
        &app,
        "PATCH",
        "/api/notebooks",
        &t,
        serde_json::json!({ "id": a, "name": long_name }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(
        v["data"]["notebook"]["name"].as_str().unwrap().len(),
        100,
        "collection PATCH memotong name ke 100"
    );

    // ── 4. PATCH [id]: TANPA slice (quirk beda dari collection) ───────
    let (st, v) = send(
        &app,
        "PATCH",
        &format!("/api/notebooks/{b}"),
        &t,
        serde_json::json!({ "name": long_name }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(
        v["data"]["notebook"]["name"].as_str().unwrap().len(),
        150,
        "PATCH [id] tanpa slice"
    );

    // ── 5. Notes: default title, filter, quirk limit ──────────────────
    let (st, v) = send(
        &app,
        "POST",
        "/api/notes",
        &t,
        serde_json::json!({ "content": "isi pertama", "notebookId": b }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "create note: {v}");
    assert_eq!(v["data"]["note"]["title"], "Untitled");
    assert_eq!(v["data"]["note"]["notebookId"], b.as_str());
    assert_eq!(v["data"]["note"]["isTrashed"], false);
    let n1 = v["data"]["note"]["id"].as_str().unwrap().to_string();
    let n1_updated = v["data"]["note"]["updatedAt"].as_str().unwrap().to_string();
    assert!(n1_updated.ends_with('Z'), "ISO ala Prisma: {n1_updated}");

    let (st, v) = send(
        &app,
        "POST",
        "/api/notes",
        &t,
        serde_json::json!({ "title": "Catatan kedua", "content": "belajar rust", "isPinned": true }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let n2 = v["data"]["note"]["id"].as_str().unwrap().to_string();
    assert_eq!(v["data"]["note"]["isPinned"], true);

    // Notebook milik orang lain → 400 "Invalid notebook".
    let (st, v) = send(
        &app,
        "POST",
        "/api/notes",
        &t,
        serde_json::json!({ "title": "x", "notebookId": "nb-orang" }),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"], "Invalid notebook");

    // GET: pinned dulu (isPinned DESC, updatedAt DESC).
    let (st, v) = get(&app, "/api/notes", &t).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let notes = v["data"]["notes"].as_array().unwrap();
    assert_eq!(notes.len(), 2);
    assert_eq!(notes[0]["id"], n2.as_str(), "pinned di atas");
    assert!(v["data"].get("nextCursor").is_some());

    // Filter notebookId=none → hanya note tanpa notebook.
    let (st, v) = get(&app, "/api/notes?notebookId=none", &t).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let notes = v["data"]["notes"].as_array().unwrap();
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0]["id"], n2.as_str());

    // Filter q (trim + contains) — "belajar rust" ada di n2.
    let (st, v) = get(&app, "/api/notes?q=%20rust%20", &t).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let notes = v["data"]["notes"].as_array().unwrap();
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0]["id"], n2.as_str());

    // limit=0 → `nextCursor` KELUAR dari JSON (undefined quirk).
    let (st, v) = get(&app, "/api/notes?limit=0", &t).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert!(v["data"]["notes"].as_array().unwrap().is_empty());
    assert!(
        v["data"].get("nextCursor").is_none(),
        "limit=0 → nextCursor undefined hilang: {v}"
    );

    // limit=abc → parseInt NaN → 500 "Internal error" (pesan khas rute ini).
    let (st, v) = get(&app, "/api/notes?limit=abc", &t).await;
    assert_eq!(st, StatusCode::INTERNAL_SERVER_ERROR, "{v}");
    assert_eq!(v["error"], "Internal error");

    // limit=-2 → |n| sebagai LIMIT (empiris Prisma), tanpa error.
    let (st, v) = get(&app, "/api/notes?limit=-2", &t).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["notes"].as_array().unwrap().len(), 2);

    // limit=500 → cap 100 (data cuma 2 → tetap 2, cap tak terlihat).
    let (_st, v) = get(&app, "/api/notes?limit=500", &t).await;
    assert_eq!(v["success"], true);

    // Cursor: halus → nextCursor = id telanjang; pakai → sisa 1 note.
    let (st, v) = get(&app, "/api/notes?limit=1", &t).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let cursor = v["data"]["nextCursor"].as_str().unwrap().to_string();
    assert_eq!(cursor, n2, "nextCursor = id mentah");
    let (st, v) = get(&app, &format!("/api/notes?limit=1&cursor={cursor}"), &t).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let notes = v["data"]["notes"].as_array().unwrap();
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0]["id"], n1.as_str());
    // Quirk: `notes.length === limit` → nextCursor TETAP diterbitkan walau
    // halaman terakhir (n1) — frontend lama memanggil sekali lagi lalu kosong.
    assert_eq!(
        v["data"]["nextCursor"].as_str(),
        Some(n1.as_str()),
        "length==limit → cursor tetap ada"
    );
    let (st, v) = get(&app, &format!("/api/notes?limit=1&cursor={n1}"), &t).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert!(v["data"]["notes"].as_array().unwrap().is_empty());
    assert!(v["data"]["nextCursor"].is_null(), "habis → null");
    // Cursor tak ada di hasil → kosong (perilaku Prisma startAt).
    let (st, v) = get(&app, "/api/notes?cursor=hilang", &t).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert!(v["data"]["notes"].as_array().unwrap().is_empty());

    // ── 6. PATCH note: trim+slice title, include notebook di GET ──────
    let (st, v) = send(
        &app,
        "PATCH",
        &format!("/api/notes/{n1}"),
        &t,
        serde_json::json!({ "title": "  berubah  ", "tags": "rust,axum" }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["note"]["title"], "berubah", "trim dulu");
    assert_eq!(v["data"]["note"]["tags"], "rust,axum");
    // PATCH balasan TANPA include relasi (quirk).
    assert!(v["data"]["note"].get("notebook").is_none());

    let (st, v) = get(&app, &format!("/api/notes/{n1}"), &t).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["note"]["notebook"]["id"], b.as_str());
    // Nama Level1 sudah ditimpa 150 char di langkah 4 (PATCH [id] tanpa slice).
    assert_eq!(
        v["data"]["note"]["notebook"]["name"]
            .as_str()
            .unwrap()
            .len(),
        150
    );
    let (st, v) = get(&app, &format!("/api/notes/{n2}"), &t).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert!(
        v["data"]["note"]["notebook"].is_null(),
        "note tanpa notebook → notebook:null (key tetap ada)"
    );

    // ── 7. Soft trash → tampil di ?trash=true → restore → permanent ───
    let (st, v) = send(
        &app,
        "DELETE",
        &format!("/api/notes/{n1}"),
        &t,
        serde_json::json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert!(v.get("data").is_none(), "DELETE balas tanpa data");
    let (st, v) = get(&app, "/api/notes?trash=true", &t).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["notes"].as_array().unwrap().len(), 1);
    let (_st, v) = get(&app, "/api/notes", &t).await;
    assert_eq!(
        v["data"]["notes"].as_array().unwrap().len(),
        1,
        "hilang dari aktif"
    );

    let (st, v) = send(
        &app,
        "POST",
        &format!("/api/notes/{n1}/restore"),
        &t,
        serde_json::json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["note"]["isTrashed"], false);

    let (st, v) = send(
        &app,
        "DELETE",
        &format!("/api/notes/{n1}/permanent"),
        &t,
        serde_json::json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let (st, v) = get(&app, &format!("/api/notes/{n1}"), &t).await;
    assert_eq!(st, StatusCode::NOT_FOUND, "{v}");

    // ── 8. DELETE notebook → note pindah ke All Notes, anak reparent ──
    // Pindahkan n2 (masih hidup) ke notebook b dulu supaya ada korban.
    let (st, v) = send(
        &app,
        "PATCH",
        &format!("/api/notes/{n2}"),
        &t,
        serde_json::json!({ "notebookId": b }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["note"]["notebookId"], b.as_str());

    let (st, v) = send(
        &app,
        "DELETE",
        &format!("/api/notebooks/{b}"),
        &t,
        serde_json::json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let row = sqlx::query("SELECT parentId FROM Notebook WHERE id = ?")
        .bind(&c)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(
        row.get::<Option<String>, _>("parentId").as_deref(),
        Some(a.as_str()),
        "anak notebook pindah ke parent terhapus"
    );
    // Note di dalam notebook terhapus → notebookId NULL (All Notes).
    let row = sqlx::query("SELECT notebookId FROM Note WHERE id = ?")
        .bind(&n2)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(row.get::<Option<String>, _>("notebookId").is_none());

    let _ = std::fs::remove_file(&db_path);
}
