#![cfg(not(feature = "postgres"))]
//! Integration test `POST /api/files/upload-folder` — mirror
//! `app/api/files/upload-folder/route.ts` (batch folder drag-and-drop).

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

async fn body_json(res: axum::response::Response) -> serde_json::Value {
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

/// (nama field, opsional (filename, content-type), data)
type MultipartField<'a> = (&'a str, Option<(&'a str, &'a str)>, &'a [u8]);

fn multipart(fields: &[MultipartField<'_>], boundary: &str) -> Vec<u8> {
    let mut out = Vec::new();
    for (name, disp, data) in fields {
        out.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        match disp {
            Some((filename, ctype)) => out.extend_from_slice(
                format!(
                    "Content-Disposition: form-data; name=\"{name}\"; filename=\"{filename}\"\r\n\
                     Content-Type: {ctype}\r\n\r\n"
                )
                .as_bytes(),
            ),
            None => out.extend_from_slice(
                format!("Content-Disposition: form-data; name=\"{name}\"\r\n\r\n").as_bytes(),
            ),
        }
        out.extend_from_slice(data);
        out.extend_from_slice(b"\r\n");
    }
    out.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    out
}

async fn post_folder(
    app: &axum::Router,
    token: Option<&str>,
    boundary: &str,
    body: Vec<u8>,
) -> (StatusCode, serde_json::Value) {
    let mut rb = Request::builder()
        .method("POST")
        .uri("/api/files/upload-folder")
        .header(
            header::CONTENT_TYPE,
            format!("multipart/form-data; boundary={boundary}"),
        );
    if let Some(t) = token {
        rb = rb.header(header::COOKIE, format!("token={t}"));
    }
    let res = app
        .clone()
        .oneshot(rb.body(Body::from(body)).unwrap())
        .await
        .unwrap();
    let status = res.status();
    (status, body_json(res).await)
}

/// fields standar: files[] + paths[] (+ rootFolderId/mode opsional).
fn batch_fields<'a>(
    files: &'a [(&'a str, &'a str, &'a [u8])],
    paths: &[&'a str],
    root: Option<&'a str>,
    mode: Option<&'a str>,
) -> Vec<MultipartField<'a>> {
    let mut f: Vec<MultipartField<'a>> = Vec::new();
    for (i, (name, _, data)) in files.iter().enumerate() {
        f.push(("files", Some((name, "application/octet-stream")), *data));
        f.push(("paths", None, paths[i].as_bytes()));
    }
    if let Some(r) = root {
        f.push(("rootFolderId", None, r.as_bytes()));
    }
    if let Some(m) = mode {
        f.push(("mode", None, m.as_bytes()));
    }
    f
}

