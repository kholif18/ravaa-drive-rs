#![cfg(not(feature = "postgres"))]
//! Integration test berbagi vault antar-user: public-key, share (409
//! sebelum penerima setup, upsert), shared-with-me, akses blob penerima,
//! isolasi revoke oleh pemilik.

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

fn key_body(public_key: &str) -> serde_json::Value {
    json!({
        "salt": "c2FsdA==", "wrappedKey": "d3JhcA==", "wrapIv": "aXY=",
        "kdfIterations": 600000, "publicKey": public_key,
        "wrappedPrivateKey": "d3JhcHByaXY=", "privateWrapIv": "aXYy",
    })
}

#[tokio::test]
async fn vault_share_flow() {
    let db_path = std::env::temp_dir().join(format!(
        "ravaa-drive-test-vaultshare-{}.db",
        std::process::id()
    ));
    let upload_dir = std::env::temp_dir().join(format!(
        "ravaa-test-vaultshare-uploads-{}",
        std::process::id()
    ));
    for suf in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{suf}", db_path.display()));
    }
    let _ = std::fs::remove_dir_all(&upload_dir);
    let pool = db::connect(&db_path).await.expect("buka db");

    let hash = bcrypt::hash("secret123", 12).unwrap();
    for (id, email) in [
        ("vs-owner", "vsowner@ravaa.local"),
        ("vs-other", "vsother@ravaa.local"),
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
    let t1 = login(&app, "vsowner@ravaa.local", "secret123").await;
    let t2 = login(&app, "vsother@ravaa.local", "secret123").await;

    // Pemilik setup vault + buat satu file&blob.
    let (st, v) = send_json(
        &app,
        "POST",
        "/api/vault/key-package",
        &t1,
        key_body("UEtZXk="),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "setup owner: {v}");
    assert_eq!(v["data"]["keyPackage"]["publicKey"], "UEtZXk=");
    let (st, v) = send_json(
        &app,
        "POST",
        "/api/vault/files",
        &t1,
        json!({ "metaCipher": "bWV0YQ==", "metaIv": "aXY=", "size": 5 }),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let entry_id = v["data"]["file"]["id"]
        .as_str()
        .expect("entry id")
        .to_string();
    let blob_uri = format!("/api/vault/files/{entry_id}/blob");
    let (st, _) = send_bytes(&app, "PUT", &blob_uri, &t1, b"hello".to_vec()).await;
    assert_eq!(st, StatusCode::OK);

    let share_uri = format!("/api/vault/files/{entry_id}/share");
    let share_body = json!({
        "email": "vsother@ravaa.local", "wrappedFileKey": "d3JhcHBlZA==",
        "metaCipher": "bWV0YTI=", "metaIv": "aXYy",
    });

    // Penerima belum setup vault → public-key 404, share 409.
    let (st, _) = send_json(
        &app,
        "GET",
        "/api/vault/public-key?email=vsother@ravaa.local",
        &t1,
        json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let (st, _) = send_json(&app, "POST", &share_uri, &t1, share_body.clone()).await;
    assert_eq!(st, StatusCode::CONFLICT);

    // Penerima setup vault → public-key terlihat pemilik.
    let (st, v) = send_json(
        &app,
        "POST",
        "/api/vault/key-package",
        &t2,
        key_body("UEtZXky"),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "setup other: {v}");
    let (st, v) = send_json(
        &app,
        "GET",
        "/api/vault/public-key?email=vsother@ravaa.local",
        &t1,
        json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["data"]["publicKey"], "UEtZXky");
    let (st, _) = send_json(
        &app,
        "GET",
        "/api/vault/public-key?email=tidakada@ravaa.local",
        &t1,
        json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let (st, _) = send_json(&app, "GET", "/api/vault/public-key", &t1, json!({})).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    // Share ke diri sendiri → 400.
    let (st, _) = send_json(
        &app,
        "POST",
        &share_uri,
        &t1,
        json!({ "email": "vsowner@ravaa.local", "wrappedFileKey": "eA==", "metaCipher": "eQ==", "metaIv": "aXY=" }),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    // Berbagi berhasil; ulangi = upsert (tetap 1 penerima).
    let (st, v) = send_json(&app, "POST", &share_uri, &t1, share_body.clone()).await;
    assert_eq!(st, StatusCode::OK, "share: {v}");
    let share_id = v["data"]["share"]["id"]
        .as_str()
        .expect("share id")
        .to_string();
    let (st, _) = send_json(&app, "POST", &share_uri, &t1, share_body).await;
    assert_eq!(st, StatusCode::OK);
    let (st, v) = send_json(
        &app,
        "GET",
        &format!("/api/vault/files/{entry_id}/shares"),
        &t1,
        json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let shares = v["data"]["shares"].as_array().expect("shares");
    assert_eq!(shares.len(), 1);
    assert_eq!(shares[0]["recipientEmail"], "vsother@ravaa.local");

    // Penerima: shared-with-me memuat entri + blob bisa diunduh.
    let (st, v) = send_json(&app, "GET", "/api/vault/shared-with-me", &t2, json!({})).await;
    assert_eq!(st, StatusCode::OK);
    let files = v["data"]["files"].as_array().expect("files");
    assert_eq!(files.len(), 1);
    assert_eq!(files[0]["fileId"], entry_id);
    assert_eq!(files[0]["wrappedFileKey"], "d3JhcHBlZA==");
    assert_eq!(files[0]["ownerEmail"], "vsowner@ravaa.local");
    let (st, bytes) = send_bytes(&app, "GET", &blob_uri, &t2, Vec::new()).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(bytes, b"hello");

    // Penerima tidak bisa: list shares pemilik (404), cabut share (404),
    // atau menulis blob (404).
    let (st, _) = send_json(
        &app,
        "GET",
        &format!("/api/vault/files/{entry_id}/shares"),
        &t2,
        json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let (st, _) = send_json(
        &app,
        "DELETE",
        &format!("/api/vault/files/{entry_id}/shares/{share_id}"),
        &t2,
        json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let (st, _) = send_bytes(&app, "PUT", &blob_uri, &t2, b"hello".to_vec()).await;
    assert_eq!(st, StatusCode::NOT_FOUND);

    // Pemilik mencabut: akses penerima hilang, pemilik tetap bisa.
    let (st, _) = send_json(
        &app,
        "DELETE",
        &format!("/api/vault/files/{entry_id}/shares/{share_id}"),
        &t1,
        json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let (st, _) = send_bytes(&app, "GET", &blob_uri, &t2, Vec::new()).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let (_st, v) = send_json(&app, "GET", "/api/vault/shared-with-me", &t2, json!({})).await;
    assert_eq!(v["data"]["files"].as_array().unwrap().len(), 0);
    let (st, bytes) = send_bytes(&app, "GET", &blob_uri, &t1, Vec::new()).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(bytes, b"hello");

    let _ = std::fs::remove_dir_all(&upload_dir);
}
