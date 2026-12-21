#![cfg(not(feature = "postgres"))]
//! Integration test rute todos/todo-lists — mirror `app/api/todos/*` +
//! `app/api/todo-lists/*`: gate plugin, urutan khas, quirk dueDate/priority,
//! activity log, FK SET NULL.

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
async fn todos_and_lists_flow() {
    let db_path =
        std::env::temp_dir().join(format!("ravaa-drive-test-todos-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&db_path);
    let pool = db::connect(&db_path).await.expect("buka db");
    insert_user(&pool, "t-1", "todos@ravaa.local").await;

    let app = build_app(AppState::new(
        Arc::new(test_config(db_path.clone())),
        pool.clone(),
    ));
    let t = login(&app, "todos@ravaa.local", "secret123").await;

    // ── 1. Plugin gate (tasks) — 403 + pesan persis ──────────────────
    let (st, v) = get(&app, "/api/todos", &t).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "{v}");
    assert_eq!(v["error"], "Plugin tasks not enabled for this user");
    let (st, v) = get(&app, "/api/todo-lists", &t).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "{v}");
    // Rute [id] TANPA plugin check → 404, bukan 403.
    let (st, v) = send(
        &app,
        "DELETE",
        "/api/todos/tidak-ada",
        &t,
        serde_json::json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND, "{v}");

    sqlx::query(
        "INSERT INTO UserPlugin (id, userId, pluginId, enabled, createdAt, updatedAt) \
         VALUES ('up-t1', 't-1', 'tasks', 1, ?, ?)",
    )
    .bind(db::prisma_now())
    .bind(db::prisma_now())
    .execute(&pool)
    .await
    .unwrap();

    // ── 2. Todo-lists: default name, _count, slice(100) ──────────────
    let (st, v) = send(&app, "POST", "/api/todo-lists", &t, serde_json::json!({})).await;
    assert_eq!(st, StatusCode::OK, "create list: {v}");
    assert_eq!(v["data"]["list"]["name"], "Untitled List");
    assert_eq!(v["data"]["list"]["color"], "#4F8EF7");
    let l1 = v["data"]["list"]["id"].as_str().unwrap().to_string();

    let long: String = "x".repeat(150);
    let (st, v) = send(
        &app,
        "POST",
        "/api/todo-lists",
        &t,
        serde_json::json!({ "name": long }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(
        v["data"]["list"]["name"].as_str().unwrap().len(),
        100,
        "name slice(0,100)"
    );
    let l2 = v["data"]["list"]["id"].as_str().unwrap().to_string();

    // GET lists — orderBy position + _count.todos.
    let (st, v) = get(&app, "/api/todo-lists", &t).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let lists = v["data"]["lists"].as_array().unwrap();
    assert_eq!(lists.len(), 2);
    assert!(lists[0].get("_count").is_some());
    assert_eq!(lists[0]["_count"]["todos"], 0);

    // PATCH: name slice 100; color non-string → 500 (Prisma validation).
    let (st, v) = send(
        &app,
        "PATCH",
        &format!("/api/todo-lists/{l1}"),
        &t,
        serde_json::json!({ "name": long }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["list"]["name"].as_str().unwrap().len(), 100);
    let (st, v) = send(
        &app,
        "PATCH",
        &format!("/api/todo-lists/{l1}"),
        &t,
        serde_json::json!({ "color": 42 }),
    )
    .await;
    assert_eq!(st, StatusCode::INTERNAL_SERVER_ERROR, "{v}");

    // ── 3. Todos: default priority, validasi list, activity log ──────
    let (st, v) = send(
        &app,
        "POST",
        "/api/todos",
        &t,
        serde_json::json!({ "title": "Tugas tinggi", "priority": "HIGH", "listId": l1 }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "create todo: {v}");
    assert_eq!(v["data"]["todo"]["priority"], "HIGH");
    assert_eq!(v["data"]["todo"]["isCompleted"], false);
    assert!(v["data"]["todo"]["dueDate"].is_null());
    let t_high = v["data"]["todo"]["id"].as_str().unwrap().to_string();

    // priority tak valid → fallback MEDIUM (quirk tanpa validasi).
    let (st, v) = send(
        &app,
        "POST",
        "/api/todos",
        &t,
        serde_json::json!({ "title": "Default", "priority": "URGENT" }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["todo"]["priority"], "MEDIUM");
    let t_med = v["data"]["todo"]["id"].as_str().unwrap().to_string();

    let (st, v) = send(
        &app,
        "POST",
        "/api/todos",
        &t,
        serde_json::json!({ "title": "Rendah", "priority": "LOW", "dueDate": "2026-01-01" }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let t_low = v["data"]["todo"]["id"].as_str().unwrap().to_string();
    // dueDate disimpan sebagai ISO Prisma-like.
    assert!(
        v["data"]["todo"]["dueDate"]
            .as_str()
            .unwrap()
            .starts_with("2026-01-01T00:00:00"),
        "{}",
        v["data"]["todo"]["dueDate"]
    );

    // dueDate Invalid Date → 500 (quirk Prisma).
    let (st, v) = send(
        &app,
        "POST",
        "/api/todos",
        &t,
        serde_json::json!({ "title": "x", "dueDate": "bukan-tanggal" }),
    )
    .await;
    assert_eq!(st, StatusCode::INTERNAL_SERVER_ERROR, "{v}");

    // listId milik orang lain → 400 "Invalid list".
    let (st, v) = send(
        &app,
        "POST",
        "/api/todos",
        &t,
        serde_json::json!({ "title": "x", "listId": "list-orang" }),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"], "Invalid list");

    // Activity `create`/`todo` tercatat (fire-and-forget → tunggu sebentar).
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    let row = sqlx::query("SELECT COUNT(*) AS c FROM Activity WHERE targetType = 'todo'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(row.get::<i64, _>("c") >= 1, "activity create/todo tercatat");

    // ── 4. Urutan khas: isCompleted ASC, priority DESC (teks), dueDate ─
    // Tandai t_med selesai → pindah ke bawah.
    let (st, v) = send(
        &app,
        "PATCH",
        &format!("/api/todos/{t_med}"),
        &t,
        serde_json::json!({ "isCompleted": true }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["todo"]["isCompleted"], true);

    let (st, v) = get(&app, "/api/todos", &t).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let todos = v["data"]["todos"].as_array().unwrap();
    assert_eq!(todos.len(), 3);
    // Belum selesai dulu: priority DESC leksikografik — M > L > H, jadi
    // antara LOW dan HIGH: LOW dulu (quirk dipertahankan), lalu HIGH.
    assert_eq!(todos[0]["id"], t_low.as_str(), "LOW > HIGH secara teks");
    assert_eq!(todos[1]["id"], t_high.as_str());
    assert_eq!(todos[2]["id"], t_med.as_str(), "selesai di paling bawah");

    // Filter listId=none → hanya tanpa list.
    let (st, v) = get(&app, "/api/todos?listId=none", &t).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let todos = v["data"]["todos"].as_array().unwrap();
    assert_eq!(todos.len(), 2, "t_med + t_low tanpa list");

    // Filter listId=l1 → hanya t_high.
    let (st, v) = get(&app, &format!("/api/todos?listId={l1}"), &t).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let todos = v["data"]["todos"].as_array().unwrap();
    assert_eq!(todos.len(), 1);
    assert_eq!(todos[0]["id"], t_high.as_str());

    // ── 5. PATCH: priority invalid diabaikan, dueDate falsy → NULL ───
    let (st, v) = send(
        &app,
        "PATCH",
        &format!("/api/todos/{t_low}"),
        &t,
        serde_json::json!({ "priority": "UMUM" }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(
        v["data"]["todo"]["priority"], "LOW",
        "priority invalid diabaikan"
    );

    let (st, v) = send(
        &app,
        "PATCH",
        &format!("/api/todos/{t_low}"),
        &t,
        serde_json::json!({ "dueDate": null }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert!(
        v["data"]["todo"]["dueDate"].is_null(),
        "dueDate null → NULL"
    );

    // ── 6. DELETE todo (hard) + DELETE list → FK SET NULL ────────────
    let (st, v) = send(
        &app,
        "DELETE",
        &format!("/api/todos/{t_high}"),
        &t,
        serde_json::json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert!(v.get("data").is_none(), "DELETE balas tanpa data");
    let (_st, v) = get(&app, "/api/todos", &t).await;
    assert_eq!(v["data"]["todos"].as_array().unwrap().len(), 2);

    // Todo di dalam list → pindahkan ke list l2 dulu, lalu hapus l2.
    let (st, v) = send(
        &app,
        "POST",
        "/api/todos",
        &t,
        serde_json::json!({ "title": "di l2", "listId": l2 }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let t_in_l2 = v["data"]["todo"]["id"].as_str().unwrap().to_string();

    let (st, v) = send(
        &app,
        "DELETE",
        &format!("/api/todo-lists/{l2}"),
        &t,
        serde_json::json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let row = sqlx::query("SELECT listId FROM Todo WHERE id = ?")
        .bind(&t_in_l2)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(
        row.get::<Option<String>, _>("listId").is_none(),
        "FK SET NULL: todo tetap ada, listId hilang"
    );

    let _ = std::fs::remove_file(&db_path);
}
