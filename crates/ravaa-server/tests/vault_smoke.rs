#![cfg(not(feature = "postgres"))]
//! Integration test Vault E2E: key-package (setup 409, rotasi PATCH),
//! metadata terenkripsi, upload/unduh blob ciphertext, isolasi antar-user.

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
use serde_json::json;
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
        max_body_size: 1024 * 1024,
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

async fn send_json(
    app: &axum::Router,
    method: &str,
    uri: &str,
    token: &str,
    body: serde_json::Value,
) -> (StatusCode, serde_json::Value) {
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method(method)
                .uri(uri)
                .header(header::COOKIE, format!("token={token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(json_body(body))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = res.status();
    (status, body_json(res).await)
}

async fn send_bytes(
    app: &axum::Router,
    method: &str,
    uri: &str,
    token: &str,
    bytes: Vec<u8>,
) -> (StatusCode, Vec<u8>) {
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method(method)
                .uri(uri)
                .header(header::COOKIE, format!("token={token}"))
                .header(header::CONTENT_TYPE, "application/octet-stream")
                .body(Body::from(bytes))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = res.status();
    let out = to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap()
        .to_vec();
    (status, out)
}

#[tokio::test]
async fn vault_flow() {
    let db_path =
        std::env::temp_dir().join(format!("ravaa-drive-test-vault-{}.db", std::process::id()));
    let upload_dir =
        std::env::temp_dir().join(format!("ravaa-test-vault-uploads-{}", std::process::id()));
    for suf in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{suf}", db_path.display()));
    }
    let _ = std::fs::remove_dir_all(&upload_dir);
    let pool = db::connect(&db_path).await.expect("buka db");

    let hash = bcrypt::hash("secret123", 12).unwrap();
    for (id, email) in [
        ("vault-owner", "vowner@ravaa.local"),
        ("vault-other", "vother@ravaa.local"),
    ] {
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
        .execute(&pool)
        .await
        .expect("insert user");
    }

    let state = AppState::new(Arc::new(test_config(db_path, upload_dir.clone())), pool);
    let app = build_app(state);
    let t1 = login(&app, "vowner@ravaa.local", "secret123").await;
    let t2 = login(&app, "vother@ravaa.local", "secret123").await;

    // Belum setup → exists:false (200).
    let (st, v) = send_json(&app, "GET", "/api/vault/key-package", &t1, json!({})).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["data"]["exists"], false);

    // Iterasi di bawah minimum ditolak.
    let (st, _) = send_json(
        &app,
        "POST",
        "/api/vault/key-package",
        &t1,
        json!({ "salt": "c2FsdA==", "wrappedKey": "d3JhcA==", "wrapIv": "aXY=", "kdfIterations": 10 }),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    // Setup valid.
    let (st, v) = send_json(
        &app,
        "POST",
        "/api/vault/key-package",
        &t1,
        json!({ "salt": "c2FsdA==", "wrappedKey": "d3JhcA==", "wrapIv": "aXY=", "kdfIterations": 600000 }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "setup: {v}");
    assert_eq!(v["data"]["keyPackage"]["salt"], "c2FsdA==");

    // Setup kedua → 409.
    let (st, _) = send_json(
        &app,
        "POST",
        "/api/vault/key-package",
        &t1,
        json!({ "salt": "c2FsdDI=", "wrappedKey": "d3JhcDI=", "wrapIv": "aXY=", "kdfIterations": 600000 }),
    )
    .await;
    assert_eq!(st, StatusCode::CONFLICT);

    // PATCH rotasi oleh pemilik ok; oleh user tanpa vault → 404.
    let (st, v) = send_json(
        &app,
        "PATCH",
        "/api/vault/key-package",
        &t1,
        json!({ "salt": "c2FsdDI=", "wrappedKey": "d3JhcDI=", "wrapIv": "aXYy", "kdfIterations": 600000 }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "patch: {v}");
    assert_eq!(v["data"]["keyPackage"]["salt"], "c2FsdDI=");
    let (st, _) = send_json(
        &app,
        "PATCH",
        "/api/vault/key-package",
        &t2,
        json!({ "salt": "c2FsdA==", "wrappedKey": "d3JhcA==", "wrapIv": "aXY=", "kdfIterations": 600000 }),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);

    // Entri file + blob: ukuran salah ditolak, ukuran cocok tersimpan.
    let (st, v) = send_json(
        &app,
        "POST",
        "/api/vault/files",
        &t1,
        json!({ "metaCipher": "bWV0YQ==", "metaIv": "aXY=", "size": 5 }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "create entry: {v}");
    let entry_id = v["data"]["file"]["id"]
        .as_str()
        .expect("entry id")
        .to_string();

    let blob_uri = format!("/api/vault/files/{entry_id}/blob");
    let (st, _) = send_bytes(&app, "PUT", &blob_uri, &t1, b"abc".to_vec()).await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "blob ukuran salah harus 400");
    let (st, _) = send_bytes(&app, "PUT", &blob_uri, &t1, b"hello".to_vec()).await;
    assert_eq!(st, StatusCode::OK);

    let (st, bytes) = send_bytes(&app, "GET", &blob_uri, &t1, Vec::new()).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(bytes, b"hello");

    // List pemilik memuat entri; user lain kosong + blob 404 (isolasi).
    let (st, v) = send_json(&app, "GET", "/api/vault/files", &t1, json!({})).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["data"]["files"].as_array().unwrap().len(), 1);
    assert_eq!(v["data"]["files"][0]["metaCipher"], "bWV0YQ==");
    let (st, v) = send_json(&app, "GET", "/api/vault/files", &t2, json!({})).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["data"]["files"].as_array().unwrap().len(), 0);
    let (st, _) = send_bytes(&app, "GET", &blob_uri, &t2, Vec::new()).await;
    assert_eq!(st, StatusCode::NOT_FOUND, "blob user lain harus 404");
    let (st, _) = send_json(
        &app,
        "DELETE",
        &format!("/api/vault/files/{entry_id}"),
        &t2,
        json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);

    // Hapus oleh pemilik → entri + blob hilang.
    let (st, _) = send_json(
        &app,
        "DELETE",
        &format!("/api/vault/files/{entry_id}"),
        &t1,
        json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let (st, _) = send_bytes(&app, "GET", &blob_uri, &t1, Vec::new()).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let (_st, v) = send_json(&app, "GET", "/api/vault/files", &t1, json!({})).await;
    assert_eq!(v["data"]["files"].as_array().unwrap().len(), 0);

    let _ = std::fs::remove_dir_all(&upload_dir);
}