#[tokio::test]
async fn upload_folder_flow() {
    let id = std::process::id();
    let db_path = std::env::temp_dir().join(format!("ravaa-drive-test-upfolder-{id}.db"));
    let upload_dir = std::env::temp_dir().join(format!("ravaa-test-upfolder-{id}"));
    let _ = std::fs::remove_file(&db_path);
    let _ = std::fs::remove_dir_all(&upload_dir);
    let pool = db::connect(&db_path).await.expect("buka db");

    // ── Seed: owner (limit 100 byte), viewer (share view-only) ──────────
    let hash = bcrypt::hash("secret123", 12).unwrap();
    sqlx::query(
        "INSERT INTO User (id, email, password, fullName, role, storageLimit, storageUsed, isActive, createdAt, updatedAt) \
         VALUES ('owner-1', 'owner@ravaa.local', ?, 'owner-1', 'user', 100, 0, 1, ?, ?)",
    )
    .bind(&hash)
    .bind(db::prisma_now())
    .bind(db::prisma_now())
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO User (id, email, password, fullName, role, storageLimit, storageUsed, isActive, createdAt, updatedAt) \
         VALUES ('view-1', 'view@ravaa.local', ?, 'view-1', 'user', 100, 0, 1, ?, ?)",
    )
    .bind(&hash)
    .bind(db::prisma_now())
    .bind(db::prisma_now())
    .execute(&pool)
    .await
    .unwrap();

    // Root folder "Docs" milik owner + file existing di dalamnya.
    sqlx::query(
        "INSERT INTO Folder (id, name, parentId, ownerId, isTrashed, createdAt, updatedAt) \
         VALUES ('docs', 'Docs', NULL, 'owner-1', 0, ?, ?)",
    )
    .bind(db::prisma_now())
    .bind(db::prisma_now())
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO File (id, name, folderId, ownerId, filePath, mimeType, fileSize, isStarred, isTrashed, createdAt, updatedAt) \
         VALUES ('f-exist', 'laporan.txt', 'docs', 'owner-1', 'u1/docs/lama.txt', 'text/plain', 5, 0, 0, ?, ?)",
    )
    .bind(db::prisma_now())
    .bind(db::prisma_now())
    .execute(&pool)
    .await
    .unwrap();
    std::fs::create_dir_all(upload_dir.join("u1/docs")).unwrap();
    std::fs::write(upload_dir.join("u1/docs/lama.txt"), b"LAMA!").unwrap();

    // Share view-only + edit untuk folder Docs (link) + share per-user
    // view-1 (untuk jalur sesi).
    for (sid, tok, perm) in [
        ("sh-view", "tok-view", "view"),
        ("sh-edit", "tok-edit", "edit"),
    ] {
        sqlx::query(
            "INSERT INTO Share (id, shareableType, shareableId, sharedById, visibility, permission, shareToken, updatedAt) \
             VALUES (?, 'folder', 'docs', 'owner-1', 'LINK', ?, ?, ?)",
        )
        .bind(sid)
        .bind(perm)
        .bind(tok)
        .bind(db::prisma_now())
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO Share (id, shareableType, shareableId, sharedById, sharedWithId, visibility, permission, updatedAt) \
         VALUES ('sh-user', 'folder', 'docs', 'owner-1', 'view-1', 'FAMILY', 'view', ?)",
    )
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
    let t_view = login(&app, "view@ravaa.local", "secret123").await;

    // ── 1. Tanpa file → 400 ─────────────────────────────────────────────
    let b = "b0";
    let (st, v) = post_folder(&app, Some(&t_owner), b, multipart(&[], b)).await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"], "No files provided");

    // ── 2. Batch baru tanpa rootFolderId (ke root) + auto-create tree ──
    let b = "b1";
    let files = [
        ("a.txt", "a.txt", b"AAA" as &[u8]),
        ("b.bin", "b.bin", b"BBBB" as &[u8]),
    ];
    let fields = batch_fields(&files, &["sub1/a.txt", "sub1/sub2/b.bin"], None, None);
    let (st, v) = post_folder(&app, Some(&t_owner), b, multipart(&fields, b)).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["filesCount"], 2);
    let arr = v["data"]["files"].as_array().unwrap();
    // Leaf name di record (bukan path); folderId = id folder hasil
    // auto-create (bukan nama).
    assert_eq!(arr[0]["name"], "a.txt");
    assert_eq!(arr[0]["fileSize"], "3", "BigInt → string");
    // Folder tree tercipta (owner-1, root).
    let sub1 = sqlx::query(
        "SELECT id FROM Folder WHERE name = 'sub1' AND parentId IS NULL AND ownerId = 'owner-1'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let sub1_id: String = sub1.get("id");
    let sub2 = sqlx::query(
        "SELECT f.id, f.parentId FROM Folder f WHERE f.name = 'sub2' AND f.ownerId = 'owner-1'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let sub2_id: String = sub2.get("id");
    let parent: Option<String> = sub2.get("parentId");
    assert_eq!(parent.as_deref(), Some(sub1_id.as_str()));
    assert_eq!(arr[0]["folderId"], serde_json::json!(sub1_id));
    assert_eq!(arr[1]["folderId"], serde_json::json!(sub2_id));

    // ── 3. Konflik tanpa mode → 409, conflict.name = leaf ───────────────
    let b = "b2";
    let files = [("laporan.txt", "laporan.txt", b"BARU!" as &[u8])];
    let fields = batch_fields(&files, &["laporan.txt"], Some("docs"), None);
    let (st, v) = post_folder(&app, Some(&t_owner), b, multipart(&fields, b)).await;
    assert_eq!(st, StatusCode::CONFLICT, "{v}");
    assert_eq!(v["error"], "File already exists");
    assert_eq!(v["conflict"]["name"], "laporan.txt");

    // ── 4. overwrite → versi byte lama + update baris ───────────────────
    let b = "b3";
    let files = [("laporan.txt", "laporan.txt", b"BARU-PANJANG" as &[u8])];
    let fields = batch_fields(&files, &["laporan.txt"], Some("docs"), Some("overwrite"));
    let (st, v) = post_folder(&app, Some(&t_owner), b, multipart(&fields, b)).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["filesCount"], 1);
    let row = sqlx::query("SELECT fileSize, filePath FROM File WHERE id = 'f-exist'")
        .fetch_one(&pool)
        .await
        .unwrap();
    let size: i64 = row.get("fileSize");
    assert_eq!(size, 12);
    let new_path: String = row.get("filePath");
    assert_ne!(new_path, "u1/docs/lama.txt");
    assert_eq!(
        std::fs::read(upload_dir.join(&new_path)).unwrap(),
        b"BARU-PANJANG"
    );
    // Byte lama hidup di FileVersion (path sendiri).
    let ver = sqlx::query("SELECT filePath FROM FileVersion WHERE fileId = 'f-exist'")
        .fetch_one(&pool)
        .await
        .unwrap();
    let ver_rel: String = ver.get("filePath");
    assert_eq!(std::fs::read(upload_dir.join(&ver_rel)).unwrap(), b"LAMA!");

    // ── 5. keep-both → nama unik, file lama tak tersentuh ───────────────
    let before = std::fs::read(upload_dir.join(&new_path)).unwrap();
    let b = "b4";
    let files = [("laporan.txt", "laporan.txt", b"KEDUA" as &[u8])];
    let fields = batch_fields(&files, &["laporan.txt"], Some("docs"), Some("keep-both"));
    let (st, v) = post_folder(&app, Some(&t_owner), b, multipart(&fields, b)).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let names: Vec<String> = sqlx::query(
        "SELECT name FROM File WHERE folderId = 'docs' AND ownerId = 'owner-1' AND isTrashed = 0",
    )
    .fetch_all(&pool)
    .await
    .unwrap()
    .iter()
    .map(|r| r.get("name"))
    .collect();
    assert!(names.contains(&"laporan (1).txt".to_string()), "{names:?}");
    assert_eq!(
        std::fs::read(upload_dir.join(&new_path)).unwrap(),
        before,
        "file lama tak berubah"
    );

    // ── 6. skip → konflik ditinggalkan, filesCount 0 ────────────────────
    let b = "b5";
    let files = [("laporan.txt", "laporan.txt", b"TIDAK" as &[u8])];
    let fields = batch_fields(&files, &["laporan.txt"], Some("docs"), Some("skip"));
    let (st, v) = post_folder(&app, Some(&t_owner), b, multipart(&fields, b)).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["filesCount"], 0, "yang dilewati tak dihitung");

    // ── 7. rootFolderId tak ada → 404 ───────────────────────────────────
    let b = "b6";
    let fields = batch_fields(&files, &["laporan.txt"], Some("no-such"), None);
    let (st, v) = post_folder(&app, Some(&t_owner), b, multipart(&fields, b)).await;
    assert_eq!(st, StatusCode::NOT_FOUND, "{v}");
    assert_eq!(v["error"], "Folder not found");

    // ── 8. share view-only → 403 (pesan khas rute) ──────────────────────
    let b = "b7";
    let fields = batch_fields(&files, &["laporan.txt"], Some("docs"), None);
    let (st, v) = post_folder(&app, Some(&t_view), b, multipart(&fields, b)).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "{v}");
    assert_eq!(
        v["error"],
        "You don't have permission to upload to this folder"
    );

    // ── 9. Quirk: ?token= edit TANPA sesi → 404 "User not found" ───────
    // (getServerAuth() kedua null → kuota gagal — dipertahankan)
    let b = "b8";
    let fields = batch_fields(&files, &["laporan.txt"], Some("docs"), Some("skip"));
    let body = multipart(&fields, b);
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/files/upload-folder?token=tok-edit")
                .header(
                    header::CONTENT_TYPE,
                    format!("multipart/form-data; boundary={b}"),
                )
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();
    let st = res.status();
    let v = body_json(res).await;
    assert_eq!(st, StatusCode::NOT_FOUND, "{v}");
    assert_eq!(v["error"], "User not found");

    // ── 10. Kuota: paksa storageUsed=50 (limit 100) → batch 90 → 400 ──
    // (kolom tak pernah dihitung ulang saat upload — quirk; di-set manual
    // di sini agar jalur cek delta benar-benar tercapai)
    sqlx::query("UPDATE User SET storageUsed = 50 WHERE id = 'owner-1'")
        .execute(&pool)
        .await
        .unwrap();
    let b = "b9";
    let big = vec![b'x'; 90];
    let files = [("big.txt", "big.txt", big.as_slice())];
    let fields = batch_fields(&files, &["big.txt"], None, None);
    let (st, v) = post_folder(&app, Some(&t_owner), b, multipart(&fields, b)).await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"], "Storage limit exceeded");

    // ── 11. Tanpa sesi & tanpa token → 401 (guard) ──────────────────────
    let b = "b10";
    let fields = batch_fields(&files, &["big.txt"], None, None);
    let (st, v) = post_folder(&app, None, b, multipart(&fields, b)).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED, "{v}");

    let _ = std::fs::remove_file(&db_path);
    let _ = std::fs::remove_dir_all(&upload_dir);
}
