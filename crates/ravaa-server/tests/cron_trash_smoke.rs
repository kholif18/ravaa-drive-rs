#![cfg(not(feature = "postgres"))]
//! Smoke test: `/api/cron/trash` — purge trash otomatis via cron job
//! atau manual admin. Mirror `app/api/cron/trash/route.ts` lama.
//!
//! Jalur auth handler (`files/routes/cron.rs`):
//! - `x-cron-secret` cocok dengan env `CRON_SECRET` → langsung jalan;
//! - selain itu wajib sesi admin (tanpa sesi → 401).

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

async fn body_json(res: axum::response::Response) -> serde_json::Value {
    let bytes = to_bytes(res.into_body(), usize::MAX).await.unwrap();
    let text = String::from_utf8_lossy(&bytes).into_owned();
    serde_json::from_str(&text).unwrap_or_else(|_| panic!("bukan JSON: {text}"))
}

#[tokio::test]
async fn cron_trash_without_auth_is_401() {
    let db_path =
        std::env::temp_dir().join(format!("ravaa-drive-test-cron-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&db_path);
    let pool = db::sqlite::connect(&db_path).await.expect("buka db");
    let app = build_app(AppState::new(Arc::new(test_config(db_path.clone())), pool));

    // Tanpa header secret & tanpa sesi → 401.
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/cron/trash")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    let v = body_json(res).await;
    assert_eq!(v["success"], false);
}

#[tokio::test]
async fn cron_trash_secret_mismatch_falls_back_to_auth() {
    let db_path =
        std::env::temp_dir().join(format!("ravaa-drive-test-cron2-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&db_path);
    let pool = db::sqlite::connect(&db_path).await.expect("buka db");
    let app = build_app(AppState::new(Arc::new(test_config(db_path.clone())), pool));

    // `CRON_SECRET` tidak di-set → `is_cron` selalu false walau header ada.
    std::env::remove_var("CRON_SECRET");
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/cron/trash")
                .header("x-cron-secret", "whatever")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn cron_trash_with_matching_secret_runs() {
    let db_path =
        std::env::temp_dir().join(format!("ravaa-drive-test-cron3-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&db_path);
    let pool = db::sqlite::connect(&db_path).await.expect("buka db");

    // Satu file trashed lewat masa retensi (30 hari) → harus ikut terhapus.
    sqlx::query(
        "INSERT INTO User (id, email, password, fullName, role, storageLimit, storageUsed, isActive, createdAt, updatedAt) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind("cron-user-1")
    .bind("cron@test.com")
    .bind("$2b$10$Z8I8K3r9q0q0q0q0q0q0q0q0q0q0q0q0q0q0q0q0q0q0q0q0q0q0")
    .bind("Cron Tester")
    .bind("admin")
    .bind(5_368_709_120i64)
    .bind(0i64)
    .bind(true)
    .bind(db::prisma_now())
    .bind(db::prisma_now())
    .execute(&pool)
    .await
    .expect("insert user uji");

    sqlx::query(
        "INSERT INTO File (id, name, mimeType, filePath, fileSize, folderId, ownerId, isStarred, isTrashed, createdAt, updatedAt) \
         VALUES (?, ?, ?, ?, ?, ?, ?, 0, 1, ?, ?)",
    )
    .bind("cron-file-1")
    .bind("lama.txt")
    .bind("text/plain")
    .bind("u1/lama.txt")
    .bind(5i64)
    .bind(None::<String>)
    .bind("cron-user-1")
    .bind(db::prisma_now())
    .bind(db::prisma_now())
    .execute(&pool)
    .await
    .expect("insert file uji");
    // Age the trashed file beyond retention (clean_trash menghitung dari `updatedAt`).
    sqlx::query("UPDATE File SET updatedAt = ? WHERE id = ?")
        .bind("2020-01-01T00:00:00.000Z")
        .bind("cron-file-1")
        .execute(&pool)
        .await
        .expect("age file");

    let app = build_app(AppState::new(Arc::new(test_config(db_path.clone())), pool));

    std::env::set_var("CRON_SECRET", "test-cron-secret-x");
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/cron/trash")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-cron-secret", "test-cron-secret-x")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    std::env::remove_var("CRON_SECRET");

    assert_eq!(
        res.status(),
        StatusCode::OK,
        "cron dengan secret cocok harus 200"
    );
    let v = body_json(res).await;
    assert_eq!(v["success"], true);
    // Minimal baris trashed lewat retensi tadi terhapus.
    assert!(
        v["data"]["deleted"].as_i64().unwrap_or(0) >= 1,
        "file trashed 60 hari harus terhapus: {v}"
    );
}
