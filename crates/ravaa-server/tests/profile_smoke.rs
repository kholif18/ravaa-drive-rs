#![cfg(not(feature = "postgres"))]
//! Integration test batch 7: `GET/PATCH /api/profile`, avatar
//! (POST/GET/DELETE `/api/profile/avatar`), `GET/DELETE /api/user/tokens` —
//! mirror route Next.js lama termasuk quirk (urutan alur password→fullName,
//! key `null` tetap memicu alur password, UTF-16 length, ext avatar
//! `split(".").pop() || "png"`, mime png/webp/jpeg + cache 86400, token
//! `lastUsedAt DESC` NULL terakhir, cabut hanya milik sendiri).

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
        max_body_size: 1024 * 1024 * 1024,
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
         VALUES (?, ?, ?, ?, 'user', 5368709120, 42, 1, ?, ?)",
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

async fn tmp_db(tag: &str) -> (PathBuf, sqlx::SqlitePool) {
    let pid = std::process::id();
    let db_path = std::env::temp_dir().join(format!("ravaa-profile-{tag}-{pid}.db"));
    let _ = std::fs::remove_file(&db_path);
    let pool = db::connect(&db_path).await.expect("buka db");
    (db_path, pool)
}

// ── GET/PATCH profile ───────────────────────────────────────────────────

