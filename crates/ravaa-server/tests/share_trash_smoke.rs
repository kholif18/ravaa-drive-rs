#![cfg(not(feature = "postgres"))]
//! Integration test perbaikan bug versi lama: **file/folder yang di-trash
//! tak boleh terlihat/diakses lewat share link**.
//!
//! Skenario temuan: share folder (can edit) → owner menghapus file (masuk
//! trash) → pemegang link masih bisa melihatnya. Titik yang diuji:
//! - `GET /api/shared/{token}` — daftar `files`/`children` terfilter;
//! - `?file=` (preview) & `?folder=` (navigasi) → 404;
//! - `raw`/`thumb` via `?token=` → ditolak;
//! - akses SESI penerima share → ditolak;
//! - share file langsung yang di-trash → 404;
//! - pemilik tetap bisa (trash milik sendiri);
//! - restore → akses penuh kembali (pembuktian negatif).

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

async fn get_raw(app: &axum::Router, uri: &str, cookie: Option<&str>) -> (StatusCode, Vec<u8>) {
    let mut req = Request::builder().uri(uri);
    if let Some(t) = cookie {
        req = req.header(header::COOKIE, format!("token={t}"));
    }
    let res = app
        .clone()
        .oneshot(req.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let bytes = to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap()
        .to_vec();
    (status, bytes)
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
) {
    sqlx::query(
        "INSERT INTO Folder (id, name, parentId, ownerId, isTrashed, createdAt, updatedAt) \
         VALUES (?, ?, ?, ?, 0, ?, ?)",
    )
    .bind(id)
    .bind(name)
    .bind(parent)
    .bind(owner)
    .bind(db::prisma_now())
    .bind(db::prisma_now())
    .execute(pool)
    .await
    .expect("insert folder");
}

async fn insert_file(
    pool: &sqlx::SqlitePool,
    id: &str,
    name: &str,
    folder: &str,
    owner: &str,
    rel: &str,
) {
    sqlx::query(
        "INSERT INTO File (id, name, folderId, ownerId, filePath, storageLocation, mimeType, fileSize, isTrashed, createdAt, updatedAt) \
         VALUES (?, ?, ?, ?, ?, NULL, 'application/octet-stream', 4, 0, ?, ?)",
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

async fn set_trashed(pool: &sqlx::SqlitePool, table: &str, id: &str, trashed: bool) {
    // table: "File" | "Folder" — dipilih dari konstanta internal test saja.
    assert!(table == "File" || table == "Folder");
    let sql = format!("UPDATE {table} SET isTrashed = ? WHERE id = ?");
    sqlx::query(&sql)
        .bind(trashed)
        .bind(id)
        .execute(pool)
        .await
        .expect("set trashed");
}

/// Kembalikan daftar id di `data.share.folder.files` / `.children`.
fn ids(v: &Value, key: &str) -> Vec<String> {
    v["data"]["share"]["folder"][key]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|f| f["id"].as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default()
}

#[tokio::test]
async fn share_trash_flow() {
    let pid = std::process::id();
    let db_path = std::env::temp_dir().join(format!("ravaa-drive-test-sharetrash-{pid}.db"));
    let upload_root = std::env::temp_dir().join(format!("ravaa-sharetrash-uploads-{pid}"));
    let _ = std::fs::remove_file(&db_path);
    let _ = std::fs::remove_dir_all(&upload_root);
    std::fs::create_dir_all(upload_root.join("uploads/st-owner")).unwrap();

    let pool = db::connect(&db_path).await.expect("buka db");
    insert_user(&pool, "st-owner", "st-owner@ravaa.local").await;
    insert_user(&pool, "st-recv", "st-recv@ravaa.local").await;

    insert_folder(&pool, "f-root", "Folder Dibagikan", None, "st-owner").await;
    insert_folder(&pool, "f-sub", "Sub", Some("f-root"), "st-owner").await;
    insert_file(
        &pool,
        "a-file",
        "a.bin",
        "f-sub",
        "st-owner",
        "st-owner/a.bin",
    )
    .await;
    insert_file(
        &pool,
        "d-file",
        "d.bin",
        "f-sub",
        "st-owner",
        "st-owner/d.bin",
    )
    .await;
    insert_file(
        &pool,
        "b-file",
        "b.bin",
        "f-root",
        "st-owner",
        "st-owner/b.bin",
    )
    .await;
    insert_file(
        &pool,
        "c-file",
        "c.bin",
        "f-root",
        "st-owner",
        "st-owner/c.bin",
    )
    .await;
    for name in ["a.bin", "b.bin", "c.bin", "d.bin"] {
        std::fs::write(upload_root.join("uploads/st-owner").join(name), b"data").unwrap();
    }

    let now = db::prisma_now();
    // Share folder LINK (view) + share file langsung + share sesi penerima.
    for (sid, typ, sid_id, token, vis, with) in [
        (
            "sh-root",
            "folder",
            "f-root",
            Some("tok-root"),
            "LINK",
            None,
        ),
        ("sh-file", "file", "c-file", Some("tok-file"), "LINK", None),
        (
            "sh-sesi",
            "folder",
            "f-root",
            None,
            "EMAIL",
            Some("st-recv"),
        ),
    ] {
        sqlx::query(
            "INSERT INTO Share (id, shareableType, shareableId, sharedById, sharedWithId, visibility, permission, shareToken, updatedAt) \
             VALUES (?, ?, ?, 'st-owner', ?, ?, 'view', ?, ?)",
        )
        .bind(sid)
        .bind(typ)
        .bind(sid_id)
        .bind(with)
        .bind(vis)
        .bind(token)
        .bind(&now)
        .execute(&pool)
        .await
        .expect("insert share");
    }

    let app = build_app(AppState::new(
        Arc::new(test_config(db_path.clone(), upload_root.join("uploads"))),
        pool.clone(),
    ));
    let t_owner = login(&app, "st-owner@ravaa.local", "secret123").await;
    let t_recv = login(&app, "st-recv@ravaa.local", "secret123").await;

    // ── baseline: semua tampil sebelum ada yang di-trash ───────────────
    let (st, b) = get_raw(&app, "/api/shared/tok-root", None).await;
    assert_eq!(st, StatusCode::OK, "resolve baseline");
    let v: Value = serde_json::from_slice(&b).unwrap();
    assert!(ids(&v, "files").contains(&"b-file".into()), "b terlihat");
    assert!(
        ids(&v, "children").contains(&"f-sub".into()),
        "sub terlihat"
    );
    let (st, b) = get_raw(&app, "/api/shared/tok-root?folder=f-sub", None).await;
    assert_eq!(st, StatusCode::OK, "navigasi sub baseline");
    let v: Value = serde_json::from_slice(&b).unwrap();
    let sub_files = ids(&v, "files");
    assert!(
        sub_files.contains(&"a-file".into()) && sub_files.contains(&"d-file".into()),
        "a & d terlihat di sub: {sub_files:?}"
    );
    let (st, _) = get_raw(&app, "/api/shared/tok-root?file=a-file", None).await;
    assert_eq!(st, StatusCode::OK, "preview baseline");

    // ── 1. owner hapus FILE a (trash) ───────────────────────────────────
    set_trashed(&pool, "File", "a-file", true).await;

    // daftar sub-folder: a hilang, d tetap
    let (st, b) = get_raw(&app, "/api/shared/tok-root?folder=f-sub", None).await;
    assert_eq!(st, StatusCode::OK);
    let v: Value = serde_json::from_slice(&b).unwrap();
    let sub_files = ids(&v, "files");
    assert!(
        !sub_files.contains(&"a-file".into()),
        "file trash tak boleh tampil: {sub_files:?}"
    );
    assert!(
        sub_files.contains(&"d-file".into()),
        "file normal tetap tampil"
    );
    // preview ?file= → 404
    let (st, b) = get_raw(&app, "/api/shared/tok-root?file=a-file", None).await;
    assert_eq!(st, StatusCode::NOT_FOUND, "preview file trash");
    assert!(
        String::from_utf8_lossy(&b).contains("File not found"),
        "pesan 404"
    );
    // raw & thumb via token link → ditolak
    let (st, b) = get_raw(&app, "/api/files/a-file/raw?token=tok-root", None).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "raw via link ditolak");
    assert!(
        String::from_utf8_lossy(&b).contains("Access denied"),
        "pesan raw: {b:?}"
    );
    let (st, b) = get_raw(&app, "/api/files/a-file/thumb?token=tok-root", None).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "thumb via link ditolak");
    assert!(
        String::from_utf8_lossy(&b).contains("Access denied"),
        "pesan thumb: {b:?}"
    );
    // sesi penerima share (bukan link) → juga ditolak
    let (st, _) = get_raw(&app, "/api/files/a-file/raw", Some(&t_recv)).await;
    assert_eq!(
        st,
        StatusCode::FORBIDDEN,
        "sesi share ditolak utk file trash"
    );
    // PEMILIK tetap boleh (trash milik sendiri)
    let (st, _) = get_raw(&app, "/api/files/a-file/raw", Some(&t_owner)).await;
    assert_eq!(st, StatusCode::OK, "owner tetap akses");

    // restore → akses penuh kembali (pembuktian negatif)
    set_trashed(&pool, "File", "a-file", false).await;
    let (st, _) = get_raw(&app, "/api/shared/tok-root?file=a-file", None).await;
    assert_eq!(st, StatusCode::OK, "restore → preview kembali");
    let (st, _) = get_raw(&app, "/api/files/a-file/raw?token=tok-root", None).await;
    assert_eq!(st, StatusCode::OK, "restore → raw kembali");
    let (st, _) = get_raw(&app, "/api/files/a-file/raw", Some(&t_recv)).await;
    assert_eq!(st, StatusCode::OK, "restore → sesi kembali");

    // ── 2. share file langsung (c) di-trash → link mati total ──────────
    set_trashed(&pool, "File", "c-file", true).await;
    let (st, b) = get_raw(&app, "/api/shared/tok-file", None).await;
    assert_eq!(st, StatusCode::NOT_FOUND, "share file trash → 404");
    assert!(String::from_utf8_lossy(&b).contains("Share not found"));
    let (st, _) = get_raw(&app, "/api/files/c-file/raw?token=tok-file", None).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "raw share-file trash ditolak");
    set_trashed(&pool, "File", "c-file", false).await;
    let (st, _) = get_raw(&app, "/api/shared/tok-file", None).await;
    assert_eq!(st, StatusCode::OK, "restore → link hidup lagi");

    // ── 3. SUB-FOLDER di-trash: anak & isinya tersembunyi ──────────────
    set_trashed(&pool, "Folder", "f-sub", true).await;
    let (st, b) = get_raw(&app, "/api/shared/tok-root", None).await;
    assert_eq!(st, StatusCode::OK);
    let v: Value = serde_json::from_slice(&b).unwrap();
    assert!(
        !ids(&v, "children").contains(&"f-sub".into()),
        "sub trash tak tampil"
    );
    let (st, _) = get_raw(&app, "/api/shared/tok-root?file=a-file", None).await;
    assert_eq!(st, StatusCode::NOT_FOUND, "file dalam sub trash → 404");
    let (st, _) = get_raw(&app, "/api/files/a-file/raw?token=tok-root", None).await;
    assert_eq!(
        st,
        StatusCode::FORBIDDEN,
        "raw file dalam sub trash ditolak"
    );
    set_trashed(&pool, "Folder", "f-sub", false).await;
    let (st, _) = get_raw(&app, "/api/shared/tok-root?file=a-file", None).await;
    assert_eq!(st, StatusCode::OK, "restore sub → preview kembali");

    // ── 4. ROOT share di-trash → link 404 (navigasi juga) ──────────────
    set_trashed(&pool, "Folder", "f-root", true).await;
    let (st, b) = get_raw(&app, "/api/shared/tok-root", None).await;
    assert_eq!(st, StatusCode::NOT_FOUND, "root trash → 404");
    assert!(
        String::from_utf8_lossy(&b).contains("Folder not found"),
        "pesan 404 root"
    );
    let (st, _) = get_raw(&app, "/api/shared/tok-root?folder=f-sub", None).await;
    assert_eq!(st, StatusCode::NOT_FOUND, "?folder= dalam root trash → 404");
    let (st, _) = get_raw(&app, "/api/files/a-file/raw?token=tok-root", None).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "raw via link root trash ditolak");
    // sesi penerima juga ikut terkunci saat root trash
    let (st, _) = get_raw(&app, "/api/files/a-file/raw", Some(&t_recv)).await;
    assert_eq!(
        st,
        StatusCode::FORBIDDEN,
        "sesi ikut terkunci saat root trash"
    );
    set_trashed(&pool, "Folder", "f-root", false).await;
    let (st, _) = get_raw(&app, "/api/shared/tok-root", None).await;
    assert_eq!(st, StatusCode::OK, "restore root → link hidup lagi");

    let _ = std::fs::remove_dir_all(&upload_root);
    let _ = std::fs::remove_file(&db_path);
}
