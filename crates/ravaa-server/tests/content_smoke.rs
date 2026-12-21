#![cfg(not(feature = "postgres"))]
//! Integration test `PUT /api/files/{fileId}/content` — mirror
//! `app/api/files/[fileId]/content/route.ts`: simpan teks dengan guard izin,
//! concurrency `updatedAt`, kuota delta, backup jadi FileVersion (path unik),
//! 400/403/404/409/413.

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
        // Body PUT content bisa > 1 MB (uji 413 di level route, bukan layer).
        // Middleware limit > route limit agar route bisa handle 413 dengan JSON proper.
        max_body_size: 10 * 1024 * 1024,
        db_max_connections: 4,
    }
}

fn json_body(value: serde_json::Value) -> Body {
    Body::from(serde_json::to_vec(&value).unwrap())
}

async fn body_json(res: axum::response::Response) -> serde_json::Value {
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
    token: Option<&str>,
    body: serde_json::Value,
) -> (StatusCode, serde_json::Value) {
    let mut rb = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(t) = token {
        rb = rb.header(header::COOKIE, format!("token={t}"));
    }
    let res = app
        .clone()
        .oneshot(rb.body(json_body(body)).unwrap())
        .await
        .unwrap();
    let status = res.status();
    (status, body_json(res).await)
}

async fn insert_user(pool: &sqlx::SqlitePool, id: &str, email: &str, storage_limit: i64) {
    let hash = bcrypt::hash("secret123", 12).unwrap();
    sqlx::query(
        "INSERT INTO User (id, email, password, fullName, role, storageLimit, storageUsed, isActive, createdAt, updatedAt) \
         VALUES (?, ?, ?, ?, 'user', ?, 0, 1, ?, ?)",
    )
    .bind(id)
    .bind(email)
    .bind(&hash)
    .bind(id)
    .bind(storage_limit)
    .bind(db::prisma_now())
    .bind(db::prisma_now())
    .execute(pool)
    .await
    .expect("insert user");
}

