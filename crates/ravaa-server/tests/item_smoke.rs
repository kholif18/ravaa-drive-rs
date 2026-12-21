#![cfg(not(feature = "postgres"))]
//! Integration test `GET|PATCH|DELETE /api/files/{fileId}` (item.rs) —
//! detail + hak akses (owner/share langsung view|edit), patch parsial
//! (rename/star/move/trash-toggle/body kosong), dan hapus permanen
//! khusus pemilik (respons `{success:true}` saja, byte+versi ikut).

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
use sqlx::Row;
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

async fn send_json(
    app: &axum::Router,
    method: &str,
    uri: &str,
    cookie: Option<&str>,
    body: Value,
) -> (StatusCode, Value) {
    let mut req = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(t) = cookie {
        req = req.header(header::COOKIE, format!("token={t}"));
    }
    let res = app
        .clone()
        .oneshot(req.body(json_body(body)).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let bytes = to_bytes(res.into_body(), usize::MAX).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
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

async fn insert_folder(pool: &sqlx::SqlitePool, id: &str, name: &str, owner: &str) {
    sqlx::query(
        "INSERT INTO Folder (id, name, parentId, ownerId, isTrashed, createdAt, updatedAt) \
         VALUES (?, ?, NULL, ?, 0, ?, ?)",
    )
    .bind(id)
    .bind(name)
    .bind(owner)
    .bind(db::prisma_now())
    .bind(db::prisma_now())
    .execute(pool)
    .await
    .expect("insert folder");
}

async fn insert_file(
    pool: &sqlx::SqlitePool,
    upload_dir: &std::path::Path,
    id: &str,
    name: &str,
    folder: Option<&str>,
    owner: &str,
    rel: &str,
) {
    let full = upload_dir.join(rel);
    if let Some(parent) = full.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(&full, b"isi").unwrap();
    sqlx::query(
        "INSERT INTO File (id, name, folderId, ownerId, filePath, storageLocation, mimeType, fileSize, isTrashed, createdAt, updatedAt) \
         VALUES (?, ?, ?, ?, ?, NULL, 'text/plain', 3, 0, ?, ?)",
    )
    .bind(id)
    .bind(name)
    .bind(folder)
    .bind(owner)
    .bind(rel)
    .bind(db::prisma_now())
    .bind(db::prisma_now())
    .execute(pool)
    .await
    .expect("insert file");
}

async fn insert_share(
    pool: &sqlx::SqlitePool,
    id: &str,
    file_id: &str,
    shared_by: &str,
    shared_with: &str,
    permission: &str,
) {
    sqlx::query(
        "INSERT INTO Share (id, shareableType, shareableId, sharedById, sharedWithId, visibility, permission, shareToken, updatedAt) \
         VALUES (?, 'file', ?, ?, ?, 'RESTRICTED', ?, ?, ?)",
    )
    .bind(id)
    .bind(file_id)
    .bind(shared_by)
    .bind(shared_with)
    .bind(permission)
    .bind(format!("tok-{id}"))
    .bind(db::prisma_now())
    .execute(pool)
    .await
    .expect("insert share");
}

async fn file_flag(pool: &sqlx::SqlitePool, id: &str, col: &str) -> bool {
    assert!(col == "isStarred" || col == "isTrashed");
    let sql = format!("SELECT {col} FROM File WHERE id = ?");
    sqlx::query(&sql)
        .bind(id)
        .fetch_one(pool)
        .await
        .unwrap()
        .get::<bool, _>(col)
}

async fn file_folder(pool: &sqlx::SqlitePool, id: &str) -> Option<String> {
    sqlx::query("SELECT folderId FROM File WHERE id = ?")
        .bind(id)
        .fetch_one(pool)
        .await
        .unwrap()
        .get::<Option<String>, _>("folderId")
}

#[tokio::test]
async fn item_flow() {
    let id = std::process::id();
    let db_path = std::env::temp_dir().join(format!("ravaa-drive-test-item-{id}.db"));
    let upload_dir = std::env::temp_dir().join(format!("ravaa-test-item-uploads-{id}"));
    for suf in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{suf}", db_path.display()));
    }
    let _ = std::fs::remove_dir_all(&upload_dir);
    std::fs::create_dir_all(&upload_dir).unwrap();
    let pool = db::connect(&db_path).await.expect("buka db");

    insert_user(&pool, "u1", "satu@ravaa.local").await;
    insert_user(&pool, "u2", "dua@ravaa.local").await;
    insert_user(&pool, "u3", "tiga@ravaa.local").await;
    insert_folder(&pool, "FA", "A", "u1").await;
    insert_folder(&pool, "FB", "B", "u1").await;
    insert_file(
        &pool,
        &upload_dir,
        "f1",
        "satu.txt",
        Some("FA"),
        "u1",
        "FA/satu.bin",
    )
    .await;
    insert_file(&pool, &upload_dir, "f2", "dua.txt", None, "u1", "dua.bin").await;
    insert_file(
        &pool,
        &upload_dir,
        "fOther",
        "milik.txt",
        None,
        "u2",
        "milik.bin",
    )
    .await;
    // f1 di-share view ke u2; f2 di-share edit ke u3.
    insert_share(&pool, "sh1", "f1", "u1", "u2", "view").await;
    insert_share(&pool, "sh2", "f2", "u1", "u3", "edit").await;
    // Versi f1 (ikut terhapus saat DELETE permanen).
    std::fs::write(upload_dir.join("FA/satu-v1.bin"), b"v1").unwrap();
    sqlx::query(
        "INSERT INTO FileVersion (id, fileId, filePath, storageLocation, fileSize, mimeType, createdAt) \
         VALUES ('ver1', 'f1', 'FA/satu-v1.bin', NULL, 2, 'text/plain', ?)",
    )
    .bind(db::prisma_now())
    .execute(&pool)
    .await
    .expect("insert version");

    let app = build_app(AppState::new(
        Arc::new(test_config(db_path.clone(), upload_dir.clone())),
        pool.clone(),
    ));
    let t1 = login(&app, "satu@ravaa.local", "secret123").await;
    let t2 = login(&app, "dua@ravaa.local", "secret123").await;
    let t3 = login(&app, "tiga@ravaa.local", "secret123").await;

    // ── GET detail ──────────────────────────────────────────────────────
    let (st, v) = send_json(
        &app,
        "GET",
        "/api/files/f1",
        Some(&t1),
        serde_json::json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "get owner: {v}");
    assert_eq!(v["data"]["file"]["id"], "f1");
    assert_eq!(v["data"]["canEdit"], true);

    let (st, v) = send_json(
        &app,
        "GET",
        "/api/files/f1",
        Some(&t2),
        serde_json::json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "get share view: {v}");
    assert_eq!(v["data"]["canEdit"], false, "share view tak bisa edit");

    let (st, v) = send_json(
        &app,
        "GET",
        "/api/files/f2",
        Some(&t2),
        serde_json::json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN, "get tanpa akses: {v}");
    assert_eq!(v["error"], "Access denied");

    let (st, v) = send_json(
        &app,
        "GET",
        "/api/files/tidak-ada",
        Some(&t1),
        serde_json::json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    assert_eq!(v["error"], "File not found");

    // ── PATCH: rename + star + move + trash toggle ──────────────────────
    let (st, v) = send_json(
        &app,
        "PATCH",
        "/api/files/f1",
        Some(&t1),
        serde_json::json!({ "name": "baru.txt" }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "rename: {v}");
    assert_eq!(v["data"]["file"]["name"], "baru.txt");

    let (st, _) = send_json(
        &app,
        "PATCH",
        "/api/files/f1",
        Some(&t1),
        serde_json::json!({ "isStarred": true }),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert!(file_flag(&pool, "f1", "isStarred").await);

    let (st, _) = send_json(
        &app,
        "PATCH",
        "/api/files/f1",
        Some(&t1),
        serde_json::json!({ "folderId": "FB" }),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(file_folder(&pool, "f1").await.as_deref(), Some("FB"));

    // Quirk serde Option<Option<>>: JSON null terbaca sebagai "field
    // absen" (no-op) — yang memindah ke root adalah string kosong.
    let (st, _) = send_json(
        &app,
        "PATCH",
        "/api/files/f1",
        Some(&t1),
        serde_json::json!({ "folderId": null }),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(
        file_folder(&pool, "f1").await.as_deref(),
        Some("FB"),
        "folderId null = no-op"
    );

    let (st, _) = send_json(
        &app,
        "PATCH",
        "/api/files/f1",
        Some(&t1),
        serde_json::json!({ "folderId": "" }),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(
        file_folder(&pool, "f1").await,
        None,
        "folderId kosong → root"
    );

    let (st, _) = send_json(
        &app,
        "PATCH",
        "/api/files/f1",
        Some(&t1),
        serde_json::json!({ "isTrashed": true }),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert!(file_flag(&pool, "f1", "isTrashed").await);

    let (st, _) = send_json(
        &app,
        "PATCH",
        "/api/files/f1",
        Some(&t1),
        serde_json::json!({ "isTrashed": false }),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert!(!file_flag(&pool, "f1", "isTrashed").await);

    // Body kosong → 200 tanpa perubahan
    let (st, v) = send_json(
        &app,
        "PATCH",
        "/api/files/f1",
        Some(&t1),
        serde_json::json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "patch kosong: {v}");
    assert_eq!(v["data"]["file"]["name"], "baru.txt");

    // ── PATCH izin ──────────────────────────────────────────────────────
    let (st, _) = send_json(
        &app,
        "PATCH",
        "/api/files/f1",
        Some(&t2),
        serde_json::json!({ "name": "jahat.txt" }),
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN, "share view tak bisa patch");

    let (st, v) = send_json(
        &app,
        "PATCH",
        "/api/files/f2",
        Some(&t3),
        serde_json::json!({ "name": "edit-oleh-tiga.txt" }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "share edit boleh patch: {v}");
    assert_eq!(v["data"]["file"]["name"], "edit-oleh-tiga.txt");

    let (st, _) = send_json(
        &app,
        "PATCH",
        "/api/files/fOther",
        Some(&t1),
        serde_json::json!({ "name": "x.txt" }),
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN, "patch milik orang lain");

    let (st, _) = send_json(
        &app,
        "PATCH",
        "/api/files/tidak-ada",
        Some(&t1),
        serde_json::json!({ "name": "x.txt" }),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);

    // ── DELETE permanen (khusus pemilik) ────────────────────────────────
    let (st, _) = send_json(
        &app,
        "DELETE",
        "/api/files/f1",
        Some(&t2),
        serde_json::json!({}),
    )
    .await;
    assert_eq!(
        st,
        StatusCode::FORBIDDEN,
        "delete oleh non-pemilik (share view)"
    );

    let (st, _) = send_json(
        &app,
        "DELETE",
        "/api/files/f2",
        Some(&t3),
        serde_json::json!({}),
    )
    .await;
    assert_eq!(
        st,
        StatusCode::FORBIDDEN,
        "delete oleh share edit pun ditolak"
    );

    let (st, v) = send_json(
        &app,
        "DELETE",
        "/api/files/tidak-ada",
        Some(&t1),
        serde_json::json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    assert_eq!(v["error"], "File not found");

    let (st, v) = send_json(
        &app,
        "DELETE",
        "/api/files/f1",
        Some(&t1),
        serde_json::json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "delete owner: {v}");
    assert_eq!(v["success"], true);
    assert!(
        v.get("data").is_none(),
        "respons delete tanpa data (quirk lama)"
    );
    let cnt: i64 = sqlx::query("SELECT COUNT(*) AS c FROM File WHERE id = 'f1'")
        .fetch_one(&pool)
        .await
        .unwrap()
        .get("c");
    assert_eq!(cnt, 0, "baris f1 hilang");
    let cnt: i64 = sqlx::query("SELECT COUNT(*) AS c FROM FileVersion WHERE fileId = 'f1'")
        .fetch_one(&pool)
        .await
        .unwrap()
        .get("c");
    assert_eq!(cnt, 0, "versi cascade hilang");
    assert!(!upload_dir.join("FA/satu.bin").exists(), "byte f1 hilang");
    assert!(
        !upload_dir.join("FA/satu-v1.bin").exists(),
        "byte versi hilang"
    );

    // ── Tanpa sesi → 401 ────────────────────────────────────────────────
    for method in ["GET", "PATCH", "DELETE"] {
        let (st, _) = send_json(&app, method, "/api/files/f2", None, serde_json::json!({})).await;
        assert_eq!(st, StatusCode::UNAUTHORIZED, "{method} tanpa sesi");
    }

    let _ = std::fs::remove_dir_all(&upload_dir);
    let _ = std::fs::remove_file(&db_path);
}
