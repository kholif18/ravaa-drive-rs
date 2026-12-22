#![cfg(feature = "postgres")]
//! Smoke test backend **PostgreSQL** — dijalankan dengan:
//!
//! ```sh
//! PG_TEST_URL=postgresql://user:pass@host:5433/db cargo test --features postgres --test pg_smoke
//! ```
//!
//! Default: `postgresql://ravaa:ravaa123@localhost:5433/ravaa_test`
//! (database terpisah — **schema di-DROP & dibuat ulang** setiap run).
//! Bila server tak terjangkau → **skip** (bukan gagal), agar
//! `cargo test --features postgres` tetap lulus di mesin tanpa PG.
//!
//! Menguji jalur PG end-to-end lewat router sungguhan: health → login →
//! /me → upload multipart → list → share create + resolve publik →
//! notes → todos → trash → admin (users/plugins) → search.

use axum::{
    body::{to_bytes, Body},
    http::{header, Method, Request, StatusCode},
};
use ravaa_server::{
    build_app,
    config::{Config, CorsOrigins},
    db,
    state::AppState,
};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;
use tower::ServiceExt;

const DEFAULT_PG_URL: &str = "postgresql://ravaa:ravaa123@localhost:5433/ravaa_test";

fn test_config(db_url: &str, upload_dir: PathBuf) -> Config {
    Config {
        storage_backend: Default::default(),
        s3_bucket: None,
        s3_region: "us-east-1".to_string(),
        s3_endpoint: None,
        s3_access_key_id: None,
        s3_secret_access_key: None,
        jwt_secret: b"test-secret-test-secret-test-secret".to_vec(),
        database_url: db_url.to_string(),
        database_path: PathBuf::from("/tmp/ravaa-pg-test-unused.db"),
        upload_dir,
        static_dir: std::env::temp_dir().join("ravaa-test-dist-missing"),
        port: 0,
        is_production: false,
        trash_retention_days: 30,
        max_login_attempts: 5,
        login_lockout_minutes: 15,
        cors_origins: CorsOrigins::Any,
        max_body_size: 10 * 1024 * 1024,
        db_max_connections: 4,
        cookie_secure_override: None,
    }
}

async fn body_json(res: axum::response::Response) -> Value {
    let bytes = to_bytes(res.into_body(), usize::MAX).await.unwrap();
    let text = String::from_utf8_lossy(&bytes).into_owned();
    serde_json::from_str(&text).unwrap_or_else(|_| panic!("bukan JSON: {text}"))
}

/// Kirim request JSON dengan cookie `token` opsional → (status, body).
async fn send(
    app: &axum::Router,
    method: &str,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut rb = Request::builder()
        .method(method.parse::<Method>().unwrap())
        .uri(uri);
    if let Some(t) = token {
        // `t` sudah berbentuk `token=…` (hasil `login()`).
        rb = rb.header(header::COOKIE, t);
    }
    let has_body = body.is_some();
    let body = body.map(json_body).unwrap_or_else(Body::empty);
    if has_body {
        rb = rb.header(header::CONTENT_TYPE, "application/json");
    }
    let res = app.clone().oneshot(rb.body(body).unwrap()).await.unwrap();
    let status = res.status();
    (status, body_json(res).await)
}

fn json_body(value: Value) -> Body {
    Body::from(serde_json::to_vec(&value).unwrap())
}

/// Login → nilai cookie mentah (header set-cookie yang diawali `token=`).
async fn login(app: &axum::Router, email: &str, password: &str) -> String {
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/login")
                .header(header::CONTENT_TYPE, "application/json")
                .body(json_body(json!({ "email": email, "password": password })))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK, "login {email} harus 200");
    res.headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .find(|v| v.to_str().unwrap().starts_with("token="))
        .expect("cookie token harus diset")
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string()
}

