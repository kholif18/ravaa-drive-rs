#![cfg(not(feature = "postgres"))]
//! Integration test edge case (batch lanjutan TODO Phase 5):
//! - Kuota: upload multipart & WebDAV PUT melebihi `storageLimit` ditolak
//!   (400 "Storage limit exceeded" / 507), di bawah limit lolos.
//!   Catatan perilaku aktual: `storageUsed` DB tidak pernah diperbarui
//!   handler upload (stale, warisan lama) sehingga yang tertangkap
//!   adalah ukuran file tunggal terhadap limit — test ini mengunci
//!   perilaku itu apa adanya.
//! - Konkuren: banyak upload bersamaan (nama berbeda) dan dua upload
//!   chunked bersamaan — semua berhasil, isi di disk utuh.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use base64::Engine;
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

fn test_config(db_path: PathBuf, upload_dir: PathBuf) -> Config {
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
        upload_dir,
        static_dir: std::env::temp_dir().join("ravaa-test-dist-missing"),
        port: 0,
        is_production: false,
        trash_retention_days: 30,
        max_login_attempts: 5,
        login_lockout_minutes: 15,
        cors_origins: CorsOrigins::Any,
        max_body_size: 16 * 1024 * 1024,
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
                .body(json_body(json!({ "email": email, "password": password })))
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

type MultipartField<'a> = (&'a str, Option<(&'a str, &'a str)>, &'a [u8]);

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
) -> (StatusCode, Value) {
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

async fn get_json(app: &axum::Router, uri: &str, token: &str) -> (StatusCode, Value) {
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

fn basic_auth(email: &str, password: &str) -> String {
    format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode(format!("{email}:{password}"))
    )
}

async fn webdav_req(
    app: &axum::Router,
    method: &str,
    uri: &str,
    email: &str,
    password: &str,
    body: Vec<u8>,
) -> (StatusCode, Vec<u8>) {
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method(method)
                .uri(uri)
                .header(header::AUTHORIZATION, basic_auth(email, password))
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = res.status();
    let bytes = to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap()
        .to_vec();
    (status, bytes)
}

async fn setup(tag: &str) -> (axum::Router, PathBuf, sqlx::SqlitePool) {
    let db_path = std::env::temp_dir().join(format!(
        "ravaa-drive-test-edge-{tag}-{}.db",
        std::process::id()
    ));
    let upload_dir = std::env::temp_dir().join(format!(
        "ravaa-test-edge-uploads-{tag}-{}",
        std::process::id()
    ));
    for suf in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{suf}", db_path.display()));
    }
    let _ = std::fs::remove_dir_all(&upload_dir);
    let pool = db::connect(&db_path).await.expect("buka db");
    (
        build_app(AppState::new(
            Arc::new(test_config(db_path.clone(), upload_dir)),
            pool.clone(),
        )),
        db_path,
        pool,
    )
}

async fn insert_user(pool: &sqlx::SqlitePool, id: &str, email: &str, limit: i64) {
    let hash = bcrypt::hash("secret123", 12).unwrap();
    sqlx::query(
        "INSERT INTO User (id, email, password, fullName, role, storageLimit, storageUsed, isActive, createdAt, updatedAt) \
         VALUES (?, ?, ?, ?, 'user', ?, 0, 1, ?, ?)",
    )
    .bind(id)
    .bind(email)
    .bind(&hash)
    .bind(id)
    .bind(limit)
    .bind(db::prisma_now())
    .bind(db::prisma_now())
    .execute(pool)
    .await
    .expect("insert user");
}

#[tokio::test]
async fn quota_limits_reject_oversized_uploads() {
    let (app, _db, pool) = setup("quota").await;
    // Limit 100 byte: payload di atasnya harus ditolak di kedua jalur.
    insert_user(&pool, "q1", "quota@ravaa.local", 100).await;
    let token = login(&app, "quota@ravaa.local", "secret123").await;

    let boundary = "----edgeQuota";
    let big = multipart(
        &[("file", Some(("big.txt", "text/plain")), &[b'x'; 200])],
        boundary,
    );
    let (st, v) = post_multipart(&app, "/api/files/upload", &token, boundary, big).await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "upload > kuota: {v}");
    assert!(
        v["error"]
            .as_str()
            .unwrap_or("")
            .contains("Storage limit exceeded"),
        "{v}"
    );

    let small = multipart(
        &[("file", Some(("small.txt", "text/plain")), &[b'y'; 50])],
        boundary,
    );
    let (st, v) = post_multipart(&app, "/api/files/upload", &token, boundary, small).await;
    assert_eq!(st, StatusCode::OK, "upload di bawah kuota: {v}");

    // big.txt tidak boleh terdaftar.
    let (st, v) = get_json(&app, "/api/files", &token).await;
    assert_eq!(st, StatusCode::OK);
    let names: Vec<&str> = v["data"]["files"]
        .as_array()
        .expect("files")
        .iter()
        .filter_map(|f| f["name"].as_str())
        .collect();
    assert!(
        !names.contains(&"big.txt"),
        "big.txt tidak terdaftar: {names:?}"
    );
    assert!(names.contains(&"small.txt"));

    // WebDAV PUT: > kuota → 507; ≤ kuota → 201 dan terbaca kembali.
    let (st, _) = webdav_req(
        &app,
        "PUT",
        "/webdav/dav-big.txt",
        "quota@ravaa.local",
        "secret123",
        vec![b'z'; 200],
    )
    .await;
    assert_eq!(
        st,
        StatusCode::INSUFFICIENT_STORAGE,
        "dav PUT > kuota harus 507"
    );
    let (st, bytes) = webdav_req(
        &app,
        "PUT",
        "/webdav/dav-small.txt",
        "quota@ravaa.local",
        "secret123",
        vec![b'w'; 50],
    )
    .await;
    assert_eq!(
        st,
        StatusCode::CREATED,
        "dav PUT ≤ kuota: {}",
        String::from_utf8_lossy(&bytes)
    );
    let (st, bytes) = webdav_req(
        &app,
        "GET",
        "/webdav/dav-small.txt",
        "quota@ravaa.local",
        "secret123",
        Vec::new(),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(bytes, vec![b'w'; 50]);
}

