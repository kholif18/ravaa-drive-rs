#![cfg(not(feature = "postgres"))]
//! Integration test batch 9: komentar + tag file — mirror
//! `app/api/files/[fileId]/comments/*` dan `.../tags/route.ts` termasuk
//! quirk (pemilik saja → 404, koersi `String(v || "")` + slice UTF-16,
//! `toLowerCase`, color `|| "#3b82f6"`, 409 duplikat, DELETE tanpa cek
//! file + `tagId or name required`, respons hapus tanpa `data`).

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
         VALUES (?, ?, ?, 10, 'text/plain', ?, ?, ?)",
    )
    .bind(id)
    .bind(name)
    .bind(format!("uploads/{id}.txt"))
    .bind(owner)
    .bind(db::prisma_now())
    .bind(db::prisma_now())
    .execute(pool)
    .await
    .expect("insert file");
}

async fn tmp_db(tag: &str) -> (PathBuf, sqlx::SqlitePool) {
    let pid = std::process::id();
    let db_path = std::env::temp_dir().join(format!("ravaa-comments-{tag}-{pid}.db"));
    let _ = std::fs::remove_file(&db_path);
    let pool = db::connect(&db_path).await.expect("buka db");
    (db_path, pool)
}

// ── Komentar ─────────────────────────────────────────────────────────────

