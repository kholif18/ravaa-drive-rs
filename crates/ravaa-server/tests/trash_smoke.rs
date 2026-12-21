#![cfg(not(feature = "postgres"))]
//! Integration test rute trash: `GET|PATCH|DELETE /api/files/trash` —
//! daftar (termasuk pohon folder trashed + purge retensi 30 hari),
//! restore (termasuk leluhur folder yang ikut ter-restore), hapus
//! permanen (baris + byte), kosongkan sampah, id asing dibuang
//! diam-diam, dan error validasi. Sebelumnya 0% ter-cover.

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

#[allow(clippy::too_many_arguments)]
async fn insert_file(
    pool: &sqlx::SqlitePool,
    upload_dir: &std::path::Path,
    id: &str,
    name: &str,
    folder: Option<&str>,
    owner: &str,
    rel: &str,
    trashed: bool,
    updated_at: &str,
) {
    let full = upload_dir.join(rel);
    if let Some(parent) = full.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(&full, b"isi").unwrap();
    sqlx::query(
        "INSERT INTO File (id, name, folderId, ownerId, filePath, storageLocation, mimeType, fileSize, isTrashed, createdAt, updatedAt) \
         VALUES (?, ?, ?, ?, ?, NULL, 'application/octet-stream', 3, ?, ?, ?)",
    )
    .bind(id)
    .bind(name)
    .bind(folder)
    .bind(owner)
    .bind(rel)
    .bind(trashed)
    .bind(updated_at)
    .bind(updated_at)
    .execute(pool)
    .await
    .expect("insert file");
}

async fn row_exists(pool: &sqlx::SqlitePool, table: &str, id: &str) -> bool {
    assert!(table == "File" || table == "Folder");
    let sql = format!("SELECT COUNT(*) AS c FROM {table} WHERE id = ?");
    let row = sqlx::query(&sql).bind(id).fetch_one(pool).await.unwrap();
    row.get::<i64, _>("c") > 0
}

async fn trashed_flag(pool: &sqlx::SqlitePool, table: &str, id: &str) -> bool {
    assert!(table == "File" || table == "Folder");
    let sql = format!("SELECT isTrashed FROM {table} WHERE id = ?");
    sqlx::query(&sql)
        .bind(id)
        .fetch_one(pool)
        .await
        .unwrap()
        .get::<bool, _>("isTrashed")
}