#[tokio::test]
async fn concurrent_uploads_all_land_intact() {
    let (app, _db, pool) = setup("conc").await;
    insert_user(&pool, "c1", "conc@ravaa.local", 5_368_709_120).await;
    let token = login(&app, "conc@ravaa.local", "secret123").await;

    // Lima upload multipart bersamaan dengan nama & isi berbeda.
    let boundary = "----edgeConc";
    let jobs = (0..5).map(|i| {
        let app = app.clone();
        let token = token.clone();
        async move {
            let content = vec![b'0' + i as u8; 3000];
            let body = multipart(
                &[(
                    "file",
                    Some((&format!("conc-{i}.txt"), "text/plain")),
                    &content,
                )],
                boundary,
            );
            post_multipart(&app, "/api/files/upload", &token, boundary, body).await
        }
    });
    let results = futures::future::join_all(jobs).await;
    for (i, (st, v)) in results.into_iter().enumerate() {
        assert_eq!(st, StatusCode::OK, "upload konkuren {i}: {v}");
    }

    // Dua upload chunked bersamaan (tiap file sekuensial per task).
    let chunk_task = {
        let app = app.clone();
        let token = token.clone();
        async move {
            let pieces: Vec<Vec<u8>> = vec![vec![b'A'; 1000], vec![b'B'; 1000], vec![b'C'; 500]];
            let mut last = (StatusCode::INTERNAL_SERVER_ERROR, json!({}));
            for (idx, piece) in pieces.iter().enumerate() {
                let idx_s = idx.to_string();
                let total_s = pieces.len().to_string();
                let body = multipart(
                    &[
                        (
                            "chunk",
                            Some(("part.bin", "application/octet-stream")),
                            piece,
                        ),
                        ("fileId", None, b"conc-chunk-a"),
                        ("chunkIndex", None, idx_s.as_bytes()),
                        ("totalChunks", None, total_s.as_bytes()),
                        ("fileName", None, b"chunk-a.txt"),
                    ],
                    boundary,
                );
                last = post_multipart(&app, "/api/files/chunk", &token, boundary, body).await;
            }
            last
        }
    };
    let chunk_task_b = {
        let app = app.clone();
        let token = token.clone();
        async move {
            let pieces: Vec<Vec<u8>> = vec![vec![b'X'; 700], vec![b'Y'; 700]];
            let mut last = (StatusCode::INTERNAL_SERVER_ERROR, json!({}));
            for (idx, piece) in pieces.iter().enumerate() {
                let idx_s = idx.to_string();
                let total_s = pieces.len().to_string();
                let body = multipart(
                    &[
                        (
                            "chunk",
                            Some(("part.bin", "application/octet-stream")),
                            piece,
                        ),
                        ("fileId", None, b"conc-chunk-b"),
                        ("chunkIndex", None, idx_s.as_bytes()),
                        ("totalChunks", None, total_s.as_bytes()),
                        ("fileName", None, b"chunk-b.txt"),
                    ],
                    boundary,
                );
                last = post_multipart(&app, "/api/files/chunk", &token, boundary, body).await;
            }
            last
        }
    };
    let (ra, rb) = futures::future::join(chunk_task, chunk_task_b).await;
    assert_eq!(ra.0, StatusCode::OK, "chunk a: {}", ra.1);
    assert_eq!(rb.0, StatusCode::OK, "chunk b: {}", rb.1);

    // Semua file utuh terdaftar dan isinya benar lewat WebDAV GET.
    let (st, v) = get_json(&app, "/api/files", &token).await;
    assert_eq!(st, StatusCode::OK);
    let names: Vec<String> = v["data"]["files"]
        .as_array()
        .expect("files")
        .iter()
        .map(|f| f["name"].as_str().unwrap_or("").to_string())
        .collect();
    for expected in ["conc-0.txt", "conc-4.txt", "chunk-a.txt", "chunk-b.txt"] {
        assert!(
            names.contains(&expected.to_string()),
            "{expected} terdaftar: {names:?}"
        );
    }
    for (name, expect_len) in [
        ("conc-2.txt", 3000usize),
        ("chunk-a.txt", 2500),
        ("chunk-b.txt", 1400),
    ] {
        let (st, bytes) = webdav_req(
            &app,
            "GET",
            &format!("/webdav/{name}"),
            "conc@ravaa.local",
            "secret123",
            Vec::new(),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "GET {name}");
        assert_eq!(bytes.len(), expect_len, "{name} utuh");
    }
    let (_, bytes_a) = webdav_req(
        &app,
        "GET",
        "/webdav/chunk-a.txt",
        "conc@ravaa.local",
        "secret123",
        Vec::new(),
    )
    .await;
    let mut expected_a = vec![b'A'; 1000];
    expected_a.extend(vec![b'B'; 1000]);
    expected_a.extend(vec![b'C'; 500]);
    assert_eq!(bytes_a, expected_a, "isi chunk-a tersusun benar");
}
