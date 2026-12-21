#![cfg(not(feature = "postgres"))]
//! Integration test batch 6: `POST /api/files/bulk-delete`, `/bulk-move`,
//! `/bulk-share`, `/copy`, `/bulk-download` — mirror route Next.js lama
//! termasuk quirk (hitungan `deleted` = panjang array klasifikasi, folder
//! trashed tak ikut bulk-move, re-aktivasi share tak dihitung, nama salinan
//! `" - Copy (n)"`, path zip berantai nama folder, dst).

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
use std::io::Read;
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

async fn post_json(
    app: &axum::Router,
    uri: &str,
    token: Option<&str>,
    body: Value,
) -> (StatusCode, Value) {
    let mut rb = Request::builder()
        .method("POST")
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
    rel_path: &str,
    size: i64,
    trashed: bool,
) {
    sqlx::query(
        "INSERT INTO File (id, name, folderId, ownerId, filePath, storageLocation, mimeType, fileSize, isStarred, isTrashed, createdAt, updatedAt) \
         VALUES (?, ?, ?, ?, ?, NULL, 'text/plain', ?, 0, ?, ?, ?)",
    )
    .bind(id)
    .bind(name)
    .bind(folder)
    .bind(owner)
    .bind(rel_path)
    .bind(size)
    .bind(trashed)
    .bind(db::prisma_now())
    .bind(db::prisma_now())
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

/// Share kolaboratif (email-share, `recipientRemovedAt` opsional).
#[allow(clippy::too_many_arguments)]
async fn insert_share(
    pool: &sqlx::SqlitePool,
    id: &str,
    kind: &str,
    item: &str,
    by: &str,
    with: &str,
    permission: &str,
    removed: bool,
) {
    sqlx::query(
        "INSERT INTO Share (id, shareableType, shareableId, sharedById, sharedWithId, permission, recipientRemovedAt, createdAt, updatedAt) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(id)
    .bind(kind)
    .bind(item)
    .bind(by)
    .bind(with)
    .bind(permission)
    .bind(if removed { Some(db::prisma_now()) } else { None::<String> })
    .bind(db::prisma_now())
    .bind(db::prisma_now())
    .execute(pool)
    .await
    .expect("insert share");
}

async fn file_trashed(pool: &sqlx::SqlitePool, id: &str) -> bool {
    sqlx::query("SELECT isTrashed FROM File WHERE id = ?")
        .bind(id)
        .fetch_one(pool)
        .await
        .unwrap()
        .get::<bool, _>("isTrashed")
}

async fn folder_trashed(pool: &sqlx::SqlitePool, id: &str) -> bool {
    sqlx::query("SELECT isTrashed FROM Folder WHERE id = ?")
        .bind(id)
        .fetch_one(pool)
        .await
        .unwrap()
        .get::<bool, _>("isTrashed")
}

fn tmp_paths(tag: &str) -> (PathBuf, PathBuf, PathBuf) {
    let pid = std::process::id();
    let db_path = std::env::temp_dir().join(format!("ravaa-bulk-{tag}-{pid}.db"));
    let upload = std::env::temp_dir().join(format!("ravaa-bulk-{tag}-{pid}-up"));
    let _ = std::fs::remove_file(&db_path);
    let _ = std::fs::remove_dir_all(&upload);
    std::fs::create_dir_all(&upload).unwrap();
    (db_path, upload.clone(), upload)
}

// ── bulk-delete ─────────────────────────────────────────────────────────

#[tokio::test]
async fn bulk_delete_flow() {
    let (db_path, upload, _) = tmp_paths("del");
    let pool = db::connect(&db_path).await.expect("buka db");

    insert_user(&pool, "d1", "d1@ravaa.local").await;
    insert_user(&pool, "d2", "d2@ravaa.local").await;
    insert_folder(&pool, "df1", "Folder D1", None, "d1", false).await;
    insert_folder(&pool, "df2", "Folder D2", None, "d2", false).await;

    insert_file(&pool, "da", "a.txt", None, "d1", "d1/a.txt", 4, false).await;
    insert_file(&pool, "db", "b.txt", None, "d2", "d2/b.txt", 4, false).await;
    insert_file(&pool, "dc", "c.txt", None, "d2", "d2/c.txt", 4, false).await;
    // File D2 → share edit ke D1 (canEditFile lolos).
    insert_share(&pool, "sh1", "file", "db", "d2", "d1", "edit", false).await;
    // File D2 → share view saja (di-skip).
    insert_share(&pool, "sh2", "file", "dc", "d2", "d1", "view", false).await;

    let app = build_app(AppState::new(
        Arc::new(test_config(db_path.clone(), upload)),
        pool.clone(),
    ));
    let t1 = login(&app, "d1@ravaa.local", "secret123").await;

    // 401 tanpa sesi.
    let (st, _) = post_json(
        &app,
        "/api/files/bulk-delete",
        None,
        json!({ "ids": ["da"] }),
    )
    .await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    // 400 ids kosong.
    let (st, v) = post_json(&app, "/api/files/bulk-delete", Some(&t1), json!({})).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert_eq!(v["error"], "No items provided");

    // Quirk: `deleted` = panjang array klasifikasi (folder D2 yang TIDAK
    // tersentuh update tetap dihitung; file view-only TIDAK terklasifikasi
    // karena lolos canEditFile → tak dihitung).
    let (st, v) = post_json(
        &app,
        "/api/files/bulk-delete",
        Some(&t1),
        json!({ "ids": ["da", "db", "dc", "df1", "df2", "unknown-x"] }),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    // Quirk: view-only TIDAK masuk trashed_file_ids (di-skip sebelum
    // dihitung) → 2 file + 2 folder; folder D2 dihitung walau update 0 baris.
    assert_eq!(v["data"]["deleted"], 4, "2 file edit + 2 folder: {v}");

    assert!(file_trashed(&pool, "da").await, "owner → trash");
    assert!(file_trashed(&pool, "db").await, "editor share → trash");
    assert!(!file_trashed(&pool, "dc").await, "view-only → skip");
    assert!(folder_trashed(&pool, "df1").await, "folder owner → trash");
    assert!(
        !folder_trashed(&pool, "df2").await,
        "folder orang lain → tak disentuh"
    );

    // Indeks konten file trash ikut hilang.
    sqlx::query("INSERT INTO FileContentIndex (id, fileId, content, updatedAt) VALUES ('ix1', 'da', 'kata', ?)")
        .bind(db::prisma_now())
        .execute(&pool)
        .await
        .unwrap();
    let (st, _) = post_json(
        &app,
        "/api/files/bulk-delete",
        Some(&t1),
        json!({ "ids": ["da"] }),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let left: i64 = sqlx::query("SELECT COUNT(*) AS c FROM FileContentIndex WHERE fileId = 'da'")
        .fetch_one(&pool)
        .await
        .unwrap()
        .get("c");
    assert_eq!(left, 0, "indeks konten terhapus");
}

// ── bulk-move ───────────────────────────────────────────────────────────

#[tokio::test]
async fn bulk_move_flow() {
    let (db_path, upload, _) = tmp_paths("move");
    let pool = db::connect(&db_path).await.expect("buka db");

    insert_user(&pool, "m1", "m1@ravaa.local").await;
    insert_user(&pool, "m2", "m2@ravaa.local").await;
    insert_folder(&pool, "mroot", "Root", None, "m1", false).await;
    insert_folder(&pool, "msub", "Sub", Some("mroot"), "m1", false).await;
    insert_folder(&pool, "mtrash", "Trash", None, "m1", true).await;
    insert_folder(&pool, "ms2", "Folder M2", None, "m2", false).await;

    insert_file(&pool, "ma", "a.txt", None, "m1", "m1/a.txt", 4, false).await;
    insert_file(&pool, "mb", "b.txt", None, "m1", "m1/b.txt", 4, true).await;
    insert_file(&pool, "mc", "c.txt", None, "m2", "m2/c.txt", 4, false).await;
    // File M2 share edit ke M1 → boleh pindah dalam pohon M2.
    insert_share(&pool, "ms", "file", "mc", "m2", "m1", "edit", false).await;

    let app = build_app(AppState::new(
        Arc::new(test_config(db_path.clone(), upload)),
        pool.clone(),
    ));
    let t1 = login(&app, "m1@ravaa.local", "secret123").await;

    let (st, _v) = post_json(&app, "/api/files/bulk-move", None, json!({ "ids": ["ma"] })).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
    let (st, v) = post_json(&app, "/api/files/bulk-move", Some(&t1), json!({})).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert_eq!(v["error"], "No items provided");
    let _ = v;

    // Pindah normal: file owner → sub; folder trashed tak terklasifikasi.
    let (st, v) = post_json(
        &app,
        "/api/files/bulk-move",
        Some(&t1),
        json!({ "ids": ["ma", "mb", "mtrash"], "folderId": "msub" }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["moved"], 1, "mb trashed → skip: {v}");
    assert_eq!(v["data"]["targetFolderId"], "msub");
    let ma_folder: Option<String> = sqlx::query("SELECT folderId FROM File WHERE id = 'ma'")
        .fetch_one(&pool)
        .await
        .unwrap()
        .get("folderId");
    assert_eq!(ma_folder.as_deref(), Some("msub"));

    // Folder ke dirinya sendiri / subfolder sendiri.
    let (st, v) = post_json(
        &app,
        "/api/files/bulk-move",
        Some(&t1),
        json!({ "ids": ["mroot"], "folderId": "mroot" }),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert_eq!(v["error"], "Cannot move a folder into itself");

    let (st, v) = post_json(
        &app,
        "/api/files/bulk-move",
        Some(&t1),
        json!({ "ids": ["mroot"], "folderId": "msub" }),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert_eq!(v["error"], "Cannot move a folder into its own subfolder");

    // File orang lain (editor) ke pohon M2 → pindah; ke pohon M1 → skip.
    let (st, v) = post_json(
        &app,
        "/api/files/bulk-move",
        Some(&t1),
        json!({ "ids": ["mc"], "folderId": "ms2" }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["moved"], 1, "target pohon owner sama: {v}");

    let (st, v) = post_json(
        &app,
        "/api/files/bulk-move",
        Some(&t1),
        json!({ "ids": ["mc"], "folderId": null }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["moved"], 0, "root = pohon M1 → skip: {v}");

    // Target tanpa izin → file tak pindah.
    let (st, v) = post_json(
        &app,
        "/api/files/bulk-move",
        Some(&t1),
        json!({ "ids": ["ma"], "folderId": "ms2" }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["moved"], 0, "view-only target → skip: {v}");
}

// ── bulk-share ──────────────────────────────────────────────────────────

#[tokio::test]
async fn bulk_share_flow() {
    let (db_path, upload, _) = tmp_paths("share");
    let pool = db::connect(&db_path).await.expect("buka db");

    insert_user(&pool, "s1", "s1@ravaa.local").await;
    insert_user(&pool, "s2", "s2@ravaa.local").await;
    insert_folder(&pool, "sf", "Folder S1", None, "s1", false).await;
    insert_file(&pool, "sa", "a.txt", None, "s1", "s1/a.txt", 4, false).await;

    let app = build_app(AppState::new(
        Arc::new(test_config(db_path.clone(), upload)),
        pool.clone(),
    ));
    let t1 = login(&app, "s1@ravaa.local", "secret123").await;

    let (st, _v) = post_json(
        &app,
        "/api/files/bulk-share",
        None,
        json!({ "ids": ["sa"] }),
    )
    .await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    let (st, v) = post_json(&app, "/api/files/bulk-share", Some(&t1), json!({})).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert_eq!(v["error"], "No items provided");

    let (st, v) = post_json(
        &app,
        "/api/files/bulk-share",
        Some(&t1),
        json!({ "ids": ["sa"], "email": "" }),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert_eq!(v["error"], "Email is required");

    let (st, v) = post_json(
        &app,
        "/api/files/bulk-share",
        Some(&t1),
        json!({ "ids": ["sa"], "email": "ghost@ravaa.local" }),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    assert_eq!(v["error"], "User not found");

    let (st, v) = post_json(
        &app,
        "/api/files/bulk-share",
        Some(&t1),
        json!({ "ids": ["sa"], "email": "s1@ravaa.local" }),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert_eq!(v["error"], "Cannot share with yourself");

    // Share baru → shared = 2 (file + folder), baris dibuat.
    let (st, v) = post_json(
        &app,
        "/api/files/bulk-share",
        Some(&t1),
        json!({ "ids": ["sa", "sf"], "email": "s2@ravaa.local", "permission": "edit" }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["shared"], 2);
    assert_eq!(v["data"]["targetUser"]["email"], "s2@ravaa.local");
    let shares: i64 = sqlx::query("SELECT COUNT(*) AS c FROM Share WHERE sharedWithId = 's2'")
        .fetch_one(&pool)
        .await
        .unwrap()
        .get("c");
    assert_eq!(shares, 2);

    // Sudah aktif → diabaikan (shared = 0, tanpa baris ganda).
    let (st, v) = post_json(
        &app,
        "/api/files/bulk-share",
        Some(&t1),
        json!({ "ids": ["sa", "sf"], "email": "s2@ravaa.local", "permission": "edit" }),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["data"]["shared"], 0, "sudah aktif → tak dihitung: {v}");
    let shares: i64 = sqlx::query("SELECT COUNT(*) AS c FROM Share WHERE sharedWithId = 's2'")
        .fetch_one(&pool)
        .await
        .unwrap()
        .get("c");
    assert_eq!(shares, 2, "tak ada baris ganda");

    // Penerima pernah menghapus → re-aktivasi, TANPA menghitung shared.
    sqlx::query("UPDATE Share SET recipientRemovedAt = ? WHERE shareableId = 'sa'")
        .bind(db::prisma_now())
        .execute(&pool)
        .await
        .unwrap();
    let (st, v) = post_json(
        &app,
        "/api/files/bulk-share",
        Some(&t1),
        json!({ "ids": ["sa"], "email": "s2@ravaa.local", "permission": "view" }),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["data"]["shared"], 0, "re-aktivasi tak dihitung: {v}");
    let removed: Option<String> = sqlx::query(
        "SELECT recipientRemovedAt FROM Share WHERE shareableId = 'sa' AND sharedWithId = 's2'",
    )
    .fetch_one(&pool)
    .await
    .unwrap()
    .get("recipientRemovedAt");
    assert!(removed.is_none(), "recipientRemovedAt di-nol-kan");
}

// ── copy ────────────────────────────────────────────────────────────────

#[tokio::test]
async fn copy_flow() {
    let (db_path, upload, _) = tmp_paths("copy");
    let pool = db::connect(&db_path).await.expect("buka db");

    insert_user(&pool, "c1", "c1@ravaa.local").await;
    insert_user(&pool, "c2", "c2@ravaa.local").await;

    // Byte fisik untuk file sumber.
    std::fs::create_dir_all(upload.join("c1")).unwrap();
    std::fs::write(upload.join("c1/orig.txt"), "ISI-ASLI").unwrap();
    std::fs::write(upload.join("c1/anak.txt"), "ISI-ANAK").unwrap();

    insert_folder(&pool, "cf", "Folder C1", None, "c1", false).await;
    insert_file(&pool, "ca", "orig.txt", None, "c1", "c1/orig.txt", 8, false).await;
    insert_file(
        &pool,
        "cb",
        "anak.txt",
        Some("cf"),
        "c1",
        "c1/anak.txt",
        8,
        false,
    )
    .await;
    insert_file(&pool, "cx", "lain.txt", None, "c2", "c2/lain.txt", 4, false).await;

    let app = build_app(AppState::new(
        Arc::new(test_config(db_path.clone(), upload.clone())),
        pool.clone(),
    ));
    let t1 = login(&app, "c1@ravaa.local", "secret123").await;

    let (st, _) = post_json(&app, "/api/files/copy", None, json!({ "ids": [] })).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    let (st, v) = post_json(&app, "/api/files/copy", Some(&t1), json!({})).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert_eq!(v["error"], "No items provided");

    // Semua non-milik → 400.
    let (st, v) = post_json(
        &app,
        "/api/files/copy",
        Some(&t1),
        json!({ "ids": [{ "id": "cx", "type": "file" }] }),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert_eq!(v["error"], "No copyable items found");

    // Salin file → "orig.txt - Copy.txt", byte identik.
    let (st, v) = post_json(
        &app,
        "/api/files/copy",
        Some(&t1),
        json!({ "ids": [{ "id": "ca", "type": "file" }] }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["copied"], 1);
    let row = sqlx::query(
        "SELECT name, filePath FROM File WHERE id != 'ca' AND name LIKE 'orig%' LIMIT 1",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let name1: String = row.get("name");
    let path1: String = row.get("filePath");
    assert_eq!(
        name1, "orig - Copy.txt",
        "nama salinan pertama (splitName: base + \" - Copy\" + ext)"
    );
    assert_ne!(path1, "c1/orig.txt", "path baru, bukan timpa");
    let bytes1 = std::fs::read(upload.join(&path1)).expect("byte salinan");
    assert_eq!(bytes1, b"ISI-ASLI", "byte identik");

    // Salinan kedua → "(1)".
    let (st, v) = post_json(
        &app,
        "/api/files/copy",
        Some(&t1),
        json!({ "ids": [{ "id": "ca", "type": "file" }] }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let name2: String =
        sqlx::query("SELECT name FROM File WHERE name LIKE 'orig%Copy (1)%' LIMIT 1")
            .fetch_one(&pool)
            .await
            .unwrap()
            .get("name");
    assert_eq!(name2, "orig - Copy (1).txt");

    // Salin folder rekursif → anak file ikut ("anak - Copy.txt").
    let (st, v) = post_json(
        &app,
        "/api/files/copy",
        Some(&t1),
        json!({ "ids": [{ "id": "cf", "type": "folder" }] }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["copied"], 1);
    let (folder_name, folder_id): (String, String) = {
        let r =
            sqlx::query("SELECT name, id FROM Folder WHERE name LIKE 'Folder C1 - Copy%' LIMIT 1")
                .fetch_one(&pool)
                .await
                .unwrap();
        (r.get("name"), r.get("id"))
    };
    assert_eq!(folder_name, "Folder C1 - Copy");
    let child: String = sqlx::query("SELECT name FROM File WHERE folderId = ?")
        .bind(&folder_id)
        .fetch_one(&pool)
        .await
        .unwrap()
        .get("name");
    assert_eq!(child, "anak - Copy.txt", "nama salinan anak");

    // Kuota: storageUsed = limit (kolom stale ala app lama) → 400.
    sqlx::query("UPDATE User SET storageUsed = storageLimit WHERE id = 'c1'")
        .execute(&pool)
        .await
        .unwrap();
    let (st, v) = post_json(
        &app,
        "/api/files/copy",
        Some(&t1),
        json!({ "ids": [{ "id": "ca", "type": "file" }] }),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"], "Storage limit exceeded");
}

// ── bulk-download (ZIP streaming) ───────────────────────────────────────

#[tokio::test]
async fn bulk_download_flow() {
    let (db_path, upload, _) = tmp_paths("zip");
    let pool = db::connect(&db_path).await.expect("buka db");

    insert_user(&pool, "z1", "z1@ravaa.local").await;
    insert_user(&pool, "z2", "z2@ravaa.local").await;

    // Byte fisik: file root + file dalam folder.
    std::fs::create_dir_all(upload.join("z1/zf")).unwrap();
    std::fs::write(upload.join("z1/doc.txt"), "ISI-DOKUMEN").unwrap();
    std::fs::write(upload.join("z1/zf/1_laporan.txt"), "ISI-LAPORAN").unwrap();
    std::fs::create_dir_all(upload.join("z2/zsecret")).unwrap();
    std::fs::write(upload.join("z2/zsecret/rahasia.txt"), "RAHASIA").unwrap();

    insert_folder(&pool, "zf", "Docs", None, "z1", false).await;
    // Folder milik z2 — zx DI SINI (file root milik orang lain justru bisa
    // dilihat quirk `getFolderPermission(null) → "owner"`; jangan dipakai
    // untuk tes "No accessible items").
    insert_folder(&pool, "zsecret", "Secret", None, "z2", false).await;
    insert_file(&pool, "za", "doc.txt", None, "z1", "z1/doc.txt", 11, false).await;
    insert_file(
        &pool,
        "zb",
        "laporan.txt",
        Some("zf"),
        "z1",
        "z1/zf/1_laporan.txt",
        11,
        false,
    )
    .await;
    insert_file(
        &pool,
        "zx",
        "rahasia.txt",
        Some("zsecret"),
        "z2",
        "z2/zsecret/rahasia.txt",
        7,
        false,
    )
    .await;
    insert_file(
        &pool,
        "zt",
        "buang.txt",
        None,
        "z1",
        "z1/buang.txt",
        4,
        true,
    )
    .await;

    let app = build_app(AppState::new(
        Arc::new(test_config(db_path.clone(), upload)),
        pool.clone(),
    ));
    let t1 = login(&app, "z1@ravaa.local", "secret123").await;

    async fn zip_post(
        app: &axum::Router,
        token: &str,
        body: Value,
    ) -> (StatusCode, String, Vec<u8>) {
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/files/bulk-download")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::COOKIE, format!("token={token}"))
                    .body(json_body(body))
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = res.status();
        let ctype = res
            .headers()
            .get(header::CONTENT_TYPE)
            .map(|v| v.to_str().unwrap().to_string())
            .unwrap_or_default();
        let cdisp = res
            .headers()
            .get(header::CONTENT_DISPOSITION)
            .map(|v| v.to_str().unwrap().to_string())
            .unwrap_or_default();
        let bytes = to_bytes(res.into_body(), usize::MAX).await.unwrap();
        if status != StatusCode::OK {
            let text = String::from_utf8_lossy(&bytes).to_string();
            return (status, format!("{ctype}|{cdisp}|{text}"), bytes.to_vec());
        }
        assert_eq!(ctype, "application/zip");
        assert!(cdisp.contains("ravaa-drive-"), "nama file zip: {cdisp}");
        assert!(cdisp.contains(".zip"), "ekstensi: {cdisp}");
        (status, cdisp, bytes.to_vec())
    }

    // 401 tanpa sesi.
    let (st, _) = post_json(
        &app,
        "/api/files/bulk-download",
        None,
        json!({ "ids": ["za"] }),
    )
    .await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    // 400 kosong.
    let (st, v) = post_json(&app, "/api/files/bulk-download", Some(&t1), json!({})).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert_eq!(v["error"], "No items provided");

    // 404 tanpa akses sama sekali (file orang lain).
    let (st, msg, _) = zip_post(&app, &t1, json!({ "ids": ["zx"] })).await;
    assert_eq!(st, StatusCode::NOT_FOUND, "{msg}");
    assert!(msg.contains("No accessible items"), "{msg}");

    // 404 akses ada tapi tak ada yang bisa diunduh (file trashed).
    let (st, msg, _) = zip_post(&app, &t1, json!({ "ids": ["zt"] })).await;
    assert_eq!(st, StatusCode::NOT_FOUND, "{msg}");
    assert!(msg.contains("No downloadable files"), "{msg}");

    // Sukses: file root + folder → entry "doc.txt" & "Docs/laporan.txt".
    let (st, _disp, bytes) = zip_post(&app, &t1, json!({ "ids": ["za", "zf"] })).await;
    assert_eq!(st, StatusCode::OK);
    let cursor = std::io::Cursor::new(bytes);
    let mut zip = zip::ZipArchive::new(cursor).expect("zip valid");
    let names: Vec<String> = zip.file_names().map(|s| s.unwrap().to_string()).collect();
    assert!(names.contains(&"doc.txt".to_string()), "entries: {names:?}");
    assert!(
        names.contains(&"Docs/laporan.txt".to_string()),
        "path folder berantai: {names:?}"
    );
    let mut s = String::new();
    zip.by_name("doc.txt")
        .unwrap()
        .read_to_string(&mut s)
        .unwrap();
    assert_eq!(s, "ISI-DOKUMEN");
    let mut s2 = String::new();
    zip.by_name("Docs/laporan.txt")
        .unwrap()
        .read_to_string(&mut s2)
        .unwrap();
    assert_eq!(s2, "ISI-LAPORAN");

    // Hanya file (folder tak ikut) → nama saja.
    let (st, _disp, bytes) = zip_post(&app, &t1, json!({ "ids": ["za"] })).await;
    assert_eq!(st, StatusCode::OK);
    let zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let names: Vec<String> = zip.file_names().map(|s| s.unwrap().to_string()).collect();
    assert_eq!(names, vec!["doc.txt".to_string()]);
}