#[tokio::test]
async fn pg_flow() {
    let url = std::env::var("PG_TEST_URL").unwrap_or_else(|_| DEFAULT_PG_URL.to_string());

    // 1. Cek ketersediaan server — tak terjangkau → skip.
    let bootstrap = match sqlx::postgres::PgPoolOptions::new()
        .max_connections(1)
        .connect(&url)
        .await
    {
        Ok(p) => p,
        Err(e) => {
            eprintln!("SKIP pg_flow: server PostgreSQL tak terjangkau ({e})");
            return;
        }
    };

    // 2. Reset skema penuh (db test terpisah — aman di-DROP).
    sqlx::query("DROP SCHEMA public CASCADE")
        .execute(&bootstrap)
        .await
        .expect("drop schema");
    sqlx::query("CREATE SCHEMA public")
        .execute(&bootstrap)
        .await
        .expect("create schema");
    bootstrap.close().await;

    // 3. Migrasi skema PG (CREATE TABLE IF NOT EXISTS dari migrations_postgres).
    let pool = db::postgres::connect(&url, 4)
        .await
        .expect("migrasi PostgreSQL");

    // 4. Seed user (admin + demo) + plugin demo (notes, tasks) — bind ala Prisma.
    for (id, email, name, role) in [
        ("pg-admin-1", "admin@ravaa.local", "Admin", "admin"),
        ("pg-demo-1", "demo@ravaa.local", "Demo", "user"),
    ] {
        sqlx::query(
            "INSERT INTO \"User\" (\"id\", \"email\", \"password\", \"fullName\", \"role\",
                \"storageLimit\", \"storageUsed\", \"isActive\", \"createdAt\", \"updatedAt\")
             VALUES ($1, $2, $3, $4, $5, 5368709120, 0, true,
                $6::timestamptz, $7::timestamptz)",
        )
        .bind(id)
        .bind(email)
        .bind(bcrypt::hash("secret123", 12).unwrap())
        .bind(name)
        .bind(role)
        .bind(db::prisma_now())
        .bind(db::prisma_now())
        .execute(&pool)
        .await
        .expect("seed user");
    }
    for (i, plugin) in ["notes", "tasks"].into_iter().enumerate() {
        sqlx::query(
            "INSERT INTO \"UserPlugin\" (\"id\", \"userId\", \"pluginId\", \"enabled\",
                \"createdAt\", \"updatedAt\")
             VALUES ($1, 'pg-demo-1', $2, true, $3::timestamptz, $4::timestamptz)",
        )
        .bind(format!("pg-plugin-{i}"))
        .bind(plugin)
        .bind(db::prisma_now())
        .bind(db::prisma_now())
        .execute(&pool)
        .await
        .expect("seed plugin");
    }

    // 5. Router sungguhan.
    let upload_dir = std::env::temp_dir().join("ravaa-test-pg-uploads");
    let _ = std::fs::remove_dir_all(&upload_dir);
    let app = build_app(AppState::new(
        Arc::new(test_config(&url, upload_dir.clone())),
        pool,
    ));

    // 6. Health publik.
    let (st, v) = send(&app, "GET", "/api/health", None, None).await;
    assert_eq!(st, StatusCode::OK, "health: {v}");

    // 7. Login demo → cookie → /me.
    let demo = login(&app, "demo@ravaa.local", "secret123").await;
    let (st, v) = send(&app, "GET", "/api/auth/me", Some(&demo), None).await;
    assert_eq!(st, StatusCode::OK, "/me: {v}");
    assert_eq!(v["data"]["user"]["id"], "pg-demo-1");

    // 8. Upload multipart (jalur PG: INSERT File + tulis disk).
    let boundary = "----ravaaPgBoundary";
    let content = "isi file tes postgresql";
    let mut body = Vec::new();
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; \
             filename=\"pg-test.txt\"\r\nContent-Type: text/plain\r\n\r\n{content}\r\n\
             --{boundary}--\r\n"
        )
        .as_bytes(),
    );
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/files/upload")
                .header(
                    header::CONTENT_TYPE,
                    format!("multipart/form-data; boundary={boundary}"),
                )
                .header(header::COOKIE, demo.clone())
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();
    let st = res.status();
    let v = body_json(res).await;
    assert_eq!(st, StatusCode::OK, "upload: {v}");
    let file_id = v["data"]["file"]["id"].as_str().unwrap().to_string();
    assert_eq!(v["data"]["file"]["name"], "pg-test.txt");

    // 9. List root berisi file baru.
    let (st, v) = send(&app, "GET", "/api/files?folderId=root", Some(&demo), None).await;
    assert_eq!(st, StatusCode::OK, "list: {v}");
    let names: Vec<&str> = v["data"]["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"pg-test.txt"), "file harus tampil: {v}");

    // 10. Share link publik → resolve TANPA sesi.
    let (st, v) = send(
        &app,
        "POST",
        "/api/share",
        Some(&demo),
        Some(json!({ "fileId": file_id, "permission": "view" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "create share: {v}");
    let share_token = v["data"]["share"]["shareToken"]
        .as_str()
        .unwrap()
        .to_string();
    let (st, v) = send(
        &app,
        "GET",
        &format!("/api/shared/{share_token}"),
        None,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "resolve share publik: {v}");
    assert_eq!(v["data"]["share"]["file"]["name"], "pg-test.txt", "{v}");

    // 11. Notes (plugin notes aktif untuk demo).
    let (st, v) = send(
        &app,
        "POST",
        "/api/notes",
        Some(&demo),
        Some(json!({ "title": "Catatan PG", "content": "tes backend postgres" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "create note: {v}");
    let note_id = v["data"]["note"]["id"].as_str().unwrap().to_string();
    assert!(v["data"]["note"]["updatedAt"]
        .as_str()
        .unwrap()
        .ends_with('Z'));

    // 12. Todos (plugin tasks aktif).
    let (st, v) = send(
        &app,
        "POST",
        "/api/todos",
        Some(&demo),
        Some(json!({ "title": "Tugas PG", "priority": "HIGH" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "create todo: {v}");
    assert_eq!(v["data"]["todo"]["priority"], "HIGH");

    // 13. Trash: soft-delete → tampil di trash → purge permanen.
    let (st, v) = send(
        &app,
        "PATCH",
        &format!("/api/files/{file_id}"),
        Some(&demo),
        Some(json!({ "isTrashed": true })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "trash: {v}");
    let (st, v) = send(&app, "GET", "/api/files/trash", Some(&demo), None).await;
    assert_eq!(st, StatusCode::OK, "trash list: {v}");
    assert_eq!(v["data"]["files"].as_array().unwrap().len(), 1, "{v}");
    let (st, v) = send(
        &app,
        "PATCH",
        "/api/files/trash",
        Some(&demo),
        Some(json!({ "ids": [file_id.clone()], "action": "delete" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "purge: {v}");
    let (st, v) = send(&app, "GET", "/api/files/trash", Some(&demo), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(
        v["data"]["files"].as_array().unwrap().len(),
        0,
        "trash kosong: {v}"
    );

    // 14. Hapus note (soft + permanent — dua jalur SQL PG).
    let (st, _) = send(
        &app,
        "DELETE",
        &format!("/api/notes/{note_id}"),
        Some(&demo),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "soft delete note");
    let (st, _) = send(
        &app,
        "DELETE",
        &format!("/api/notes/{note_id}/permanent"),
        Some(&demo),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "permanent delete note");

    // 15. Admin: users + plugin demo tercatat.
    let admin = login(&app, "admin@ravaa.local", "secret123").await;
    let (st, v) = send(&app, "GET", "/api/admin/users", Some(&admin), None).await;
    assert_eq!(st, StatusCode::OK, "admin users: {v}");
    let users = v["data"]["users"].as_array().unwrap();
    assert_eq!(users.len(), 2, "admin + demo: {v}");
    let demo_row = users.iter().find(|u| u["id"] == "pg-demo-1").unwrap();
    assert!(
        demo_row["enabledPlugins"].as_array().unwrap().len() >= 2,
        "plugin demo tercatat: {demo_row}"
    );

    // 16. Search (JOIN + ILIKE ala PG).
    let (st, v) = send(&app, "GET", "/api/search?q=postgres", Some(&admin), None).await;
    assert_eq!(st, StatusCode::OK, "search: {v}");

    // 17. Bersihkan upload dir.
    let _ = std::fs::remove_dir_all(&upload_dir);
}
