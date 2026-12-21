#![cfg(not(feature = "postgres"))]
//! Integration test batch 5: `GET /api/search`, `GET /api/files/recent`,
//! `GET /api/files/starred` — mirror route Next.js lama termasuk quirk
//! (`Number()` limit recent, folder search tanpa filter trashed, snippet
//! content, urutan name-before-content, location path).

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
use serde_json::Value;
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

async fn get_json(app: &axum::Router, uri: &str, token: Option<&str>) -> (StatusCode, Value) {
    let mut rb = Request::builder().uri(uri);
    if let Some(t) = token {
        rb = rb.header(header::COOKIE, format!("token={t}"));
    }
    let res = app
        .clone()
        .oneshot(rb.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = res.status();
    (status, body_json(res).await)
}

fn ids(v: &Value) -> Vec<String> {
    v["data"]["files"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|f| f["id"].as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default()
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

#[allow(clippy::too_many_arguments)]
async fn insert_file(
    pool: &sqlx::SqlitePool,
    id: &str,
    name: &str,
    folder: Option<&str>,
    owner: &str,
    starred: bool,
    trashed: bool,
    updated: &str,
) {
    sqlx::query(
        "INSERT INTO File (id, name, folderId, ownerId, filePath, storageLocation, mimeType, fileSize, isStarred, isTrashed, createdAt, updatedAt) \
         VALUES (?, ?, ?, ?, ?, NULL, 'text/plain', 4, ?, ?, ?, ?)",
    )
    .bind(id)
    .bind(name)
    .bind(folder)
    .bind(owner)
    .bind(format!("{owner}/{name}"))
    .bind(starred)
    .bind(trashed)
    .bind(updated)
    .bind(updated)
    .execute(pool)
    .await
    .expect("insert file");
}

async fn insert_folder(
    pool: &sqlx::SqlitePool,
    id: &str,
    name: &str,
    parent: Option<&str>,
    owner: &str,
    trashed: bool,
) {
    sqlx::query(
        "INSERT INTO Folder (id, name, parentId, ownerId, isTrashed, createdAt, updatedAt) \
         VALUES (?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(id)
    .bind(name)
    .bind(parent)
    .bind(owner)
    .bind(trashed)
    .bind(db::prisma_now())
    .bind(db::prisma_now())
    .execute(pool)
    .await
    .expect("insert folder");
}

async fn insert_index(pool: &sqlx::SqlitePool, id: &str, file: &str, content: &str) {
    sqlx::query(
        "INSERT INTO FileContentIndex (id, fileId, content, updatedAt) VALUES (?, ?, ?, ?)",
    )
    .bind(id)
    .bind(file)
    .bind(content)
    .bind(db::prisma_now())
    .execute(pool)
    .await
    .expect("insert index");
}

#[tokio::test]
async fn search_flow() {
    let pid = std::process::id();
    let db_path = std::env::temp_dir().join(format!("ravaa-drive-test-search-{pid}.db"));
    let _ = std::fs::remove_file(&db_path);
    let pool = db::connect(&db_path).await.expect("buka db");

    insert_user(&pool, "s1", "s1@ravaa.local").await;
    insert_user(&pool, "s2", "s2@ravaa.local").await;

    insert_folder(&pool, "sf-root", "Documents", None, "s1", false).await;
    insert_folder(&pool, "sf-sub", "Laporan", Some("sf-root"), "s1", false).await;
    insert_folder(&pool, "sf-trash", "Arsip", None, "s1", true).await;

    insert_file(
        &pool,
        "sfa",
        "catatan.txt",
        Some("sf-sub"),
        "s1",
        false,
        false,
        "2026-01-01T00:00:00.000Z",
    )
    .await;
    insert_file(
        &pool,
        "sfb",
        "foto.jpg",
        None,
        "s1",
        false,
        false,
        "2026-01-02T00:00:00.000Z",
    )
    .await;
    insert_file(
        &pool,
        "sfc",
        "rahasia.txt",
        None,
        "s1",
        false,
        true,
        "2026-01-03T00:00:00.000Z",
    )
    .await;
    insert_file(
        &pool,
        "sfd",
        "lain.txt",
        None,
        "s2",
        false,
        false,
        "2026-01-04T00:00:00.000Z",
    )
    .await;
    // Konten panjang: kecocokan di offset > 60 → ellipsis + matchStart.
    let content = format!(
        "{} kata kunci tersembunyi {}",
        "x".repeat(100),
        "y".repeat(30)
    );
    insert_index(&pool, "si1", "sfb", &content).await;
    // File trashed dengan indeks — tak boleh muncul.
    insert_index(&pool, "si2", "sfc", "kata kunci tersembunyi juga").await;

    let app = build_app(AppState::new(
        Arc::new(test_config(db_path.clone())),
        pool.clone(),
    ));
    let t1 = login(&app, "s1@ravaa.local", "secret123").await;

    // 401 tanpa sesi.
    let (st, _) = get_json(&app, "/api/search?q=catatan", None).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    // Query < 2 char / kosong → sukses kosong.
    for uri in ["/api/search", "/api/search?q=", "/api/search?q=x"] {
        let (st, v) = get_json(&app, uri, Some(&t1)).await;
        assert_eq!(st, StatusCode::OK, "{uri}");
        assert_eq!(v["data"]["files"].as_array().unwrap().len(), 0, "{uri}");
        assert_eq!(v["data"]["folders"].as_array().unwrap().len(), 0, "{uri}");
    }

    // Cocok nama — hanya milik s1, tanpa yang trashed.
    let (st, v) = get_json(&app, "/api/search?q=catatan", Some(&t1)).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(ids(&v), vec!["sfa".to_string()]);
    let f = &v["data"]["files"][0];
    assert_eq!(f["matchType"], "name");
    assert_eq!(f["location"], "Documents/Laporan");
    // Urutan kunci: kolom file dulu, matchType, lalu location.
    let mut expect_keys: Vec<String> = vec![
        "id",
        "name",
        "folderId",
        "ownerId",
        "filePath",
        "storageLocation",
        "mimeType",
        "fileSize",
        "isStarred",
        "isTrashed",
        "contentHash",
        "createdAt",
        "updatedAt",
        "matchType",
        "location",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    expect_keys.dedup();
    let got: Vec<String> = f.as_object().unwrap().keys().cloned().collect();
    assert_eq!(got, expect_keys, "urutan kunci file hasil search");

    // Folder: termasuk yang trashed (quirk) — hanya milik s1.
    let (st, v) = get_json(&app, "/api/search?q=Arsip", Some(&t1)).await;
    assert_eq!(st, StatusCode::OK);
    let folder_ids: Vec<String> = v["data"]["folders"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(
        folder_ids,
        vec!["sf-trash".to_string()],
        "folder trashed tetap tampil"
    );
    // Query "Documents" → folder root.
    let (_, v) = get_json(&app, "/api/search?q=Documents", Some(&t1)).await;
    assert_eq!(v["data"]["folders"][0]["id"], "sf-root");

    // Cocok konten: snippet + matchStart (offset 100 > pad 60).
    let (st, v) = get_json(&app, "/api/search?q=kata+kunci", Some(&t1)).await;
    assert_eq!(st, StatusCode::OK);
    let files = v["data"]["files"].as_array().unwrap();
    assert_eq!(
        files.len(),
        1,
        "hanya file aktif s1 yang cocok konten: {files:?}"
    );
    let f = &files[0];
    assert_eq!(f["id"], "sfb");
    assert_eq!(f["matchType"], "content");
    let snippet = f["snippet"].as_str().unwrap();
    assert!(snippet.starts_with('…'), "ellipsisi awal: {snippet}");
    assert!(
        snippet.contains("kata kunci tersembunyi"),
        "isi snippet: {snippet}"
    );
    // matchStart = 100 - 40 + 1 = 61 → posisi "kata kunci" di snippet.
    assert_eq!(f["matchStart"], 61, "matchStart: {snippet}");
    let tail: String = snippet.chars().skip(61).collect();
    assert!(tail.starts_with("kata kunci"), "highlight tepat: {snippet}");

    // Foto.jpg: name tak cocok tapi konten cocok → muncul sbg content match
    // dengan location "My Drive" (tanpa folder).
    let (st, v) = get_json(&app, "/api/search?q=tersembunyi", Some(&t1)).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(ids(&v), vec!["sfb".to_string()]);
    assert_eq!(v["data"]["files"][0]["location"], "My Drive");

    // File milik s2 tak terlihat; file trashed (konten cocok) tak terlihat.
    let (_, v) = get_json(&app, "/api/search?q=rahasia", Some(&t1)).await;
    assert_eq!(v["data"]["files"].as_array().unwrap().len(), 0);
    let (_, v) = get_json(&app, "/api/search?q=lain.txt", Some(&t1)).await;
    assert_eq!(v["data"]["files"].as_array().unwrap().len(), 0);

    // 401 juga berlaku utk recent/starred.
    for uri in ["/api/files/recent", "/api/files/starred"] {
        let (st, _) = get_json(&app, uri, None).await;
        assert_eq!(st, StatusCode::UNAUTHORIZED, "{uri}");
    }

    let _ = std::fs::remove_file(&db_path);
}

#[tokio::test]
async fn recent_starred_flow() {
    let pid = std::process::id();
    let db_path = std::env::temp_dir().join(format!("ravaa-drive-test-recent-{pid}.db"));
    let _ = std::fs::remove_file(&db_path);
    let pool = db::connect(&db_path).await.expect("buka db");

    insert_user(&pool, "r1", "r1@ravaa.local").await;
    insert_user(&pool, "r2", "r2@ravaa.local").await;

    // 5 file: updatedAt menurun, satu starred, satu trashed, satu milik r2.
    insert_file(
        &pool,
        "rf1",
        "a.txt",
        None,
        "r1",
        false,
        false,
        "2026-05-05T00:00:00.000Z",
    )
    .await;
    insert_file(
        &pool,
        "rf2",
        "b.txt",
        None,
        "r1",
        true,
        false,
        "2026-05-04T00:00:00.000Z",
    )
    .await;
    insert_file(
        &pool,
        "rf3",
        "c.txt",
        None,
        "r1",
        false,
        false,
        "2026-05-03T00:00:00.000Z",
    )
    .await;
    insert_file(
        &pool,
        "rf4",
        "d.txt",
        None,
        "r1",
        false,
        true,
        "2026-05-06T00:00:00.000Z",
    )
    .await;
    insert_file(
        &pool,
        "rf5",
        "e.txt",
        None,
        "r2",
        true,
        false,
        "2026-05-07T00:00:00.000Z",
    )
    .await;
    insert_file(
        &pool,
        "rf6",
        "z.txt",
        None,
        "r1",
        true,
        false,
        "2026-05-02T00:00:00.000Z",
    )
    .await;

    let app = build_app(AppState::new(
        Arc::new(test_config(db_path.clone())),
        pool.clone(),
    ));
    let t1 = login(&app, "r1@ravaa.local", "secret123").await;

    // Recent: urut updatedAt desc, tanpa trashed & tanpa milik r2.
    let (st, v) = get_json(&app, "/api/files/recent", Some(&t1)).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(ids(&v), vec!["rf1", "rf2", "rf3", "rf6"]);

    // `Number()` limit: kosong/0/abc → 50 (4 file < 50, tetap 4).
    for uri in [
        "/api/files/recent?limit=",
        "/api/files/recent?limit=0",
        "/api/files/recent?limit=abc",
    ] {
        let (_, v) = get_json(&app, uri, Some(&t1)).await;
        assert_eq!(ids(&v).len(), 4, "{uri}");
    }
    // limit=1 → 1 hasil; limit=-5 → Math.max(-5,1)=1.
    for uri in ["/api/files/recent?limit=1", "/api/files/recent?limit=-5"] {
        let (_, v) = get_json(&app, uri, Some(&t1)).await;
        assert_eq!(ids(&v), vec!["rf1".to_string()], "{uri}");
    }
    // limit=0x10 → 16 (Number hex) > 4 data → semua; limit=2 → 2.
    let (_, v) = get_json(&app, "/api/files/recent?limit=0x10", Some(&t1)).await;
    assert_eq!(ids(&v).len(), 4, "hex 16");
    let (_, v) = get_json(&app, "/api/files/recent?limit=2", Some(&t1)).await;
    assert_eq!(ids(&v), vec!["rf1".to_string(), "rf2".to_string()]);

    // Starred: isStarred saja, urut name ASC, tanpa limit, tanpa trashed.
    let (st, v) = get_json(&app, "/api/files/starred", Some(&t1)).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(ids(&v), vec!["rf2", "rf6"], "urut name asc");

    // Milik r2: starred-nya sendiri saja.
    let t2 = login(&app, "r2@ravaa.local", "secret123").await;
    let (_, v) = get_json(&app, "/api/files/starred", Some(&t2)).await;
    assert_eq!(ids(&v), vec!["rf5"]);
    let (_, v) = get_json(&app, "/api/files/recent", Some(&t2)).await;
    assert_eq!(ids(&v), vec!["rf5"]);

    let _ = std::fs::remove_file(&db_path);
}
