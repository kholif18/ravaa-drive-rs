#![cfg(not(feature = "postgres"))]
//! Integration test upload — dua jalur yang pernah rusak empiris:
//! 1. Single `POST /api/files/upload` > 2 MB: tanpa `DefaultBodyLimit` axum
//!    membatasi body Multipart ke 2 MB → "Error parsing multipart/form-data
//!    request".
//! 2. Chunk `POST /api/files/chunk` dengan potongan 2 MB penuh + field lain
//!    (melewati limit 2 MB), DAN urutan flush: tulisan `tokio::fs::File`
//!    buffered — tanpa flush, `fileSize` di DB jadi basi (empiris 4194304
//!    vs 5242880).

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
        // Body upload uji > 2 MB (5 MB) — lantai lama axum = 2 MB.
        // Middleware limit > upload size agar multipart parser bisa handle.
        max_body_size: 10 * 1024 * 1024,
        db_max_connections: 4,
    }
}

async fn body_json(res: axum::response::Response) -> serde_json::Value {
    let bytes = to_bytes(res.into_body(), usize::MAX).await.unwrap();
    let text = String::from_utf8_lossy(&bytes);
    serde_json::from_str(&text).unwrap_or_else(|_| panic!("bukan JSON: {text}"))
}

async fn login(app: &axum::Router, email: &str, password: &str) -> String {
    let body = serde_json::json!({ "email": email, "password": password });
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/login")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(serde_json::to_vec(&body).unwrap()))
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

/// (nama field, opsional (filename, content-type), data)
type MultipartField<'a> = (&'a str, Option<(&'a str, &'a str)>, &'a [u8]);

/// Body multipart/form-data disusun manual (boundary tetap).
fn multipart(fields: &[MultipartField<'_>], boundary: &str) -> Vec<u8> {
    let mut out = Vec::new();
    for (name, disp, data) in fields {
        out.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        match disp {
            Some((filename, ctype)) => out.extend_from_slice(
                format!(
                    "Content-Disposition: form-data; name=\"{name}\"; filename=\"{filename}\"\r\n\
                     Content-Type: {ctype}\r\n\r\n"
                )
                .as_bytes(),
            ),
            None => out.extend_from_slice(
                format!("Content-Disposition: form-data; name=\"{name}\"\r\n\r\n").as_bytes(),
            ),
        }
        out.extend_from_slice(data);
        out.extend_from_slice(b"\r\n");
    }
    out.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    out
}

async fn post_multipart(
    app: &axum::Router,
    uri: &str,
    token: &str,
    boundary: &str,
    body: Vec<u8>,
) -> (StatusCode, serde_json::Value) {
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(uri)
                .header(
                    header::CONTENT_TYPE,
                    format!("multipart/form-data; boundary={boundary}"),
                )
                .header(header::COOKIE, format!("token={token}"))
                .body(Body::from(body))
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

/// Payload acak deterministik (bukan /dev/urandom — harus identik antar run).
fn payload(len: usize) -> Vec<u8> {
    let mut v = Vec::with_capacity(len);
    let mut x: u64 = 0x9e37_79b9_7f4a_7c15;
    while v.len() < len {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        v.extend_from_slice(&x.to_le_bytes());
    }
    v.truncate(len);
    v
}

#[tokio::test]
async fn upload_single_and_chunk_over_2mb() {
    let db_path =
        std::env::temp_dir().join(format!("ravaa-drive-test-upload-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&db_path);
    let pool = db::connect(&db_path).await.expect("buka db");
    insert_user(&pool, "up-1", "up@ravaa.local").await;

    let app = build_app(AppState::new(
        Arc::new(test_config(db_path.clone())),
        pool.clone(),
    ));
    let token = login(&app, "up@ravaa.local", "secret123").await;

    // ── 1. Single upload 5 MB (> lantai 2 MB axum) ─────────────────────
    let big = payload(5 * 1024 * 1024);
    let boundary = "----ravaaSingleBoundary";
    let body = multipart(
        &[(
            "file",
            Some(("besar.bin", "application/octet-stream")),
            &big,
        )],
        boundary,
    );
    let (st, v) = post_multipart(&app, "/api/files/upload", &token, boundary, body).await;
    assert_eq!(st, StatusCode::OK, "single upload 5MB: {v}");
    assert_eq!(v["success"], serde_json::json!(true));
    let single_id = v["data"]["file"]["id"].as_str().unwrap().to_string();

    // ── 2. Chunk 2 MB penuh ×2 + 1 MB (tiap chunk + field > 2 MB) ─────
    let chunks = [
        payload(2 * 1024 * 1024),
        payload(2 * 1024 * 1024),
        payload(1024 * 1024),
    ];
    let mut assembled: Vec<u8> = Vec::new();
    let boundary = "----ravaaChunkBoundary";
    for (i, chunk) in chunks.iter().enumerate() {
        let idx = i.to_string();
        let total = chunks.len().to_string();
        let body = multipart(
            &[
                (
                    "chunk",
                    Some(("part.bin", "application/octet-stream")),
                    chunk,
                ),
                ("fileId", None, b"chunk-regresi"),
                ("chunkIndex", None, idx.as_bytes()),
                ("totalChunks", None, total.as_bytes()),
                ("fileName", None, b"chunkregresi.bin"),
            ],
            boundary,
        );
        let (st, v) = post_multipart(&app, "/api/files/chunk", &token, boundary, body).await;
        assert_eq!(st, StatusCode::OK, "chunk {i}: {v}");
        assert_eq!(v["success"], serde_json::json!(true));
        assembled.extend_from_slice(chunk);
    }

    // ── Verifikasi: DB fileSize == panjang aktual disk (bukan basi) ────
    let uploads = std::env::temp_dir().join("ravaa-test-uploads");
    for name in ["besar.bin", "chunkregresi.bin"] {
        let row = sqlx::query("SELECT filePath, fileSize FROM File WHERE name = ?")
            .bind(name)
            .fetch_optional(&pool)
            .await
            .unwrap()
            .unwrap_or_else(|| panic!("baris File {name} ada"));
        let rel: String = row.get("filePath");
        let db_size: i64 = row.get("fileSize");
        let on_disk = tokio::fs::read(uploads.join(&rel)).await.unwrap();
        assert_eq!(
            db_size,
            on_disk.len() as i64,
            "{name}: fileSize DB = panjang disk (flush tulisan tokio)"
        );
        assert!(!on_disk.is_empty());
    }

    // Isi benar: single = payload 5 MB; chunk = gabungan 3 potongan.
    let row = sqlx::query("SELECT filePath FROM File WHERE id = ?")
        .bind(&single_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    let rel: String = row.get("filePath");
    assert_eq!(tokio::fs::read(uploads.join(&rel)).await.unwrap(), big);

    let row = sqlx::query("SELECT filePath FROM File WHERE name = 'chunkregresi.bin'")
        .fetch_one(&pool)
        .await
        .unwrap();
    let rel: String = row.get("filePath");
    assert_eq!(
        tokio::fs::read(uploads.join(&rel)).await.unwrap(),
        assembled
    );

    let _ = std::fs::remove_file(&db_path);
}
