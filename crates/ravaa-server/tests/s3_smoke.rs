#![cfg(feature = "s3")]
//! Smoke backend S3 (feature `s3`) — operasi trait langsung + jalur
//! HTTP WebDAV (PUT spool → S3, GET/Range, DELETE) lawan server
//! S3-compatible lokal (S3Mock/MinIO).
//!
//! Di-skip bila `RAVAA_S3_TEST_ENDPOINT` tidak diset (pola `pg_smoke`).
//! Bucket dibuat otomatis bila belum ada; kredensial dari
//! `S3_ACCESS_KEY_ID`/`S3_SECRET_ACCESS_KEY` (default `test`/`test`).

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use base64::Engine;
use futures::StreamExt;
use ravaa_server::{
    build_app,
    config::{CorsOrigins, StorageBackendKind},
    db,
    state::AppState,
};
use sqlx::Row;
use std::path::PathBuf;
use std::sync::Arc;
use tower::ServiceExt;

fn test_config(db_path: PathBuf, upload_dir: PathBuf) -> ravaa_server::config::Config {
    ravaa_server::config::Config {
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

async fn collect_stream(state: &AppState, rel: &str, offset: u64, len: Option<u64>) -> Vec<u8> {
    let mut s = state
        .storage
        .get_stream(state, None, rel, offset, len)
        .await
        .unwrap_or_else(|e| panic!("get_stream {rel}: {e}"));
    let mut out = Vec::new();
    while let Some(chunk) = s.next().await {
        out.extend_from_slice(&chunk.expect("chunk stream"));
    }
    out
}

#[tokio::test]
async fn s3_backend_flow() {
    let Some(endpoint) = std::env::var("RAVAA_S3_TEST_ENDPOINT")
        .ok()
        .filter(|s| !s.trim().is_empty())
    else {
        eprintln!("skip s3_smoke: RAVAA_S3_TEST_ENDPOINT tidak diset");
        return;
    };
    let bucket = std::env::var("RAVAA_S3_TEST_BUCKET").unwrap_or_else(|_| "ravaa-test".into());
    let access_key = std::env::var("S3_ACCESS_KEY_ID").unwrap_or_else(|_| "test".into());
    let secret_key = std::env::var("S3_SECRET_ACCESS_KEY").unwrap_or_else(|_| "test".into());

    // Bucket harus ada — buat bila belum (hasil error diabaikan; langkah
    // berikutnya akan gagal jelas bila bucket tetap tidak tersedia).
    {
        use aws_sdk_s3::config::{BehaviorVersion, Builder, Credentials, Region};
        let client = aws_sdk_s3::Client::from_conf(
            Builder::new()
                .behavior_version(BehaviorVersion::latest())
                .region(Region::new("us-east-1"))
                .endpoint_url(&endpoint)
                .force_path_style(true)
                .credentials_provider(Credentials::new(
                    &access_key,
                    &secret_key,
                    None,
                    None,
                    "s3-smoke",
                ))
                .build(),
        );
        if client.head_bucket().bucket(&bucket).send().await.is_err() {
            let _ = client.create_bucket().bucket(&bucket).send().await;
        }
    }

    let id = std::process::id();
    let db_path = std::env::temp_dir().join(format!("ravaa-drive-test-s3-{id}.db"));
    let upload_dir = std::env::temp_dir().join(format!("ravaa-test-s3-uploads-{id}"));
    for suf in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{suf}", db_path.display()));
    }
    let _ = std::fs::remove_dir_all(&upload_dir);
    std::fs::create_dir_all(&upload_dir).unwrap();
    let pool = db::connect(&db_path).await.expect("buka db");

    let mut cfg = test_config(db_path.clone(), upload_dir.clone());
    cfg.storage_backend = StorageBackendKind::S3;
    cfg.s3_bucket = Some(bucket.clone());
    cfg.s3_endpoint = Some(endpoint.clone());
    cfg.s3_region = "us-east-1".to_string();
    cfg.s3_access_key_id = Some(access_key.clone());
    cfg.s3_secret_access_key = Some(secret_key.clone());
    let state = AppState::new(Arc::new(cfg), pool.clone());

    // ── Operasi trait langsung ─────────────────────────────────────────
    state
        .storage
        .put_bytes(&state, None, "smoke/a.txt", b"halo s3")
        .await
        .expect("put_bytes");
    let got = state
        .storage
        .get_bytes(&state, None, "smoke/a.txt")
        .await
        .expect("get_bytes");
    assert_eq!(got, b"halo s3");

    // Stream + Range (offset 2, len 3 → "lo ")
    let slice = collect_stream(&state, "smoke/a.txt", 2, Some(3)).await;
    assert_eq!(slice, b"lo ");
    // local_path untuk objek S3 → None
    assert!(
        state
            .storage
            .local_path(&state, None, "smoke/a.txt")
            .await
            .is_none(),
        "objek S3 tidak punya path lokal"
    );

    // Copy + relocate (sama-sama S3)
    state
        .storage
        .copy(&state, None, "smoke/a.txt", None, "smoke/b.txt")
        .await
        .expect("copy s3");
    assert_eq!(
        state
            .storage
            .get_bytes(&state, None, "smoke/b.txt")
            .await
            .unwrap(),
        b"halo s3"
    );
    state
        .storage
        .relocate(&state, None, "smoke/b.txt", None, "smoke/c.txt")
        .await
        .expect("relocate s3");
    assert!(state
        .storage
        .get_bytes(&state, None, "smoke/b.txt")
        .await
        .is_err());
    assert_eq!(
        state
            .storage
            .get_bytes(&state, None, "smoke/c.txt")
            .await
            .unwrap(),
        b"halo s3"
    );

    // put_from_path — semantik move dari spool lokal
    let spool = upload_dir.join("spool.bin");
    std::fs::write(&spool, b"isi spool").unwrap();
    state
        .storage
        .put_from_path(&state, None, "smoke/d.txt", &spool)
        .await
        .expect("put_from_path");
    assert!(!spool.exists(), "spool harus hilang setelah move");
    assert_eq!(
        state
            .storage
            .get_bytes(&state, None, "smoke/d.txt")
            .await
            .unwrap(),
        b"isi spool"
    );

    // Multipart manual — file 70 MiB (> ambang tunggal 64 MiB)
    let block: Vec<u8> = (0..1024u32).map(|i| (i % 251) as u8).collect();
    let big = block.repeat(70 * 1024);
    let big_spool = upload_dir.join("big.bin");
    std::fs::write(&big_spool, &big).unwrap();
    state
        .storage
        .put_from_path(&state, None, "smoke/big.bin", &big_spool)
        .await
        .expect("put multipart");
    let back = state
        .storage
        .get_bytes(&state, None, "smoke/big.bin")
        .await
        .expect("get multipart");
    assert_eq!(back.len(), big.len(), "ukuran multipart");
    assert_eq!(back, big, "isi multipart utuh");

    // Delete idempoten
    state
        .storage
        .delete(&state, None, "smoke/a.txt")
        .await
        .expect("delete");
    assert!(state
        .storage
        .get_bytes(&state, None, "smoke/a.txt")
        .await
        .is_err());
    state
        .storage
        .delete(&state, None, "smoke/a.txt")
        .await
        .expect("delete kedua tetap Ok");

    // ── Jalur HTTP: WebDAV PUT (spool → S3) → GET → Range → DELETE ────
    let hash = bcrypt::hash("secret123", 10).unwrap();
    sqlx::query(
        "INSERT INTO User (id, email, password, fullName, role, storageLimit, storageUsed, isActive, createdAt, updatedAt) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind("s3-owner")
    .bind("s3@ravaa.local")
    .bind(&hash)
    .bind("S3 Owner")
    .bind("user")
    .bind(5_368_709_120i64)
    .bind(0i64)
    .bind(true)
    .bind(db::prisma_now())
    .bind(db::prisma_now())
    .execute(&pool)
    .await
    .expect("seed user");

    let app = build_app(state.clone());
    let basic = base64::engine::general_purpose::STANDARD.encode("s3@ravaa.local:secret123");

    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/webdav/s3-smoke.txt")
                .header(header::AUTHORIZATION, format!("Basic {basic}"))
                .body(Body::from("isi dari webdav ke s3"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED, "PUT webdav");

    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/webdav/s3-smoke.txt")
                .header(header::AUTHORIZATION, format!("Basic {basic}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK, "GET webdav");
    let bytes = to_bytes(res.into_body(), usize::MAX).await.unwrap();
    assert_eq!(&bytes[..], b"isi dari webdav ke s3");

    // Objek benar-benar di bucket dengan key = filePath DB
    let rel: String = sqlx::query("SELECT filePath FROM File WHERE name = ?")
        .bind("s3-smoke.txt")
        .fetch_one(&pool)
        .await
        .expect("file row")
        .get("filePath");
    assert_eq!(
        state.storage.get_bytes(&state, None, &rel).await.unwrap(),
        b"isi dari webdav ke s3"
    );

    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/webdav/s3-smoke.txt")
                .header(header::AUTHORIZATION, format!("Basic {basic}"))
                .header(header::RANGE, "bytes=4-9")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::PARTIAL_CONTENT, "GET range");
    let bytes = to_bytes(res.into_body(), usize::MAX).await.unwrap();
    assert_eq!(&bytes[..], b"dari w");

    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri("/webdav/s3-smoke.txt")
                .header(header::AUTHORIZATION, format!("Basic {basic}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NO_CONTENT, "DELETE webdav");
    // DELETE WebDAV = soft-trash (byte dipertahankan untuk restore) —
    // objek S3 harus tetap ada, baris ter-trashed.
    let trashed: bool = sqlx::query("SELECT isTrashed FROM File WHERE name = ?")
        .bind("s3-smoke.txt")
        .fetch_one(&pool)
        .await
        .expect("file row")
        .get("isTrashed");
    assert!(trashed, "DELETE webdav harus soft-trash");
    assert_eq!(
        state.storage.get_bytes(&state, None, &rel).await.unwrap(),
        b"isi dari webdav ke s3"
    );
    // Hapus permanen (jalur purge lifecycle) memakai helper yang sama —
    // objek harus hilang.
    ravaa_server::files::storage::delete_file_bytes(&state, &rel, None).await;
    assert!(
        state.storage.get_bytes(&state, None, &rel).await.is_err(),
        "objek S3 harus hilang setelah delete_file_bytes"
    );

    // Bersihkan sisa kunci smoke
    for key in ["smoke/c.txt", "smoke/d.txt", "smoke/big.bin"] {
        let _ = state.storage.delete(&state, None, key).await;
    }
    let _ = std::fs::remove_dir_all(&upload_dir);
    for suf in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{suf}", db_path.display()));
    }
}