#[tokio::test]
async fn content_put_flow() {
    let db_path = std::env::temp_dir().join(format!(
        "ravaa-drive-test-content-{}.db",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&db_path);
    let pool = db::connect(&db_path).await.expect("buka db");

    insert_user(&pool, "owner-1", "owner@ravaa.local", 5_368_709_120).await;
    insert_user(&pool, "other-1", "other@ravaa.local", 5_368_709_120).await;
    // Kuota sempit: delta positif melebihi limit → 400.
    insert_user(&pool, "poor-1", "poor@ravaa.local", 10).await;

    let app = build_app(AppState::new(
        Arc::new(test_config(db_path.clone())),
        pool.clone(),
    ));
    let t_owner = login(&app, "owner@ravaa.local", "secret123").await;
    let t_other = login(&app, "other@ravaa.local", "secret123").await;
    let t_poor = login(&app, "poor@ravaa.local", "secret123").await;

    // File teks dibuat via rute create (Fase 1).
    let (st, v) = send(
        &app,
        "POST",
        "/api/files/create",
        Some(&t_owner),
        serde_json::json!({ "name": "catatan.txt", "content": "halo" }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "create: {v}");
    let file_id = v["data"]["file"]["id"].as_str().unwrap().to_string();
    let updated_at = v["data"]["file"]["updatedAt"].as_str().unwrap().to_string();

    // 1. Happy path: simpan konten baru → versi lama dibuat (path unik),
    //    baris file ter-update (fileSize string, updatedAt Z).
    let new_content = "halo dunia\nbaris baru";
    let (st, v) = send(
        &app,
        "PUT",
        &format!("/api/files/{file_id}/content"),
        Some(&t_owner),
        serde_json::json!({ "content": new_content, "updatedAt": updated_at }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "put: {v}");
    assert_eq!(v["success"], serde_json::json!(true));
    assert_eq!(
        v["data"]["file"]["fileSize"],
        serde_json::json!(new_content.len().to_string()),
        "fileSize = string (BigInt sanitize) = byte UTF-8 baru"
    );
    assert!(
        v["data"]["file"]["updatedAt"]
            .as_str()
            .unwrap()
            .ends_with('Z'),
        "updatedAt ISO ala Prisma"
    );

    // Bytes di disk benar-benar berubah.
    let raw = sqlx::query("SELECT filePath FROM File WHERE id = ?")
        .bind(&file_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    let rel: String = raw.get("filePath");
    let uploads = std::env::temp_dir().join("ravaa-test-uploads");
    let on_disk = tokio::fs::read_to_string(uploads.join(&rel)).await.unwrap();
    assert_eq!(on_disk, new_content, "bytes di disk = konten baru");

    // FileVersion: 1 baris, path BERBEDA dari file aktif, size = konten lama.
    let vers = sqlx::query("SELECT filePath, fileSize FROM FileVersion WHERE fileId = ?")
        .bind(&file_id)
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(vers.len(), 1, "konten lama di-backup jadi 1 versi");
    let vpath: String = vers[0].get("filePath");
    assert_ne!(vpath, rel, "versi di path sendiri (bukan path aktif)");
    assert_eq!(
        vers[0].get::<i64, _>("fileSize"),
        4,
        "size versi = konten lama"
    );

    // 2. Tanpa updatedAt → guard dilewati, tetap sukses.
    let (st, v) = send(
        &app,
        "PUT",
        &format!("/api/files/{file_id}/content"),
        Some(&t_owner),
        serde_json::json!({ "content": "tanpa guard" }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "tanpa updatedAt: {v}");

    // 3. Concurrency: updatedAt basi → 409 + pesan persis.
    let (st, v) = send(
        &app,
        "PUT",
        &format!("/api/files/{file_id}/content"),
        Some(&t_owner),
        serde_json::json!({ "content": "x", "updatedAt": updated_at }),
    )
    .await;
    assert_eq!(st, StatusCode::CONFLICT, "{v}");
    assert_eq!(
        v["error"],
        "File telah berubah sejak Anda membukanya. Muat ulang file terlebih dahulu."
    );

    // 4. Content bukan string → 400.
    let (st, v) = send(
        &app,
        "PUT",
        &format!("/api/files/{file_id}/content"),
        Some(&t_owner),
        serde_json::json!({ "content": 123 }),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"], "Content must be a string");

    // 5. > 1 MB → 413 pesan persis.
    let big = "a".repeat(1024 * 1024 + 1);
    let (st, v) = send(
        &app,
        "PUT",
        &format!("/api/files/{file_id}/content"),
        Some(&t_owner),
        serde_json::json!({ "content": big }),
    )
    .await;
    assert_eq!(st, StatusCode::PAYLOAD_TOO_LARGE, "{v}");
    assert_eq!(v["error"], "Ukuran file melebihi batas 1 MB.");

    // 6. File tidak ada → 404.
    let (st, v) = send(
        &app,
        "PUT",
        "/api/files/tidak-ada/content",
        Some(&t_owner),
        serde_json::json!({ "content": "x" }),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND, "{v}");
    assert_eq!(v["error"], "File not found");

    // 7. Bukan owner & tanpa share → 403 pesan persis.
    let (st, v) = send(
        &app,
        "PUT",
        &format!("/api/files/{file_id}/content"),
        Some(&t_other),
        serde_json::json!({ "content": "milik orang" }),
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN, "{v}");
    assert_eq!(
        v["error"],
        "Anda tidak memiliki izin untuk mengedit file ini."
    );

    // 8. Kuota delta: storageUsed(0) + delta > storageLimit(10) → 400.
    let (st, v) = send(
        &app,
        "POST",
        "/api/files/create",
        Some(&t_poor),
        serde_json::json!({ "name": "kecil.txt", "content": "ab" }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "create poor: {v}");
    let poor_id = v["data"]["file"]["id"].as_str().unwrap().to_string();
    let (st, v) = send(
        &app,
        "PUT",
        &format!("/api/files/{poor_id}/content"),
        Some(&t_poor),
        serde_json::json!({ "content": "isian yang cukup panjang sekali" }),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"], "Storage limit exceeded");

    let _ = std::fs::remove_file(&db_path);
}