#[tokio::test]
async fn comments_flow() {
    let (db_path, pool) = tmp_db("c").await;
    insert_user(&pool, "c1", "c1@ravaa.local").await;
    insert_user(&pool, "c2", "c2@ravaa.local").await;
    insert_file(&pool, "cf1", "c1", "milik-c1.txt").await;
    insert_file(&pool, "cf2", "c2", "milik-c2.txt").await;

    let app = build_app(AppState::new(
        Arc::new(test_config(db_path.clone())),
        pool.clone(),
    ));
    let t1 = login(&app, "c1@ravaa.local", "secret123").await;
    let t2 = login(&app, "c2@ravaa.local", "secret123").await;

    // 401 tanpa sesi.
    let (st, _) = req(&app, "GET", "/api/files/cf1/comments", None, None).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    // File orang lain → 404 (bukan 403 — quirk lama).
    let (st, v) = req(&app, "GET", "/api/files/cf2/comments", Some(&t1), None).await;
    assert_eq!(st, StatusCode::NOT_FOUND, "{v}");
    assert_eq!(v["error"], "Not found");

    // File tak ada → 404.
    let (st, _) = req(&app, "GET", "/api/files/hilang/comments", Some(&t1), None).await;
    assert_eq!(st, StatusCode::NOT_FOUND);

    // POST kosong → 400.
    let (st, v) = req(
        &app,
        "POST",
        "/api/files/cf1/comments",
        Some(&t1),
        Some(json!({})),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"], "Content required");

    // POST whitespace → 400.
    let (st, v) = req(
        &app,
        "POST",
        "/api/files/cf1/comments",
        Some(&t1),
        Some(json!({ "content": "   " })),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");

    // POST bukan pemilik → 404.
    let (st, v) = req(
        &app,
        "POST",
        "/api/files/cf2/comments",
        Some(&t1),
        Some(json!({ "content": "nyasar" })),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND, "{v}");

    // POST sukses: trim + koersi number + slice UTF-16 1000.
    let (st, v) = req(
        &app,
        "POST",
        "/api/files/cf1/comments",
        Some(&t1),
        Some(json!({ "content": "  Halo dunia  " })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let keys: Vec<&str> = v["data"]["comment"]
        .as_object()
        .unwrap()
        .keys()
        .map(|s| s.as_str())
        .collect();
    assert_eq!(
        keys,
        vec!["id", "fileId", "userId", "content", "createdAt"],
        "create() Prisma tanpa include"
    );
    assert_eq!(v["data"]["comment"]["content"], "Halo dunia");
    assert_eq!(v["data"]["comment"]["userId"], "c1");
    assert!(v["data"]["comment"]["createdAt"]
        .as_str()
        .unwrap()
        .ends_with('Z'));

    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    let (st, v) = req(
        &app,
        "POST",
        "/api/files/cf1/comments",
        Some(&t1),
        Some(json!({ "content": 123 })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["comment"]["content"], "123", "String(123)");

    // Slice UTF-16 1000 (1500 huruf).
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    let long = "x".repeat(1500);
    let (st, v) = req(
        &app,
        "POST",
        "/api/files/cf1/comments",
        Some(&t1),
        Some(json!({ "content": long })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(
        v["data"]["comment"]["content"]
            .as_str()
            .unwrap()
            .encode_utf16()
            .count(),
        1000,
        "slice(0, 1000) UTF-16"
    );

    // GET: DESC + user relasi.
    let (st, v) = req(&app, "GET", "/api/files/cf1/comments", Some(&t1), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let arr = v["data"]["comments"].as_array().unwrap();
    assert_eq!(arr.len(), 3);
    let first = &arr[0];
    let ukeys: Vec<&str> = first["user"]
        .as_object()
        .unwrap()
        .keys()
        .map(|s| s.as_str())
        .collect();
    assert_eq!(ukeys, vec!["email", "fullName"]);
    assert_eq!(first["user"]["email"], "c1@ravaa.local");
    // DESC: yang terakhir dibuat di urutan pertama.
    assert_eq!(first["content"].as_str().unwrap().len(), 1000);

    // Activity `comment` fire-and-forget — beri waktu spawn.
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let act: Option<String> = sqlx::query(
        "SELECT details FROM Activity WHERE action = 'comment' AND targetId = 'cf1' \
         ORDER BY createdAt DESC LIMIT 1",
    )
    .fetch_optional(&pool)
    .await
    .unwrap()
    .and_then(|r| r.get::<Option<String>, _>("details"));
    let act = act.expect("activity comment tercatat");
    assert!(act.contains("\"content\""), "details = {{content}}: {act}");

    // ── DELETE ─────────────────────────────────────────────────────────
    // Komentar orang lain → 404.
    let mine: String = sqlx::query("SELECT id FROM FileComment WHERE content = 'Halo dunia'")
        .fetch_one(&pool)
        .await
        .unwrap()
        .get("id");
    let (st, v) = req(
        &app,
        "DELETE",
        &format!("/api/files/cf1/comments/{mine}"),
        Some(&t2),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND, "{v}");

    // fileId salah → 404.
    let (st, v) = req(
        &app,
        "DELETE",
        &format!("/api/files/cf2/comments/{mine}"),
        Some(&t1),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND, "{v}");

    // Sukses → { success: true } tanpa data.
    let (st, v) = req(
        &app,
        "DELETE",
        &format!("/api/files/cf1/comments/{mine}"),
        Some(&t1),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v, json!({ "success": true }), "tanpa key data");

    // Hapus lagi → 404.
    let (st, _) = req(
        &app,
        "DELETE",
        &format!("/api/files/cf1/comments/{mine}"),
        Some(&t1),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
}

// ── Tag ──────────────────────────────────────────────────────────────────

#[tokio::test]
async fn tags_flow() {
    let (db_path, pool) = tmp_db("t").await;
    insert_user(&pool, "g1", "g1@ravaa.local").await;
    insert_user(&pool, "g2", "g2@ravaa.local").await;
    insert_file(&pool, "gf1", "g1", "milik-g1.txt").await;

    let app = build_app(AppState::new(
        Arc::new(test_config(db_path.clone())),
        pool.clone(),
    ));
    let t1 = login(&app, "g1@ravaa.local", "secret123").await;
    let t2 = login(&app, "g2@ravaa.local", "secret123").await;

    // 401 tanpa sesi.
    let (st, _) = req(&app, "GET", "/api/files/gf1/tags", None, None).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    // Bukan pemilik → 404 (GET & POST).
    let (st, v) = req(&app, "GET", "/api/files/gf1/tags", Some(&t2), None).await;
    assert_eq!(st, StatusCode::NOT_FOUND, "{v}");
    let (st, v) = req(
        &app,
        "POST",
        "/api/files/gf1/tags",
        Some(&t2),
        Some(json!({ "name": "nyasar" })),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND, "{v}");

    // Nama kosong → 400.
    let (st, v) = req(
        &app,
        "POST",
        "/api/files/gf1/tags",
        Some(&t1),
        Some(json!({ "name": "  " })),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"], "Name required");

    // Nama kosong (key hilang) → 400.
    let (st, v) = req(
        &app,
        "POST",
        "/api/files/gf1/tags",
        Some(&t1),
        Some(json!({})),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");

    // Trim + lowercase + slice 30 + color default.
    let (st, v) = req(
        &app,
        "POST",
        "/api/files/gf1/tags",
        Some(&t1),
        Some(json!({ "name": "  Bisnis  " })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["tag"]["name"], "bisnis");
    assert_eq!(v["data"]["tag"]["color"], "#3b82f6");
    let keys: Vec<&str> = v["data"]["tag"]
        .as_object()
        .unwrap()
        .keys()
        .map(|s| s.as_str())
        .collect();
    assert_eq!(
        keys,
        vec!["id", "fileId", "userId", "name", "color", "createdAt"]
    );

    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    // Nama panjang → 30 unit UTF-16.
    let long = "p".repeat(50);
    let (st, v) = req(
        &app,
        "POST",
        "/api/files/gf1/tags",
        Some(&t1),
        Some(json!({ "name": long })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(
        v["data"]["tag"]["name"]
            .as_str()
            .unwrap()
            .encode_utf16()
            .count(),
        30
    );

    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    // Color eksplisit.
    let (st, v) = req(
        &app,
        "POST",
        "/api/files/gf1/tags",
        Some(&t1),
        Some(json!({ "name": "merah", "color": "#ff0000" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["tag"]["color"], "#ff0000");

    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    // Color truthy bukan string → Prisma validation → 500.
    let (st, v) = req(
        &app,
        "POST",
        "/api/files/gf1/tags",
        Some(&t1),
        Some(json!({ "name": "aneh", "color": 5 })),
    )
    .await;
    assert_eq!(st, StatusCode::INTERNAL_SERVER_ERROR, "{v}");

    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    // Color falsy (0) → default.
    let (st, v) = req(
        &app,
        "POST",
        "/api/files/gf1/tags",
        Some(&t1),
        Some(json!({ "name": "nol", "color": 0 })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["tag"]["color"], "#3b82f6");

    // Duplikat (fileId+name) → 409.
    let (st, v) = req(
        &app,
        "POST",
        "/api/files/gf1/tags",
        Some(&t1),
        Some(json!({ "name": "bisnis" })),
    )
    .await;
    assert_eq!(st, StatusCode::CONFLICT, "{v}");
    assert_eq!(v["error"], "Tag already exists");

    // GET: DESC.
    let (st, v) = req(&app, "GET", "/api/files/gf1/tags", Some(&t1), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let names: Vec<&str> = v["data"]["tags"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        vec!["nol", "merah", "pppppppppppppppppppppppppppppp", "bisnis"],
        "DESC: {names:?}"
    );

    // ── DELETE ─────────────────────────────────────────────────────────
    // Tanpa tagId/name → 400.
    let (st, v) = req(&app, "DELETE", "/api/files/gf1/tags", Some(&t1), None).await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"], "tagId or name required");

    // Tag orang lain → 404 (DELETE tanpa cek file — langsung cek userId).
    let tag_id: String = sqlx::query("SELECT id FROM FileTag WHERE name = 'bisnis'")
        .fetch_one(&pool)
        .await
        .unwrap()
        .get("id");
    let (st, v) = req(
        &app,
        "DELETE",
        &format!("/api/files/gf1/tags?tagId={tag_id}"),
        Some(&t2),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND, "{v}");

    // Hapus by name → { success: true } tanpa data.
    let (st, v) = req(
        &app,
        "DELETE",
        "/api/files/gf1/tags?name=bisnis",
        Some(&t1),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v, json!({ "success": true }));

    // Hapus lagi → 404.
    let (st, _) = req(
        &app,
        "DELETE",
        "/api/files/gf1/tags?name=bisnis",
        Some(&t1),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);

    // Hapus by tagId → 200 (tagId truthy menang atas name).
    let merah_id: String = sqlx::query("SELECT id FROM FileTag WHERE name = 'merah'")
        .fetch_one(&pool)
        .await
        .unwrap()
        .get("id");
    let (st, v) = req(
        &app,
        "DELETE",
        &format!("/api/files/gf1/tags?tagId={merah_id}&name=nol"),
        Some(&t1),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let nol_left: i64 = sqlx::query("SELECT COUNT(*) FROM FileTag WHERE name = 'nol'")
        .fetch_one(&pool)
        .await
        .unwrap()
        .get(0);
    assert_eq!(nol_left, 1, "tagId menang — name tak disentuh");

    // tagId kosong + name ada → pakai name.
    let (st, _) = req(
        &app,
        "DELETE",
        "/api/files/gf1/tags?tagId=&name=nol",
        Some(&t1),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    // TagId tak ada → 404.
    let (st, _) = req(
        &app,
        "DELETE",
        "/api/files/gf1/tags?tagId=tidak-ada",
        Some(&t1),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
}
