#![cfg(not(feature = "postgres"))]
//! Integration test batch 8: versi file — `GET /api/files/{id}/versions`,
//! restore (`POST .../versions/{vid}` + alias `/restore`), hapus versi,
//! download versi (nama `<base>-<tanggal>.<ext>`), prune max 10.
//!
//! Catatan: FE (lama & Rust) memanggil `/restore` yang tak ada di repo lama —
//! kedua path dipetakan ke handler sama (deviasi sadar, lihat doc modul).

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
use serde_json::{json, Value};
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

async fn req(
    app: &axum::Router,
    method: &str,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut rb = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(t) = token {
        rb = rb.header(header::COOKIE, format!("token={t}"));
    }
    let b = body.map(json_body).unwrap_or_else(Body::empty);
    let res = app.clone().oneshot(rb.body(b).unwrap()).await.unwrap();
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

async fn insert_file(pool: &sqlx::SqlitePool, id: &str, owner: &str, name: &str) {
    sqlx::query(
        "INSERT INTO File (id, name, filePath, fileSize, mimeType, ownerId, createdAt, updatedAt) \
         VALUES (?, ?, ?, ?, 'text/plain', ?, ?, ?)",
    )
    .bind(id)
    .bind(name)
    .bind(format!("uploads/{id}.txt"))
    .bind(10)
    .bind(owner)
    .bind(db::prisma_now())
    .bind(db::prisma_now())
    .execute(pool)
    .await
    .expect("insert file");
}

async fn insert_version(
    pool: &sqlx::SqlitePool,
    id: &str,
    file_id: &str,
    rel: &str,
    size: i64,
    created: &str,
) {
    sqlx::query(
        "INSERT INTO FileVersion (id, fileId, filePath, storageLocation, fileSize, mimeType, createdAt) \
         VALUES (?, ?, ?, NULL, ?, 'text/plain', ?)",
    )
    .bind(id)
    .bind(file_id)
    .bind(rel)
    .bind(size)
    .bind(created)
    .execute(pool)
    .await
    .expect("insert version");
}

async fn tmp_db(tag: &str) -> (PathBuf, sqlx::SqlitePool) {
    let pid = std::process::id();
    let db_path = std::env::temp_dir().join(format!("ravaa-versions-{tag}-{pid}.db"));
    let _ = std::fs::remove_file(&db_path);
    let pool = db::connect(&db_path).await.expect("buka db");
    (db_path, pool)
}

#[tokio::test]
async fn versions_flow() {
    let (db_path, pool) = tmp_db("v").await;
    insert_user(&pool, "v1", "v1@ravaa.local").await;
    insert_user(&pool, "v2", "v2@ravaa.local").await;
    insert_file(&pool, "f1", "v1", "catatan.txt").await;
    insert_file(&pool, "f2", "v1", "lain.txt").await;

    // Versi: 3 baris (2 lama + 1 baru); createdAt DESC.
    insert_version(
        &pool,
        "ver-old",
        "f1",
        "uploads/v1-older.txt",
        5,
        "2026-01-01T00:00:00.000Z",
    )
    .await;
    insert_version(
        &pool,
        "ver-mid",
        "f1",
        "uploads/v1-mid.txt",
        7,
        "2026-06-01T00:00:00.000Z",
    )
    .await;
    insert_version(
        &pool,
        "ver-new",
        "f1",
        "uploads/v1-new.txt",
        9,
        "2026-12-01T00:00:00.000Z",
    )
    .await;

    // Bytes versi di upload_dir/uploads (filePath relatif = "uploads/...").
    let up = std::env::temp_dir().join("ravaa-test-uploads");
    let rel_dir = up.join("uploads");
    std::fs::create_dir_all(&rel_dir).unwrap();
    std::fs::write(rel_dir.join("v1-older.txt"), b"OLDER").unwrap();
    std::fs::write(rel_dir.join("v1-mid.txt"), b"MIDDLE").unwrap();
    std::fs::write(rel_dir.join("v1-new.txt"), b"NEWVER!").unwrap();
    std::fs::write(rel_dir.join("f1.txt"), b"CURRENT!!").unwrap();

    let app = build_app(AppState::new(
        Arc::new(test_config(db_path.clone())),
        pool.clone(),
    ));
    let t1 = login(&app, "v1@ravaa.local", "secret123").await;
    let t2 = login(&app, "v2@ravaa.local", "secret123").await;

    // 401 tanpa sesi.
    let (st, _) = req(&app, "GET", "/api/files/f1/versions", None, None).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    // Bukan pemilik & tak ada share → 403.
    let (st, v) = req(&app, "GET", "/api/files/f1/versions", Some(&t2), None).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "{v}");
    assert_eq!(v["error"], "Access denied");

    // 200 — current + versi DESC + canDeleteVersions (pemilik = true).
    let (st, v) = req(&app, "GET", "/api/files/f1/versions", Some(&t1), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let ids: Vec<&str> = v["data"]["versions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec!["ver-new", "ver-mid", "ver-old"], "DESC: {v}");
    assert_eq!(v["data"]["current"]["id"], "f1");
    assert_eq!(v["data"]["current"]["fileSize"], "10");
    assert_eq!(v["data"]["canDeleteVersions"], true);
    assert_eq!(v["data"]["versions"][0]["fileSize"], "9", "BigInt → string");

    // File tak ada → 404 (setelah canEditFile — pakai file asing? tidak;
    // canEditFile false → 403 dulu; file hilang = canEditFile false → 403).
    let (st, v) = req(
        &app,
        "GET",
        "/api/files/tidak-ada/versions",
        Some(&t1),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN, "{v}");

    // ── Restore via alias /restore (dipakai FE) ────────────────────────
    let (st, v) = req(
        &app,
        "POST",
        "/api/files/f1/versions/ver-old/restore",
        Some(&t1),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["file"]["id"], "f1");
    // Byte versi lama kini jadi isi file aktif — path baru = generateStoredPath
    // (timestamp prefix), identik moveFileBytes lama.
    let new_rel: String = sqlx::query("SELECT filePath FROM File WHERE id = 'f1'")
        .fetch_one(&pool)
        .await
        .unwrap()
        .get("filePath");
    assert_ne!(new_rel, "uploads/f1.txt", "path aktif = stored path baru");
    let cur = std::fs::read(
        std::env::temp_dir()
            .join("ravaa-test-uploads")
            .join(&new_rel),
    )
    .unwrap();
    assert_eq!(cur, b"OLDER", "restore pindahkan byte versi");
    // Baris ver-old terhapus; ver-lama (bytes lama) jadi versi baru.
    let rows: Vec<String> =
        sqlx::query("SELECT id FROM FileVersion WHERE fileId = 'f1' ORDER BY createdAt ASC")
            .fetch_all(&pool)
            .await
            .unwrap()
            .iter()
            .map(|r| r.get("id"))
            .collect();
    assert!(rows.contains(&"ver-mid".to_string()), "sisa: {rows:?}");
    assert!(!rows.contains(&"ver-old".to_string()), "ver-old terhapus");
    // fileSize file = ukuran versi lama (5).
    let size: i64 = sqlx::query("SELECT fileSize FROM File WHERE id = 'f1'")
        .fetch_one(&pool)
        .await
        .unwrap()
        .get("fileSize");
    assert_eq!(size, 5);
    // contentHash di-null-kan.
    let hash: Option<String> = sqlx::query("SELECT contentHash FROM File WHERE id = 'f1'")
        .fetch_one(&pool)
        .await
        .unwrap()
        .get("contentHash");
    assert!(hash.is_none());

    // Restore versi milik file lain → 404.
    insert_version(
        &pool,
        "ver-x",
        "f2",
        "uploads/v1-x.txt",
        3,
        "2026-01-01T00:00:00.000Z",
    )
    .await;
    let (st, v) = req(
        &app,
        "POST",
        "/api/files/f1/versions/ver-x/restore",
        Some(&t1),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND, "{v}");
    assert_eq!(v["error"], "Version not found");

    // Versi tak ada → 404.
    let (st, v) = req(
        &app,
        "POST",
        "/api/files/f1/versions/hilang/restore",
        Some(&t1),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND, "{v}");

    // Bukan pemilik → 403.
    let (st, v) = req(
        &app,
        "POST",
        "/api/files/f1/versions/ver-mid/restore",
        Some(&t2),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN, "{v}");

    // ── Download versi ─────────────────────────────────────────────────
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/files/f1/versions/ver-mid/download")
                .header(header::COOKIE, format!("token={t1}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let cd = res
        .headers()
        .get(header::CONTENT_DISPOSITION)
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    // Nama: catatan-<tanggal versi>.txt (UTC, quirk lastIndexOf '.').
    assert!(
        cd.starts_with("attachment; filename=\"catatan-2026-06-01.txt\""),
        "Content-Disposition: {cd}"
    );
    assert_eq!(
        res.headers().get(header::CACHE_CONTROL).unwrap(),
        "private, no-store"
    );
    let bytes = to_bytes(res.into_body(), usize::MAX).await.unwrap();
    assert_eq!(&bytes[..], b"MIDDLE");

    // Bukan pemilik download → 403.
    let (st, _) = req(
        &app,
        "GET",
        "/api/files/f1/versions/ver-mid/download",
        Some(&t2),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);

    // ── Hapus versi (pemilik saja) ─────────────────────────────────────
    let (st, v) = req(
        &app,
        "DELETE",
        "/api/files/f1/versions/ver-mid",
        Some(&t2),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN, "{v}");

    let (st, v) = req(
        &app,
        "DELETE",
        "/api/files/f1/versions/ver-mid",
        Some(&t1),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["deleted"], true);
    // Bytes terhapus.
    assert!(!rel_dir.join("v1-mid.txt").exists(), "bytes versi terhapus");

    // Hapus lagi → 404.
    let (st, v) = req(
        &app,
        "DELETE",
        "/api/files/f1/versions/ver-mid",
        Some(&t1),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND, "{v}");

    // File tak ada delete versi → 404.
    let (st, _) = req(
        &app,
        "DELETE",
        "/api/files/hilang/versions/ver-old",
        Some(&t1),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);

    // Bersihkan.
    let _ = std::fs::remove_dir_all(&up);
}

#[tokio::test]
async fn versions_prune_max_ten() {
    let (db_path, pool) = tmp_db("prune").await;
    insert_user(&pool, "p1", "p1@ravaa.local").await;
    insert_file(&pool, "pf", "p1", "banyak.txt").await;

    for i in 0..12 {
        let created = format!("2026-{:02}-{:02}T00:00:00.000Z", (i % 12) + 1, (i % 27) + 1);
        sqlx::query(
            "INSERT INTO FileVersion (id, fileId, filePath, storageLocation, fileSize, mimeType, createdAt) \
             VALUES (?, 'pf', ?, NULL, 4, 'text/plain', ?)",
        )
        .bind(format!("pv{i}"))
        .bind(format!("uploads/pv{i}.txt"))
        .bind(&created)
        .execute(&pool)
        .await
        .unwrap();
    }

    let app = build_app(AppState::new(
        Arc::new(test_config(db_path.clone())),
        pool.clone(),
    ));
    let t1 = login(&app, "p1@ravaa.local", "secret123").await;

    // Byte versi yang akan di-restore (pindah ke path aktif).
    let up = std::env::temp_dir()
        .join("ravaa-test-uploads")
        .join("uploads");
    std::fs::create_dir_all(&up).unwrap();
    std::fs::write(up.join("pv11.txt"), b"V11!").unwrap();

    let (st, v) = req(&app, "GET", "/api/files/pf/versions", Some(&t1), None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(
        v["data"]["versions"].as_array().unwrap().len(),
        12,
        "sebelum prune"
    );

    // Restore salah satu → prune ke max 10 (oldest ASC dibuang).
    let (st, v) = req(
        &app,
        "POST",
        "/api/files/pf/versions/pv11/restore",
        Some(&t1),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");

    let count: i64 = sqlx::query("SELECT COUNT(*) FROM FileVersion WHERE fileId = 'pf'")
        .fetch_one(&pool)
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        count, 10,
        "prune max 10 (12 - 1 + 1 baru - 2 terhapus = 10)"
    );
}
