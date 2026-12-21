#![cfg(not(feature = "postgres"))]
//! Integration test `GET /api/folders/{folderId}/download` — mirror
//! `app/api/folders/[folderId]/download/route.ts` (zip streaming level 9).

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

async fn login(app: &axum::Router, email: &str, password: &str) -> String {
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/login")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_vec(
                        &serde_json::json!({ "email": email, "password": password }),
                    )
                    .unwrap(),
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

async fn get_raw(
    app: &axum::Router,
    uri: &str,
    cookie: Option<&str>,
) -> (StatusCode, Vec<u8>, String, String) {
    let mut rb = Request::builder().uri(uri);
    if let Some(c) = cookie {
        rb = rb.header(header::COOKIE, c);
    }
    let res = app
        .clone()
        .oneshot(rb.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let ctype = res
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let cdisp = res
        .headers()
        .get(header::CONTENT_DISPOSITION)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let bytes = to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap()
        .to_vec();
    (status, bytes, ctype, cdisp)
}

/// Daftar (nama, isi) entri zip dari byte arsip.
fn zip_entries(bytes: &[u8]) -> Vec<(String, String)> {
    let cursor = std::io::Cursor::new(bytes);
    let mut archive = zip::ZipArchive::new(cursor).expect("zip valid");
    let mut out = Vec::new();
    for i in 0..archive.len() {
        let mut f = archive.by_index(i).unwrap();
        let name = f.name().unwrap().to_string();
        let mut s = String::new();
        f.read_to_string(&mut s).unwrap();
        out.push((name, s));
    }
    out
}

#[tokio::test]
async fn folder_download_flow() {
    let id = std::process::id();
    let db_path = std::env::temp_dir().join(format!("ravaa-drive-test-fdl-{id}.db"));
    let upload_dir = std::env::temp_dir().join(format!("ravaa-test-fdl-{id}"));
    let _ = std::fs::remove_file(&db_path);
    let _ = std::fs::remove_dir_all(&upload_dir);
    let pool = db::connect(&db_path).await.expect("buka db");

    let hash = bcrypt::hash("secret123", 12).unwrap();
    for (uid, email) in [
        ("owner-1", "owner@ravaa.local"),
        ("view-1", "view@ravaa.local"),
        ("stranger-1", "stranger@ravaa.local"),
    ] {
        sqlx::query(
            "INSERT INTO User (id, email, password, fullName, role, storageLimit, storageUsed, isActive, createdAt, updatedAt) \
             VALUES (?, ?, ?, ?, 'user', 5368709120, 0, 1, ?, ?)",
        )
        .bind(uid)
        .bind(email)
        .bind(&hash)
        .bind(uid)
        .bind(db::prisma_now())
        .bind(db::prisma_now())
        .execute(&pool)
        .await
        .unwrap();
    }

    // Tree: Docs (root) → sub; files: docs.txt, sub/note.txt, trashed.txt,
    // gone.txt (baris ada, byte hilang dari disk).
    sqlx::query(
        "INSERT INTO Folder (id, name, parentId, ownerId, isTrashed, createdAt, updatedAt) \
         VALUES ('docs', 'Laporan 2024', NULL, 'owner-1', 0, ?, ?)",
    )
    .bind(db::prisma_now())
    .bind(db::prisma_now())
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO Folder (id, name, parentId, ownerId, isTrashed, createdAt, updatedAt) \
         VALUES ('sub', 'Arsip', 'docs', 'owner-1', 0, ?, ?)",
    )
    .bind(db::prisma_now())
    .bind(db::prisma_now())
    .execute(&pool)
    .await
    .unwrap();
    for (fid, name, folder, trashed) in [
        ("f1", "ringkasan.txt", "docs", false),
        ("f2", "catatan.txt", "sub", false),
        ("f3", "buang.txt", "docs", true),
        ("f4", "gone.txt", "docs", false),
    ] {
        sqlx::query(
            "INSERT INTO File (id, name, folderId, ownerId, filePath, mimeType, fileSize, isStarred, isTrashed, createdAt, updatedAt) \
             VALUES (?, ?, ?, 'owner-1', ?, 'text/plain', 4, 0, ?, ?, ?)",
        )
        .bind(fid)
        .bind(name)
        .bind(folder)
        .bind(format!("u1/{fid}.txt"))
        .bind(trashed)
        .bind(db::prisma_now())
        .bind(db::prisma_now())
        .execute(&pool)
        .await
        .unwrap();
    }
    std::fs::create_dir_all(upload_dir.join("u1")).unwrap();
    std::fs::write(upload_dir.join("u1/f1.txt"), b"AAAA").unwrap();
    std::fs::write(upload_dir.join("u1/f2.txt"), b"BBBB").unwrap();
    std::fs::write(upload_dir.join("u1/f3.txt"), b"CCCC").unwrap();
    // f4 sengaja TIDAK ditulis — byte hilang dari disk.

    // Share view-only ke Docs (download tetap boleh — izin apa pun).
    sqlx::query(
        "INSERT INTO Share (id, shareableType, shareableId, sharedById, visibility, permission, shareToken, updatedAt) \
         VALUES ('sh-1', 'folder', 'docs', 'owner-1', 'LINK', 'view', 'tok-view', ?)",
    )
    .bind(db::prisma_now())
    .execute(&pool)
    .await
    .unwrap();
    // Folder trashed.
    sqlx::query(
        "INSERT INTO Folder (id, name, parentId, ownerId, isTrashed, createdAt, updatedAt) \
         VALUES ('gone-folder', 'Buang', NULL, 'owner-1', 1, ?, ?)",
    )
    .bind(db::prisma_now())
    .bind(db::prisma_now())
    .execute(&pool)
    .await
    .unwrap();

    let state = AppState::new(
        Arc::new(test_config(db_path.clone(), upload_dir.clone())),
        pool.clone(),
    );
    let app = build_app(state);
    let t_owner = login(&app, "owner@ravaa.local", "secret123").await;
    let t_stranger = login(&app, "stranger@ravaa.local", "secret123").await;

    // ── 1. Tanpa sesi → 401 ─────────────────────────────────────────────
    let (st, _, _, _) = get_raw(&app, "/api/folders/docs/download", None).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    // ── 2. Folder tak ada / trashed → 404 ───────────────────────────────
    let (st, bytes, _, _) = get_raw(
        &app,
        "/api/folders/no-such/download",
        Some(&format!("token={t_owner}")),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let v: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(v["error"], "Folder not found");
    let (st, _, _, _) = get_raw(
        &app,
        "/api/folders/gone-folder/download",
        Some(&format!("token={t_owner}")),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);

    // ── 3. Orang lain tanpa share → 403 "Access denied" ─────────────────
    let (st, bytes, _, _) = get_raw(
        &app,
        "/api/folders/docs/download",
        Some(&format!("token={t_stranger}")),
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    let v: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(v["error"], "Access denied");

    // ── 4. Sukses — zip valid, entri sesuai tree, trashed & hilang absen ─
    let (st, bytes, ctype, cdisp) = get_raw(
        &app,
        "/api/folders/docs/download",
        Some(&format!("token={t_owner}")),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(ctype, "application/zip");
    // Nama asli (non-ASCII diizinkan utk ascii-nya? "Laporan 2024" printable)
    assert_eq!(
        cdisp,
        "attachment; filename=\"Laporan 2024.zip\"; filename*=UTF-8''Laporan%202024.zip"
    );
    let entries = zip_entries(&bytes);
    let names: Vec<&str> = entries.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names.len(), 2, "trashed + file hilang tak ikut: {names:?}");
    assert!(names.contains(&"Laporan 2024/ringkasan.txt"), "{names:?}");
    assert!(
        names.contains(&"Laporan 2024/Arsip/catatan.txt"),
        "{names:?}"
    );
    let content = entries
        .iter()
        .find(|(n, _)| n.ends_with("ringkasan.txt"))
        .map(|(_, c)| c.clone())
        .unwrap();
    assert_eq!(content, "AAAA");
    let sub_content = entries
        .iter()
        .find(|(n, _)| n.ends_with("catatan.txt"))
        .map(|(_, c)| c.clone())
        .unwrap();
    assert_eq!(sub_content, "BBBB");

    // ── 5. Share view-only tetap boleh unduh (izin apa pun) ─────────────
    let (st, bytes, _, _) = get_raw(&app, "/api/folders/docs/download", None).await;
    // tanpa sesi → 401 (token share TIDAK diterima route ini — sesi saja)
    assert_eq!(st, StatusCode::UNAUTHORIZED);
    let _ = bytes;

    let _ = std::fs::remove_file(&db_path);
    let _ = std::fs::remove_dir_all(&upload_dir);
}
