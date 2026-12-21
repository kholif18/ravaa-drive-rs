#![cfg(not(feature = "postgres"))]
//! Integration test auth Android: mobile-login → token → validate → Bearer → revoke.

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

fn json_body(value: serde_json::Value) -> Body {
    Body::from(serde_json::to_vec(&value).unwrap())
}

async fn body_json(res: axum::response::Response) -> serde_json::Value {
    let bytes = to_bytes(res.into_body(), usize::MAX).await.unwrap();
    let text = String::from_utf8_lossy(&bytes);
    serde_json::from_str(&text).unwrap_or_else(|_| panic!("bukan JSON: {text}"))
}

#[tokio::test]
async fn mobile_token_lifecycle() {
    let db_path =
        std::env::temp_dir().join(format!("ravaa-drive-test-mobile-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&db_path);
    let pool = db::connect(&db_path).await.expect("buka db");

    let hash = bcrypt::hash("rahasia123", 12).unwrap();
    sqlx::query(
        "INSERT INTO User (id, email, password, fullName, role, storageLimit, storageUsed, isActive, createdAt, updatedAt) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind("user-mobile-1")
    .bind("mobile@ravaa.local")
    .bind(&hash)
    .bind("Mobile User")
    .bind("user")
    .bind(5_368_709_120i64)
    .bind(0i64)
    .bind(true)
    .bind(db::prisma_now())
    .bind(db::prisma_now())
    .execute(&pool)
    .await
    .expect("insert user uji");

    let pool2 = pool.clone();
    let app = build_app(AppState::new(Arc::new(test_config(db_path.clone())), pool));

    // 1. mobile-login dengan password salah → 401 generic (tanpa bocor email)
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/mobile-login")
                .header(header::CONTENT_TYPE, "application/json")
                .body(json_body(serde_json::json!({
                    "email": "mobile@ravaa.local", "password": "salah", "deviceName": "Pixel"
                })))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    let v = body_json(res).await;
    assert_eq!(v["error"], "Email atau password salah");

    // 2. mobile-login benar → token ravaa_ + user + scopes + prefix
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/mobile-login")
                .header(header::CONTENT_TYPE, "application/json")
                .body(json_body(serde_json::json!({
                    "email": " mobile@RAVAA.local ", "password": "rahasia123", "deviceName": "  Pixel 7  "
                })))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let v = body_json(res).await;
    assert_eq!(v["success"], true);
    let token = v["data"]["token"].as_str().unwrap().to_string();
    assert!(token.starts_with("ravaa_"), "{token}");
    assert_eq!(
        token.len(),
        6 + 43,
        "ravaa_ + base64url 32 byte tanpa padding"
    );
    assert_eq!(
        v["data"]["prefix"],
        token.chars().take(12).collect::<String>()
    );
    assert_eq!(
        v["data"]["scopes"],
        serde_json::json!(["drive", "notes", "tasks", "photos"])
    );
    assert_eq!(v["data"]["user"]["email"], "mobile@ravaa.local");
    // deviceName di-trim + dipotong
    let token_hash_row = v["data"]["prefix"].as_str().unwrap().to_string();

    // 3. POST /api/auth/token (validasi) → sukses
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/token")
                .header(header::CONTENT_TYPE, "application/json")
                .body(json_body(serde_json::json!({ "token": token })))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let v = body_json(res).await;
    assert_eq!(v["data"]["user"]["id"], "user-mobile-1");
    assert_eq!(v["data"]["prefix"], token_hash_row);
    assert_eq!(v["data"]["scopes"].as_array().unwrap().len(), 4);

    // 4. validate tanpa token → 400 "token required"
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/token")
                .header(header::CONTENT_TYPE, "application/json")
                .body(json_body(serde_json::json!({})))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);

    // 5. token palsu → 401 "Invalid token"
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/token")
                .header(header::CONTENT_TYPE, "application/json")
                .body(json_body(
                    serde_json::json!({ "token": "ravaa_AAAAtokenpalsu" }),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    let v = body_json(res).await;
    assert_eq!(v["error"], "Invalid token");

    // 6. Bearer token → /api/auth/me sukses (dipakai klien Android)
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/auth/me")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let v = body_json(res).await;
    assert_eq!(v["data"]["user"]["id"], "user-mobile-1");

    // 7. revoke token → validate & Bearer gagal
    sqlx::query("UPDATE ApiToken SET revokedAt = ? WHERE prefix = ?")
        .bind(db::prisma_now())
        .bind(&token_hash_row)
        .execute(&pool2)
        .await
        .expect("revoke token");

    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/auth/me")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        res.status(),
        StatusCode::UNAUTHORIZED,
        "token revoked harus ditolak"
    );

    let _ = std::fs::remove_file(&db_path);
}
