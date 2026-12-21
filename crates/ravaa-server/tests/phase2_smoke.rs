#![cfg(not(feature = "postgres"))]
//! Integration test Fase 2 batch 1: `GET /api/user/plugins`,
//! `GET /api/files/storage-stats`, `GET /api/activity` — mirror
//! `app/api/*/route.ts` termasuk quirk empiris (limit NaN/negatif/cap,
//! urutan kunci, format datetime `Z`, pemisahan admin vs user).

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

fn json_body(value: serde_json::Value) -> Body {
    Body::from(serde_json::to_vec(&value).unwrap())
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

async fn get_json(
    app: &axum::Router,
    uri: &str,
    token: Option<&str>,
) -> (StatusCode, serde_json::Value) {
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

/// Kunci JSON dalam urutan persis (serde_json preserve_order).
fn keys(v: &serde_json::Value) -> Vec<String> {
    v.as_object().unwrap().keys().cloned().collect::<Vec<_>>()
}

async fn insert_user(
    pool: &sqlx::SqlitePool,
    id: &str,
    email: &str,
    role: &str,
    storage_limit: i64,
) {
    let hash = bcrypt::hash("secret123", 12).unwrap();
    sqlx::query(
        "INSERT INTO User (id, email, password, fullName, role, storageLimit, storageUsed, isActive, createdAt, updatedAt) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(id)
    .bind(email)
    .bind(&hash)
    .bind(id)
    .bind(role)
    .bind(storage_limit)
    .bind(0i64)
    .bind(true)
    .bind(db::prisma_now())
    .bind(db::prisma_now())
    .execute(pool)
    .await
    .expect("insert user");
}

#[tokio::test]
async fn plugins_flow() {
    let db_path = std::env::temp_dir().join(format!(
        "ravaa-drive-test-plugins-{}.db",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&db_path);
    let pool = db::connect(&db_path).await.expect("buka db");

    insert_user(
        &pool,
        "admin-1",
        "admin@ravaa.local",
        "admin",
        5_368_709_120,
    )
    .await;
    insert_user(&pool, "user-1", "user@ravaa.local", "user", 5_368_709_120).await;

    // Urutan insert: notes, tasks (disabled), photos, office → baris enabled
    // harus keluar sesuai urutan rowid (Prisma tanpa orderBy).
    for (id, plugin, enabled) in [
        ("up-1", "notes", true),
        ("up-2", "tasks", false),
        ("up-3", "photos", true),
        ("up-4", "office", true),
    ] {
        sqlx::query(
            "INSERT INTO UserPlugin (id, userId, pluginId, enabled, createdAt, updatedAt) \
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(id)
        .bind("user-1")
        .bind(plugin)
        .bind(enabled)
        .bind(db::prisma_now())
        .bind(db::prisma_now())
        .execute(&pool)
        .await
        .expect("insert userplugin");
    }

    let app = build_app(AppState::new(Arc::new(test_config(db_path.clone())), pool));
    let t_admin = login(&app, "admin@ravaa.local", "secret123").await;
    let t_user = login(&app, "user@ravaa.local", "secret123").await;

    // Admin → daftar tetap, urutan persis, tanpa query DB.
    let (st, v) = get_json(&app, "/api/user/plugins", Some(&t_admin)).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(
        v["data"]["plugins"],
        serde_json::json!(["notes", "tasks", "office", "photos"]),
        "admin melihat semua plugin (urutan tetap)"
    );

    // User → hanya enabled. Urutan = Prisma tanpa orderBy → SQLite pakai
    // index unique (userId, pluginId) → alphabetical (empiris app lama:
    // insert notes,tasks,photos,office → ["notes","office","photos"]).
    let (st, v) = get_json(&app, "/api/user/plugins", Some(&t_user)).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(
        v["data"]["plugins"],
        serde_json::json!(["notes", "office", "photos"])
    );
    assert_eq!(keys(&v["data"]), vec!["plugins"]);

    // Tanpa sesi → 401 guard.
    let (st, v) = get_json(&app, "/api/user/plugins", None).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
    assert_eq!(
        v,
        serde_json::json!({ "success": false, "error": "Unauthorized" })
    );

    let _ = std::fs::remove_file(&db_path);
}

#[tokio::test]
async fn storage_stats_flow() {
    let db_path =
        std::env::temp_dir().join(format!("ravaa-drive-test-stats-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&db_path);
    let pool = db::connect(&db_path).await.expect("buka db");

    insert_user(&pool, "user-1", "user@ravaa.local", "user", 5_368_709_120).await;
    // storageLimit = 0 → fallback 5 GB (quirk `Number(x) || 5368709120`).
    insert_user(&pool, "user-0", "zero@ravaa.local", "user", 0).await;
    // storageLimit custom kecil → dipakai apa adanya (percent > 100).
    insert_user(&pool, "user-9", "kecil@ravaa.local", "user", 1_000).await;

    // 3 file aktif + 1 file trashed (harus ikut terhitung) + 1 versi.
    for (id, name, mime, size, trashed) in [
        ("f-img", "foto.png", "image/png", 1_000i64, false),
        ("f-pdf", "dok.pdf", "application/pdf", 300, false),
        ("f-zip", "arsip.zip", "application/zip", 700, false),
        ("f-old", "buang.txt", "text/plain", 9_999, true),
    ] {
        sqlx::query(
            "INSERT INTO File (id, name, folderId, ownerId, filePath, storageLocation, mimeType, fileSize, isStarred, isTrashed, contentHash, createdAt, updatedAt) \
             VALUES (?, ?, NULL, ?, ?, NULL, ?, ?, 0, ?, NULL, ?, ?)",
        )
        .bind(id)
        .bind(name)
        .bind("user-1")
        .bind(format!("user-1/{name}"))
        .bind(mime)
        .bind(size)
        .bind(trashed)
        .bind(db::prisma_now())
        .bind(db::prisma_now())
        .execute(&pool)
        .await
        .expect("insert file");
    }
    sqlx::query(
        "INSERT INTO FileVersion (id, fileId, filePath, storageLocation, fileSize, mimeType, createdAt) \
         VALUES (?, ?, ?, NULL, ?, ?, ?)",
    )
    .bind("ver-1")
    .bind("f-pdf")
    .bind("user-1/versions/1_dok.pdf")
    .bind(500i64)
    .bind("application/pdf")
    .bind(db::prisma_now())
    .execute(&pool)
    .await
    .expect("insert version");

    // 1 file kecil milik user-9 → percent = round(10/1000*100) = 1
    // (membuktikan limit custom DIPAKAI; tanpa itu percent = 0).
    sqlx::query(
        "INSERT INTO File (id, name, folderId, ownerId, filePath, storageLocation, mimeType, fileSize, isStarred, isTrashed, contentHash, createdAt, updatedAt) \
         VALUES (?, ?, NULL, ?, ?, NULL, ?, ?, 0, 0, NULL, ?, ?)",
    )
    .bind("f-kecil")
    .bind("kecil.txt")
    .bind("user-9")
    .bind("user-9/kecil.txt")
    .bind("text/plain")
    .bind(10i64)
    .bind(db::prisma_now())
    .bind(db::prisma_now())
    .execute(&pool)
    .await
    .expect("insert file user-9");

    let app = build_app(AppState::new(Arc::new(test_config(db_path.clone())), pool));
    let t = login(&app, "user@ravaa.local", "secret123").await;
    let t0 = login(&app, "zero@ravaa.local", "secret123").await;
    let t9 = login(&app, "kecil@ravaa.local", "secret123").await;

    let (st, v) = get_json(&app, "/api/files/storage-stats", Some(&t)).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["success"], serde_json::json!(true));

    // Urutan kunci data persis route.ts lama.
    assert_eq!(
        keys(&v["data"]),
        vec![
            "totalFiles",
            "totalSize",
            "storageLimit",
            "storageUsed",
            "categories",
            "largest",
            "used",
            "limit",
            "count",
            "percent",
        ]
    );

    // totalSize = 1000 + 300 + 700 (aktif) + 500 (versi) = 2500;
    // file trashed 9999 TIDAK ikut.
    assert_eq!(v["data"]["totalFiles"], serde_json::json!(3));
    assert_eq!(v["data"]["totalSize"], serde_json::json!(2500));
    assert_eq!(v["data"]["storageUsed"], serde_json::json!(2500));
    assert_eq!(v["data"]["used"], serde_json::json!(2500));
    assert_eq!(v["data"]["count"], serde_json::json!(3));
    assert_eq!(
        v["data"]["storageLimit"],
        serde_json::json!(5_368_709_120i64)
    );
    assert_eq!(v["data"]["limit"], serde_json::json!(5_368_709_120i64));
    // Math.round(2500 / 5GB * 100) = 0.
    assert_eq!(v["data"]["percent"], serde_json::json!(0));

    // 7 kategori urutan tetap; percent float tanpa round.
    let cats = v["data"]["categories"].as_array().unwrap();
    assert_eq!(cats.len(), 7);
    let keys_cat: Vec<&str> = cats[0]
        .as_object()
        .unwrap()
        .keys()
        .map(|k| k.as_str())
        .collect();
    assert_eq!(
        keys_cat,
        vec!["key", "label", "color", "size", "count", "percent"]
    );
    let by_key = |k: &str| {
        cats.iter()
            .find(|c| c["key"] == serde_json::json!(k))
            .unwrap()
            .clone()
    };
    assert_eq!(by_key("image")["size"], serde_json::json!(1000));
    assert_eq!(by_key("image")["count"], serde_json::json!(1));
    // JSON.stringify JS: 40.0 → "40" (integer), 28.000000000000004 tetap float.
    assert_eq!(by_key("image")["percent"], serde_json::json!(40)); // 1000/2500
    assert_eq!(by_key("document")["size"], serde_json::json!(300));
    assert_eq!(by_key("document")["percent"], serde_json::json!(12));
    assert_eq!(by_key("archive")["size"], serde_json::json!(700));
    // IEEE persis sama dengan JS: (700/2500)*100 = 28.000000000000004.
    assert_eq!(
        by_key("archive")["percent"],
        serde_json::json!(28.000000000000004)
    );
    assert_eq!(by_key("video")["size"], serde_json::json!(0));
    assert_eq!(by_key("video")["percent"], serde_json::json!(0));
    // Urutan array = urutan STORAGE_CATEGORIES.
    let order: Vec<&str> = cats.iter().map(|c| c["key"].as_str().unwrap()).collect();
    assert_eq!(
        order,
        vec!["image", "video", "audio", "document", "archive", "code", "other"]
    );

    // largest: sort DESC, 10 maks, fileSize = number (bukan string).
    let largest = v["data"]["largest"].as_array().unwrap();
    assert_eq!(largest.len(), 3);
    let ids: Vec<&str> = largest.iter().map(|f| f["id"].as_str().unwrap()).collect();
    assert_eq!(ids, vec!["f-img", "f-zip", "f-pdf"]);
    assert_eq!(largest[0]["fileSize"], serde_json::json!(1000));
    assert!(
        largest[0]["fileSize"].is_number(),
        "fileSize = Number, bukan string"
    );
    let lkeys: Vec<&str> = largest[0]
        .as_object()
        .unwrap()
        .keys()
        .map(|k| k.as_str())
        .collect();
    assert_eq!(
        lkeys,
        vec!["id", "name", "mimeType", "fileSize", "updatedAt"]
    );
    // updatedAt ala Prisma: `Z`, 3 digit ms.
    let updated = largest[0]["updatedAt"].as_str().unwrap();
    assert!(
        updated.ends_with('Z') && updated.contains("."),
        "updatedAt harus ISO ala toISOString(): {updated}"
    );

    // storageLimit = 0 → fallback 5 GB.
    let (_, v) = get_json(&app, "/api/files/storage-stats", Some(&t0)).await;
    assert_eq!(
        v["data"]["limit"],
        serde_json::json!(5_368_709_120i64),
        "Number(0) || 5GB"
    );

    // storageLimit custom → dipakai: percent = Math.round(10/1000*100) = 1.
    let (_, v) = get_json(&app, "/api/files/storage-stats", Some(&t9)).await;
    assert_eq!(v["data"]["limit"], serde_json::json!(1000));
    assert_eq!(v["data"]["percent"], serde_json::json!(1));
    assert_eq!(v["data"]["totalSize"], serde_json::json!(10));

    // Tanpa sesi → 401.
    let (st, v) = get_json(&app, "/api/files/storage-stats", None).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
    assert_eq!(
        v,
        serde_json::json!({ "success": false, "error": "Unauthorized" })
    );

    let _ = std::fs::remove_file(&db_path);
}

#[tokio::test]
async fn activity_flow() {
    let db_path = std::env::temp_dir().join(format!(
        "ravaa-drive-test-activity-{}.db",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&db_path);
    let pool = db::connect(&db_path).await.expect("buka db");

    insert_user(
        &pool,
        "admin-1",
        "admin@ravaa.local",
        "admin",
        5_368_709_120,
    )
    .await;
    insert_user(&pool, "alice-1", "alice@ravaa.local", "user", 5_368_709_120).await;
    insert_user(&pool, "bob-1", "bob@ravaa.local", "user", 5_368_709_120).await;

    // Alice: 120 baris (untuk uji default 50 & cap 100) — baris pertama
    // targetType=file/targetId=special-id, sisanya folder. createdAt menurun
    // bila diurutkan desc (menit naik per baris).
    for i in 0..120 {
        let (tt, tid) = if i == 0 {
            ("file", Some("special-id"))
        } else {
            ("folder", None)
        };
        let created = format!("2026-12-01T{:02}:{:02}:00.000+00:00", i / 60, i % 60);
        sqlx::query(
            "INSERT INTO Activity (id, userId, action, targetType, targetId, targetName, details, createdAt) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(format!("act-a-{i}"))
        .bind("alice-1")
        .bind("upload")
        .bind(tt)
        .bind(tid)
        .bind(Some(format!("tgt-{i}")))
        .bind(Some(format!("{{\"n\":{i}}}")))
        .bind(&created)
        .execute(&pool)
        .await
        .expect("insert activity alice");
    }
    // Bob: 5 baris fileType.
    for i in 0..5 {
        sqlx::query(
            "INSERT INTO Activity (id, userId, action, targetType, targetId, targetName, details, createdAt) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(format!("act-b-{i}"))
        .bind("bob-1")
        .bind("share")
        .bind("file")
        .bind(Some(format!("tgt-b-{i}")))
        .bind(Some(format!("b{i}.txt")))
        .bind(None::<String>)
        .bind(format!("2026-11-01T00:0{i}:00.000+00:00"))
        .execute(&pool)
        .await
        .expect("insert activity bob");
    }

    let app = build_app(AppState::new(Arc::new(test_config(db_path.clone())), pool));
    let t_admin = login(&app, "admin@ravaa.local", "secret123").await;
    let t_alice = login(&app, "alice@ravaa.local", "secret123").await;
    let t_bob = login(&app, "bob@ravaa.local", "secret123").await;

    // Default: `parseInt("50")` → 50 baris terbaru (dari 125 milik semua).
    let (st, v) = get_json(&app, "/api/activity", Some(&t_admin)).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let acts = v["data"]["activities"].as_array().unwrap();
    assert_eq!(acts.len(), 50, "default limit 50");
    // Urutan key per baris = urutan kolom schema.prisma + user di akhir.
    assert_eq!(
        keys(&acts[0]),
        vec![
            "id",
            "userId",
            "action",
            "targetType",
            "targetId",
            "targetName",
            "details",
            "createdAt",
            "user",
        ]
    );
    assert_eq!(
        keys(&acts[0]["user"]),
        vec!["email", "fullName"],
        "include user {{ email, fullName }}"
    );
    // createdAt ISO ala Prisma (Z).
    let created = acts[0]["createdAt"].as_str().unwrap();
    assert!(created.ends_with('Z'), "createdAt harus Z: {created}");
    // Descending (baris terbaru dulu — alice 11:59 > bob 11-01).
    assert_eq!(acts[0]["userId"].as_str().unwrap(), "alice-1");
    // details = string JSON (bukan objek).
    assert!(acts[0]["details"].is_string());

    // Cap 100: limit=999 → min(999,100).
    let (_, v) = get_json(&app, "/api/activity?limit=999", Some(&t_admin)).await;
    assert_eq!(
        v["data"]["activities"].as_array().unwrap().len(),
        100,
        "cap 100"
    );

    // limit=0 → 0 baris.
    let (_, v) = get_json(&app, "/api/activity?limit=0", Some(&t_admin)).await;
    assert_eq!(v["data"]["activities"].as_array().unwrap().len(), 0);

    // NaN → 500 "Internal server error" (empiris).
    let (st, v) = get_json(&app, "/api/activity?limit=abc", Some(&t_admin)).await;
    assert_eq!(st, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(
        v,
        serde_json::json!({ "success": false, "error": "Internal server error" })
    );

    // Negatif → |n| sebagai LIMIT (empiris: -3 → 3 baris).
    let (_, v) = get_json(&app, "/api/activity?limit=-3", Some(&t_admin)).await;
    assert_eq!(v["data"]["activities"].as_array().unwrap().len(), 3);

    // parseInt tanpa radix: "0x10" → 16.
    let (_, v) = get_json(&app, "/api/activity?limit=0x10", Some(&t_admin)).await;
    assert_eq!(v["data"]["activities"].as_array().unwrap().len(), 16);

    // Filter targetType: file = 1 (alice) + 5 (bob).
    let (_, v) = get_json(&app, "/api/activity?targetType=file", Some(&t_admin)).await;
    assert_eq!(v["data"]["activities"].as_array().unwrap().len(), 6);

    // Filter targetId.
    let (_, v) = get_json(&app, "/api/activity?targetId=special-id", Some(&t_admin)).await;
    let acts = v["data"]["activities"].as_array().unwrap();
    assert_eq!(acts.len(), 1);
    assert_eq!(acts[0]["id"].as_str().unwrap(), "act-a-0");

    // Non-admin hanya melihat miliknya sendiri (tanpa limit → 50 dari 120).
    let (_, v) = get_json(&app, "/api/activity", Some(&t_alice)).await;
    let acts = v["data"]["activities"].as_array().unwrap();
    assert_eq!(acts.len(), 50);
    assert!(acts
        .iter()
        .all(|a| a["userId"] == serde_json::json!("alice-1")));

    // Bob (5 baris) dengan cap → hanya miliknya.
    let (_, v) = get_json(&app, "/api/activity?limit=999", Some(&t_bob)).await;
    let acts = v["data"]["activities"].as_array().unwrap();
    assert_eq!(acts.len(), 5);
    assert!(acts
        .iter()
        .all(|a| a["userId"] == serde_json::json!("bob-1")));
    // targetId filter lintas user tetap dibatasi kepemilikan.
    let (_, v) = get_json(&app, "/api/activity?targetId=special-id", Some(&t_bob)).await;
    assert_eq!(v["data"]["activities"].as_array().unwrap().len(), 0);

    // Tanpa sesi → 401.
    let (st, v) = get_json(&app, "/api/activity", None).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
    assert_eq!(
        v,
        serde_json::json!({ "success": false, "error": "Unauthorized" })
    );

    let _ = std::fs::remove_file(&db_path);
}