#[tokio::test]
async fn profile_flow() {
    let (db_path, pool) = tmp_db("get").await;
    insert_user(&pool, "p1", "p1@ravaa.local").await;

    let app = build_app(AppState::new(
        Arc::new(test_config(db_path.clone())),
        pool.clone(),
    ));
    let t1 = login(&app, "p1@ravaa.local", "secret123").await;

    // 401 tanpa sesi.
    let (st, _) = req(&app, "GET", "/api/profile", None, None).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    // 200 — urutan kunci = urutan select (schema), BigInt → string.
    let (st, v) = req(&app, "GET", "/api/profile", Some(&t1), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["success"], true);
    let keys: Vec<&str> = v["data"]
        .as_object()
        .unwrap()
        .keys()
        .map(|s| s.as_str())
        .collect();
    assert_eq!(
        keys,
        vec![
            "id",
            "email",
            "fullName",
            "avatarPath",
            "role",
            "storageLimit",
            "storageUsed",
            "isActive",
            "createdAt"
        ],
        "urutan kunci select"
    );
    assert_eq!(v["data"]["storageLimit"], "5368709120", "BigInt → string");
    assert_eq!(v["data"]["storageUsed"], "42");
    let created = v["data"]["createdAt"].as_str().unwrap();
    assert!(
        created.ends_with('Z') && created.contains('T'),
        "ISO: {created}"
    );

    // PATCH fullName: trim + whitespace-only → null.
    let (st, v) = req(
        &app,
        "PATCH",
        "/api/profile",
        Some(&t1),
        Some(json!({ "fullName": "  Budi  " })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["fullName"], "Budi");
    let keys: Vec<&str> = v["data"]
        .as_object()
        .unwrap()
        .keys()
        .map(|s| s.as_str())
        .collect();
    assert_eq!(
        keys,
        vec![
            "id",
            "email",
            "fullName",
            "avatarPath",
            "role",
            "storageLimit",
            "storageUsed"
        ],
        "respons PATCH tanpa isActive/createdAt"
    );

    let (st, v) = req(
        &app,
        "PATCH",
        "/api/profile",
        Some(&t1),
        Some(json!({ "fullName": "   " })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert!(v["data"]["fullName"].is_null(), "whitespace → null: {v}");

    // Tanpa field → 400.
    let (st, v) = req(&app, "PATCH", "/api/profile", Some(&t1), Some(json!({}))).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert_eq!(v["error"], "No fields to update");

    // Value bukan string → JS `.trim()` TypeError → 500.
    let (st, v) = req(
        &app,
        "PATCH",
        "/api/profile",
        Some(&t1),
        Some(json!({ "fullName": 123 })),
    )
    .await;
    assert_eq!(st, StatusCode::INTERNAL_SERVER_ERROR, "{v}");
    assert_eq!(v["error"], "Internal server error");

    // ── Alur password ──────────────────────────────────────────────────
    // Key null tetap memicu alur password (`!== undefined`).
    let (st, v) = req(
        &app,
        "PATCH",
        "/api/profile",
        Some(&t1),
        Some(json!({ "currentPassword": null, "newPassword": null })),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"], "Current and new password required");

    // Panjang < 6 → 400 (sebelum verify).
    let (st, v) = req(
        &app,
        "PATCH",
        "/api/profile",
        Some(&t1),
        Some(json!({ "currentPassword": "x", "newPassword": "12345" })),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"], "Password must be at least 6 characters");

    // Password salah → 400.
    let (st, v) = req(
        &app,
        "PATCH",
        "/api/profile",
        Some(&t1),
        Some(json!({ "currentPassword": "salah", "newPassword": "123456" })),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"], "Current password is incorrect");

    // Sukses → login baru dengan password baru.
    let (st, v) = req(
        &app,
        "PATCH",
        "/api/profile",
        Some(&t1),
        Some(json!({ "currentPassword": "secret123", "newPassword": "barubaru" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["id"], "p1");
    let t2 = login(&app, "p1@ravaa.local", "barubaru").await;
    assert!(!t2.is_empty());

    // User hilang → sesi gugur di guard (401) sebelum sampai handler —
    // require_auth memverifikasi baris User.
    sqlx::query("DELETE FROM User WHERE id = 'p1'")
        .execute(&pool)
        .await
        .unwrap();
    let (st, v) = req(&app, "GET", "/api/profile", Some(&t1), None).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED, "{v}");
    assert_eq!(v["error"], "Unauthorized");
}

// ── Avatar ──────────────────────────────────────────────────────────────

fn png_bytes() -> Vec<u8> {
    let mut v = b"\x89PNG\r\n\x1a\n".to_vec();
    v.extend_from_slice(&[0u8; 64]);
    v
}

async fn multipart_req(
    app: &axum::Router,
    token: &str,
    filename: &str,
    mime: &str,
    payload: Vec<u8>,
) -> (StatusCode, Value) {
    let boundary = "----ravaatestboundary";
    let mut body: Vec<u8> = Vec::new();
    body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    body.extend_from_slice(
        format!("Content-Disposition: form-data; name=\"file\"; filename=\"{filename}\"\r\n")
            .as_bytes(),
    );
    body.extend_from_slice(format!("Content-Type: {mime}\r\n\r\n").as_bytes());
    body.extend_from_slice(&payload);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());

    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/profile/avatar")
                .header(header::COOKIE, format!("token={token}"))
                .header(
                    header::CONTENT_TYPE,
                    format!("multipart/form-data; boundary={boundary}"),
                )
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = res.status();
    (status, body_json(res).await)
}

#[tokio::test]
async fn avatar_flow() {
    let (db_path, pool) = tmp_db("avatar").await;
    insert_user(&pool, "a1", "a1@ravaa.local").await;
    insert_user(&pool, "a2", "a2@ravaa.local").await;

    let app = build_app(AppState::new(
        Arc::new(test_config(db_path.clone())),
        pool.clone(),
    ));
    let t1 = login(&app, "a1@ravaa.local", "secret123").await;
    let t2 = login(&app, "a2@ravaa.local", "secret123").await;

    // 401 tanpa sesi.
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/profile/avatar")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

    // Tanpa field "file" sama sekali → 400 "No file".
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/profile/avatar")
                .header(header::COOKIE, format!("token={t1}"))
                .header(header::CONTENT_TYPE, "multipart/form-data; boundary=none")
                .body(Body::from("--none--\r\n"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert_eq!(body_json(res).await["error"], "No file");

    // Bukan image → 400 (type check sebelum size).
    let (st, v) = multipart_req(&app, &t1, "x.txt", "text/plain", b"halo".to_vec()).await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"], "Only images allowed");

    // > 2MB → 400.
    let big = vec![0u8; 2 * 1024 * 1024 + 1];
    let (st, v) = multipart_req(&app, &t1, "x.png", "image/png", big).await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"], "Max 2MB");

    // Sukses → avatarPath + file di data/avatars/a1.png (ext dari nama).
    let (st, v) = multipart_req(&app, &t1, "foto.png", "image/png", png_bytes()).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["avatarPath"], "/api/profile/avatar?u=a1");
    let file = PathBuf::from("data/avatars/a1.png");
    assert!(file.exists(), "file avatar ada: {}", file.display());

    // GET avatar (default sesi sendiri) → 200 + mime + cache.
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/profile/avatar")
                .header(header::COOKIE, format!("token={t1}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        res.headers().get(header::CONTENT_TYPE).unwrap(),
        "image/png"
    );
    assert_eq!(
        res.headers().get(header::CACHE_CONTROL).unwrap(),
        "public, max-age=86400"
    );

    // `?u=` kosong → sesi sendiri; user lain tanpa avatar → 404 "No avatar".
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/profile/avatar?u=")
                .header(header::COOKIE, format!("token={t1}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK, "?u= kosong → sesi sendiri");

    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/profile/avatar?u=a2")
                .header(header::COOKIE, format!("token={t1}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    assert_eq!(body_json(res).await["error"], "No avatar");

    // GET profile (a2) ikut melihat avatarPath baru a1? — tidak, per user.
    let (st, v) = req(&app, "GET", "/api/profile", Some(&t2), None).await;
    assert_eq!(st, StatusCode::OK);
    assert!(v["data"]["avatarPath"].is_null(), "a2 tanpa avatar: {v}");

    // DELETE → { success: true } tanpa data; file hilang; GET → 404.
    let (st, v) = req(&app, "DELETE", "/api/profile/avatar", Some(&t1), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v, json!({ "success": true }), "tanpa key data");
    assert!(!file.exists(), "file terhapus");

    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/profile/avatar")
                .header(header::COOKIE, format!("token={t1}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NOT_FOUND);

    // Bersihkan dir bila kosong (test lain bisa punya avatar).
    let _ = std::fs::remove_dir("data/avatars");
    let _ = std::fs::remove_dir("data");
}

// ── User tokens ─────────────────────────────────────────────────────────

#[tokio::test]
async fn tokens_flow() {
    let (db_path, pool) = tmp_db("tokens").await;
    insert_user(&pool, "k1", "k1@ravaa.local").await;
    insert_user(&pool, "k2", "k2@ravaa.local").await;

    let now = db::prisma_now();
    let earlier = "2026-01-01T00:00:00.000Z".to_string();
    let later = "2026-06-01T00:00:00.000Z".to_string();
    for (id, owner, last) in [
        ("tk-mid", "k1", Some(earlier.clone())),
        ("tk-new", "k1", Some(later.clone())),
        ("tk-null", "k1", None),
        ("tk-revoked", "k1", Some(later.clone())),
        ("tk-other", "k2", Some(later.clone())),
    ] {
        sqlx::query(
            "INSERT INTO ApiToken (id, userId, name, tokenHash, prefix, scopes, lastUsedAt, createdAt, revokedAt) \
             VALUES (?, ?, ?, ?, 'ravaa_', 'drive', ?, ?, ?)",
        )
        .bind(id)
        .bind(owner)
        .bind(id)
        .bind(format!("hash-{id}"))
        .bind(last)
        .bind(&now)
        .bind(if id == "tk-revoked" { Some(now.clone()) } else { None })
        .execute(&pool)
        .await
        .expect("insert token");
    }

    let app = build_app(AppState::new(
        Arc::new(test_config(db_path.clone())),
        pool.clone(),
    ));
    let t1 = login(&app, "k1@ravaa.local", "secret123").await;

    // 401 tanpa sesi.
    let (st, _) = req(&app, "GET", "/api/user/tokens", None, None).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    // Hanya milik sesi + belum dicabut; lastUsedAt DESC, NULL terakhir.
    let (st, v) = req(&app, "GET", "/api/user/tokens", Some(&t1), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let ids: Vec<&str> = v["data"]["tokens"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        ids,
        vec!["tk-new", "tk-mid", "tk-null"],
        "tanpa revoked/orang lain: {v}"
    );
    let tok = &v["data"]["tokens"][0];
    let keys: Vec<&str> = tok
        .as_object()
        .unwrap()
        .keys()
        .map(|s| s.as_str())
        .collect();
    assert_eq!(
        keys,
        vec![
            "id",
            "name",
            "prefix",
            "scopes",
            "lastUsedAt",
            "createdAt",
            "expiresAt"
        ]
    );
    assert!(tok["createdAt"].as_str().unwrap().ends_with('Z'));

    // DELETE tanpa id → 400.
    let (st, v) = req(&app, "DELETE", "/api/user/tokens", Some(&t1), None).await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"], "id required");

    // Token orang lain → 404.
    let (st, v) = req(
        &app,
        "DELETE",
        "/api/user/tokens?id=tk-other",
        Some(&t1),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND, "{v}");
    assert_eq!(v["error"], "Not found");

    // Tak ada → 404.
    let (st, v) = req(
        &app,
        "DELETE",
        "/api/user/tokens?id=tidak-ada",
        Some(&t1),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND, "{v}");

    // Cabut milik sendiri → success + hilang dari daftar.
    let (st, v) = req(
        &app,
        "DELETE",
        "/api/user/tokens?id=tk-mid",
        Some(&t1),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v, json!({ "success": true }));

    let revoked: Option<String> = sqlx::query("SELECT revokedAt FROM ApiToken WHERE id = 'tk-mid'")
        .fetch_one(&pool)
        .await
        .unwrap()
        .get("revokedAt");
    assert!(revoked.is_some(), "revokedAt terisi");

    let (st, v) = req(&app, "GET", "/api/user/tokens", Some(&t1), None).await;
    assert_eq!(st, StatusCode::OK);
    let ids: Vec<&str> = v["data"]["tokens"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec!["tk-new", "tk-null"]);
}

#[tokio::test]
async fn avatar_resize_flow() {
    let (db_path, pool) = tmp_db("resize").await;
    insert_user(&pool, "a9", "a9@ravaa.local").await;
    let app = build_app(AppState::new(
        Arc::new(test_config(db_path.clone())),
        pool.clone(),
    ));
    let t = login(&app, "a9@ravaa.local", "secret123").await;

    // PNG asli 600x400 (dibuat dengan crate image) — harus ter-resize
    // ke maks 256x256 dan tersimpan sebagai PNG di data/avatars/a9.png.
    let img = image::ImageBuffer::from_pixel(600, 400, image::Rgba([200u8, 100, 50, 255]));
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let (st, v) = multipart_req(&app, &t, "big.png", "image/png", png.into_inner()).await;
    assert_eq!(st, StatusCode::OK, "upload avatar besar: {v}");

    let stored = std::fs::read("data/avatars/a9.png").expect("file avatar tersimpan");
    let decoded = image::load_from_memory(&stored).expect("avatar tersimpan bisa didecode");
    assert_eq!(decoded.width(), 256, "lebar hasil resize");
    assert!(
        decoded.height() <= 256,
        "tinggi hasil resize: {}",
        decoded.height()
    );
}