fn ids_at(v: &Value, pointer: &str) -> Vec<String> {
    v.pointer(pointer)
        .and_then(|a| a.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|f| f["id"].as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default()
}

#[tokio::test]
async fn trash_flow() {
    let id = std::process::id();
    let db_path = std::env::temp_dir().join(format!("ravaa-drive-test-trash-{id}.db"));
    let upload_dir = std::env::temp_dir().join(format!("ravaa-test-trash-uploads-{id}"));
    for suf in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{suf}", db_path.display()));
    }
    let _ = std::fs::remove_dir_all(&upload_dir);
    std::fs::create_dir_all(&upload_dir).unwrap();
    let pool = db::connect(&db_path).await.expect("buka db");

    insert_user(&pool, "u1", "satu@ravaa.local").await;
    insert_user(&pool, "u2", "dua@ravaa.local").await;

    let now = db::prisma_now();
    let old = (chrono::Utc::now() - chrono::Duration::days(40))
        .format("%Y-%m-%dT%H:%M:%S%.3f+00:00")
        .to_string();

    // FA (trashed) → FB (anak, tidak trashed sendiri); file di keduanya.
    insert_folder(&pool, "FA", "A", None, "u1", true).await;
    insert_folder(&pool, "FB", "B", Some("FA"), "u1", false).await;
    insert_file(
        &pool,
        &upload_dir,
        "fA1",
        "a1.txt",
        Some("FA"),
        "u1",
        "FA/a1.bin",
        false,
        &now,
    )
    .await;
    insert_file(
        &pool,
        &upload_dir,
        "fB1",
        "b1.txt",
        Some("FB"),
        "u1",
        "FA/FB/b1.bin",
        false,
        &now,
    )
    .await;
    insert_file(
        &pool,
        &upload_dir,
        "fRoot",
        "root.txt",
        None,
        "u1",
        "root.bin",
        true,
        &now,
    )
    .await;
    insert_file(
        &pool,
        &upload_dir,
        "fOld",
        "old.txt",
        None,
        "u1",
        "old.bin",
        true,
        &old,
    )
    .await;
    insert_file(
        &pool,
        &upload_dir,
        "fOther",
        "other.txt",
        None,
        "u2",
        "other.bin",
        true,
        &now,
    )
    .await;

    let app = build_app(AppState::new(
        Arc::new(test_config(db_path.clone(), upload_dir.clone())),
        pool.clone(),
    ));
    let t1 = login(&app, "satu@ravaa.local", "secret123").await;

    // ── GET trash: purge retensi + daftar pohon ────────────────────────
    let (st, v) = send_json(
        &app,
        "GET",
        "/api/files/trash",
        Some(&t1),
        serde_json::json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "list trash: {v}");
    // Retensi 30 hari: fOld (40 hari) ter-purge oleh list itu sendiri.
    assert!(
        !row_exists(&pool, "File", "fOld").await,
        "fOld harus ter-purge retensi"
    );
    assert!(
        !upload_dir.join("old.bin").exists(),
        "byte fOld ikut hilang"
    );

    let folder_ids = ids_at(&v, "/data/folders");
    assert_eq!(folder_ids, vec!["FA".to_string()], "folders trash: {v}");
    let mut file_ids = ids_at(&v, "/data/files");
    file_ids.sort();
    assert_eq!(
        file_ids,
        vec!["fA1".to_string(), "fB1".to_string(), "fRoot".to_string()],
        "files trash (pohon FA + root): {v}"
    );

    // ── Restore file dalam: leluhur trashed ikut ter-restore ───────────
    let (st, v) = send_json(
        &app,
        "PATCH",
        "/api/files/trash",
        Some(&t1),
        serde_json::json!({ "ids": ["fB1"], "action": "restore" }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "restore fB1: {v}");
    assert_eq!(v["message"], "Items restored");
    assert!(
        !trashed_flag(&pool, "Folder", "FA").await,
        "FA ikut ter-restore"
    );

    // ── Restore campuran: id asing/orang lain dibuang diam-diam ────────
    let (st, v) = send_json(
        &app,
        "PATCH",
        "/api/files/trash",
        Some(&t1),
        serde_json::json!({ "ids": ["fRoot", "tidak-ada", "fOther"], "action": "restore" }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "restore campuran: {v}");
    assert!(
        !trashed_flag(&pool, "File", "fRoot").await,
        "fRoot ter-restore"
    );
    assert!(
        trashed_flag(&pool, "File", "fOther").await,
        "milik u2 tak tersentuh"
    );

    // ── Validasi ────────────────────────────────────────────────────────
    let (st, v) = send_json(
        &app,
        "PATCH",
        "/api/files/trash",
        Some(&t1),
        serde_json::json!({ "ids": [], "action": "restore" }),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert_eq!(v["error"], "No items specified");

    let (st, v) = send_json(
        &app,
        "PATCH",
        "/api/files/trash",
        Some(&t1),
        serde_json::json!({ "ids": ["fRoot"], "action": "bogus" }),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert_eq!(v["error"], "Invalid action");

    let (st, _) = send_json(
        &app,
        "PATCH",
        "/api/files/trash",
        Some(&t1),
        serde_json::json!({ "ids": ["fRoot"] }),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "tanpa action → Invalid action");

    // ── Hapus permanen: file + pohon folder (baris & byte) ─────────────
    sqlx::query("UPDATE File SET isTrashed = 1 WHERE id = 'fRoot'")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE Folder SET isTrashed = 1 WHERE id = 'FA'")
        .execute(&pool)
        .await
        .unwrap();
    let (st, v) = send_json(
        &app,
        "PATCH",
        "/api/files/trash",
        Some(&t1),
        serde_json::json!({ "ids": ["fRoot", "FA"], "action": "delete" }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "delete permanen: {v}");
    assert_eq!(v["message"], "Items permanently deleted");
    for (table, rid) in [
        ("File", "fRoot"),
        ("File", "fA1"),
        ("File", "fB1"),
        ("Folder", "FA"),
        ("Folder", "FB"),
    ] {
        assert!(
            !row_exists(&pool, table, rid).await,
            "{table} {rid} harus hilang"
        );
    }
    assert!(!upload_dir.join("root.bin").exists(), "byte fRoot hilang");
    assert!(!upload_dir.join("FA/a1.bin").exists(), "byte fA1 hilang");
    assert!(row_exists(&pool, "File", "fOther").await, "milik u2 utuh");

    // ── Kosongkan sampah (DELETE) ───────────────────────────────────────
    insert_file(
        &pool,
        &upload_dir,
        "fEmpty",
        "empty.txt",
        None,
        "u1",
        "empty.bin",
        true,
        &now,
    )
    .await;
    insert_folder(&pool, "FE", "E", None, "u1", true).await;
    insert_file(
        &pool,
        &upload_dir,
        "fE1",
        "e1.txt",
        Some("FE"),
        "u1",
        "FE/e1.bin",
        false,
        &now,
    )
    .await;

    let (st, v) = send_json(
        &app,
        "DELETE",
        "/api/files/trash",
        Some(&t1),
        serde_json::json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "empty trash: {v}");
    assert_eq!(v["message"], "Trash emptied");
    assert!(!row_exists(&pool, "File", "fEmpty").await);
    assert!(!row_exists(&pool, "Folder", "FE").await);
    assert!(!row_exists(&pool, "File", "fE1").await);
    assert!(!upload_dir.join("empty.bin").exists());
    assert!(!upload_dir.join("FE/e1.bin").exists());
    assert!(
        row_exists(&pool, "File", "fOther").await,
        "trash u2 tak ikut kosong"
    );

    // ── Tanpa sesi → 401 ────────────────────────────────────────────────
    let (st, _) = send_json(&app, "GET", "/api/files/trash", None, serde_json::json!({})).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
    let (st, _) = send_json(
        &app,
        "PATCH",
        "/api/files/trash",
        None,
        serde_json::json!({ "ids": ["fOther"], "action": "restore" }),
    )
    .await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    let _ = std::fs::remove_dir_all(&upload_dir);
    let _ = std::fs::remove_file(&db_path);
}
