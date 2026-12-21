#![cfg(not(feature = "postgres"))]
//! Integration test batch 11 bagian 2: `storage-locations` (+ move) dan
//! `plugins` admin. Mirror route lama: gate401, pesan validasi400,
//! lokasi default dulu, migrasi copy-verifikasi-then-update-then-unlink.

use axum::{
    body::{to_bytes, Body},
    http::{header, Method, Request, StatusCode},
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
        .method(method.parse::<Method>().unwrap())
        .uri(uri);
    if let Some(t) = token {
        rb = rb.header(header::COOKIE, format!("token={t}"));
    }
    let has_body = body.is_some();
    let body = body.map(json_body).unwrap_or_else(Body::empty);
    if has_body {
        rb = rb.header(header::CONTENT_TYPE, "application/json");
    }
    let res = app.clone().oneshot(rb.body(body).unwrap()).await.unwrap();
    let status = res.status();
    (status, body_json(res).await)
}

async fn insert_user(pool: &sqlx::SqlitePool, id: &str, email: &str, role: &str) {
    let hash = bcrypt::hash("secret123", 12).unwrap();
    sqlx::query(
        "INSERT INTO User (id, email, password, fullName, role, storageLimit, storageUsed, isActive, createdAt, updatedAt) \
         VALUES (?, ?, ?, ?, ?, 5368709120, 0, 1, ?, ?)",
    )
    .bind(id)
    .bind(email)
    .bind(&hash)
    .bind(id)
    .bind(role)
    .bind("2026-01-01T00:00:00.000+00:00")
    .bind("2026-01-01T00:00:00.000+00:00")
    .execute(pool)
    .await
    .expect("insert user");
}

async fn tmp_db(tag: &str) -> (PathBuf, sqlx::SqlitePool) {
    let pid = std::process::id();
    let db_path = std::env::temp_dir().join(format!("ravaa-astor-{tag}-{pid}.db"));
    let _ = std::fs::remove_file(&db_path);
    let pool = db::connect(&db_path).await.expect("buka db");
    (db_path, pool)
}

fn workdir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("ravaa-astor-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

// ── storage-locations ───────────────────────────────────────────────────

#[tokio::test]
async fn locations_flow() {
    let (db_path, pool) = tmp_db("loc").await;
    insert_user(&pool, "admL", "adml@ravaa.local", "admin").await;
    insert_user(&pool, "usrL", "usrl@ravaa.local", "user").await;

    let work = workdir("loc");
    let upload = work.join("default-uploads");
    std::fs::create_dir_all(&upload).unwrap();
    let extra = work.join("extra-disk");
    std::fs::create_dir_all(&extra).unwrap();

    let app = build_app(AppState::new(
        Arc::new(test_config(db_path.clone(), upload.clone())),
        pool.clone(),
    ));
    let admin = login(&app, "adml@ravaa.local", "secret123").await;
    let user = login(&app, "usrl@ravaa.local", "secret123").await;

    // Gate → 401 "Unauthorized" (bukan 403).
    let (st, v) = req(
        &app,
        "GET",
        "/api/admin/storage-locations",
        Some(&user),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::UNAUTHORIZED, "{v}");
    assert_eq!(v["error"], "Unauthorized");

    // GET — default dulu, shape lengkap; mounts = array.
    let (st, v) = req(
        &app,
        "GET",
        "/api/admin/storage-locations",
        Some(&admin),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let locations = v["data"]["locations"].as_array().unwrap();
    assert!(
        locations[0]["id"] == "default" && locations[0]["isDefault"] == true,
        "{v}"
    );
    for k in [
        "path",
        "enabled",
        "writable",
        "exists",
        "fileCount",
        "total",
        "used",
        "free",
        "percentUsed",
    ] {
        assert!(locations[0].get(k).is_some(), "kunci hilang {k}: {v}");
    }
    assert!(v["data"]["mounts"].is_array(), "{v}");

    // POST — validasi.
    let (st, v) = req(
        &app,
        "POST",
        "/api/admin/storage-locations",
        Some(&admin),
        Some(json!({})),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"], "Path is required");
    let (st, v) = req(
        &app,
        "POST",
        "/api/admin/storage-locations",
        Some(&admin),
        Some(json!({ "path": upload.to_string_lossy() })),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"], "That is the default storage location");
    let (st, v) = req(
        &app,
        "POST",
        "/api/admin/storage-locations",
        Some(&admin),
        Some(json!({ "path": work.join("tak-ada").to_string_lossy() })),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"], "Path is not a directory");

    // POST sukses → id loc_*.
    let (st, v) = req(
        &app,
        "POST",
        "/api/admin/storage-locations",
        Some(&admin),
        Some(json!({ "path": extra.to_string_lossy() })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let loc_id = v["data"]["location"]["id"].as_str().unwrap().to_string();
    assert!(loc_id.starts_with("loc_"), "{v}");
    assert_eq!(v["data"]["location"]["enabled"], true);

    // Duplikat → 400.
    let (st, v) = req(
        &app,
        "POST",
        "/api/admin/storage-locations",
        Some(&admin),
        Some(json!({ "path": extra.to_string_lossy() })),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"], "That location is already registered");

    // PATCH — defaultEnabled wajib boolean.
    let (st, v) = req(
        &app,
        "PATCH",
        "/api/admin/storage-locations",
        Some(&admin),
        Some(json!({ "defaultEnabled": "yes" })),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"], "defaultEnabled must be a boolean");
    let (st, v) = req(
        &app,
        "PATCH",
        "/api/admin/storage-locations",
        Some(&admin),
        Some(json!({ "defaultEnabled": false })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["defaultEnabled"], false);
    let (st, v) = req(
        &app,
        "GET",
        "/api/admin/storage-locations",
        Some(&admin),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(
        v["data"]["locations"][0]["enabled"], false,
        "default mati: {v}"
    );
    // Nyalakan lagi.
    let (st, _) = req(
        &app,
        "PATCH",
        "/api/admin/storage-locations",
        Some(&admin),
        Some(json!({ "defaultEnabled": true })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    // DELETE — validasi berjenjang.
    let (st, v) = req(
        &app,
        "DELETE",
        "/api/admin/storage-locations",
        Some(&admin),
        Some(json!({})),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"], "id is required");
    let (st, v) = req(
        &app,
        "DELETE",
        "/api/admin/storage-locations",
        Some(&admin),
        Some(json!({ "id": "default" })),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"], "The default location cannot be removed");
    let (st, v) = req(
        &app,
        "DELETE",
        "/api/admin/storage-locations",
        Some(&admin),
        Some(json!({ "id": "loc_hilang" })),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"], "Location not found");

    // Masih ada file → ditolak.
    sqlx::query(
        "INSERT INTO File (id, name, filePath, fileSize, mimeType, ownerId, isTrashed, storageLocation, createdAt, updatedAt) \
         VALUES ('fL1', 'x.txt', 'uploads/x.txt', 1, 'text/plain', 'usrL', 0, ?, ?, ?)",
    )
    .bind(&loc_id)
    .bind("2026-01-01T00:00:00.000+00:00")
    .bind("2026-01-01T00:00:00.000+00:00")
    .execute(&pool)
    .await
    .unwrap();
    let (st, v) = req(
        &app,
        "DELETE",
        "/api/admin/storage-locations",
        Some(&admin),
        Some(json!({ "id": loc_id })),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(
        v["error"], "Cannot remove — 1 file(s) and 0 version(s) still stored there",
        "{v}"
    );

    // user biasa → 401.
    let (st, _) = req(
        &app,
        "DELETE",
        "/api/admin/storage-locations",
        Some(&user),
        Some(json!({ "id": loc_id })),
    )
    .await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    // Bersihkan baris → sukses.
    sqlx::query("DELETE FROM File WHERE id = 'fL1'")
        .execute(&pool)
        .await
        .unwrap();
    let (st, v) = req(
        &app,
        "DELETE",
        "/api/admin/storage-locations",
        Some(&admin),
        Some(json!({ "id": loc_id })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v, json!({ "success": true, "data": { "removed": true } }));
    let (st, v) = req(
        &app,
        "GET",
        "/api/admin/storage-locations",
        Some(&admin),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let ids: Vec<&str> = v["data"]["locations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec!["default"], "loc terhapus: {v}");

    let _ = std::fs::remove_dir_all(&work);
}

// ── move ────────────────────────────────────────────────────────────────

#[tokio::test]
async fn move_flow() {
    let (db_path, pool) = tmp_db("move").await;
    insert_user(&pool, "admM", "admm@ravaa.local", "admin").await;

    let work = workdir("move");
    let upload = work.join("default-uploads");
    let src = work.join("src-disk");
    let dst = work.join("dst-disk");
    let empty = work.join("empty-disk");
    for d in [&upload, &src, &dst, &empty] {
        std::fs::create_dir_all(d).unwrap();
    }

    // Config: loc-src, loc-dst, loc-same (path = src), loc-empty.
    let config = json!([
        { "id": "loc-src", "path": src.to_string_lossy(), "enabled": true },
        { "id": "loc-dst", "path": dst.to_string_lossy(), "enabled": true },
        { "id": "loc-same", "path": src.to_string_lossy(), "enabled": true },
        { "id": "loc-empty", "path": empty.to_string_lossy(), "enabled": true },
    ]);
    sqlx::query(
        "INSERT INTO AppSettings (id, key, value, updatedAt) VALUES ('sl1', 'storage_locations', ?, ?)",
    )
    .bind(serde_json::to_string(&config).unwrap())
    .bind("2026-01-01T00:00:00.000+00:00")
    .execute(&pool)
    .await
    .unwrap();

    // Bytes + baris: 1 file & 1 versi di loc-src.
    std::fs::create_dir_all(src.join("uploads")).unwrap();
    std::fs::create_dir_all(src.join("versions")).unwrap();
    std::fs::write(src.join("uploads/mvf1.txt"), b"isi-file-pindah").unwrap();
    std::fs::write(src.join("versions/mvv1.txt"), b"isi-versi-pindah").unwrap();
    sqlx::query(
        "INSERT INTO File (id, name, filePath, fileSize, mimeType, ownerId, isTrashed, storageLocation, createdAt, updatedAt) \
         VALUES ('mvf1', 'mvf1.txt', 'uploads/mvf1.txt', 15, 'text/plain', 'admM', 0, 'loc-src', ?, ?)",
    )
    .bind("2026-01-01T00:00:00.000+00:00")
    .bind("2026-01-01T00:00:00.000+00:00")
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO FileVersion (id, fileId, filePath, storageLocation, fileSize, mimeType, createdAt) \
         VALUES ('mvv1', 'mvf1', 'versions/mvv1.txt', 'loc-src', 16, 'text/plain', ?)",
    )
    .bind("2026-01-01T00:00:00.000+00:00")
    .execute(&pool)
    .await
    .unwrap();

    let app = build_app(AppState::new(
        Arc::new(test_config(db_path.clone(), upload.clone())),
        pool.clone(),
    ));
    let admin = login(&app, "admm@ravaa.local", "secret123").await;

    // Validasi berjenjang.
    let cases: Vec<(Value, &str)> = vec![
        (json!({ "fromId": "" }), "fromId and toId are required"),
        (
            json!({ "fromId": "default", "toId": "loc-dst" }),
            "The default location cannot be the source",
        ),
        (
            json!({ "fromId": "loc-src", "toId": "loc-src" }),
            "Source and target are the same location",
        ),
        (
            json!({ "fromId": "loc_hilang", "toId": "loc-dst" }),
            "Source location \"loc_hilang\" is not registered or enabled",
        ),
        (
            json!({ "fromId": "loc-src", "toId": "loc_hilang" }),
            "Target location \"loc_hilang\" is not registered or enabled",
        ),
        (
            json!({ "fromId": "loc-src", "toId": "loc-same" }),
            "Source and target are the same directory",
        ),
        (
            json!({ "fromId": "loc-empty", "toId": "loc-dst" }),
            "There are no files on this location to move",
        ),
    ];
    for (body, expect) in cases {
        let (st, v) = req(
            &app,
            "POST",
            "/api/admin/storage-locations/move",
            Some(&admin),
            Some(body.clone()),
        )
        .await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "{body} → {v}");
        assert_eq!(v["error"], expect, "{body} → {v}");
    }

    // user biasa → 401.
    insert_user(&pool, "usrM", "usmm@ravaa.local", "user").await;
    let user = login(&app, "usmm@ravaa.local", "secret123").await;
    let (st, _) = req(
        &app,
        "POST",
        "/api/admin/storage-locations/move",
        Some(&user),
        Some(json!({ "fromId": "loc-src", "toId": "loc-dst" })),
    )
    .await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    // Migrasi nyata: loc-src → loc-dst.
    let (st, v) = req(
        &app,
        "POST",
        "/api/admin/storage-locations/move",
        Some(&admin),
        Some(json!({ "fromId": "loc-src", "toId": "loc-dst" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let data = &v["data"];
    assert_eq!(data["fromId"], "loc-src");
    assert_eq!(data["toId"], "loc-dst");
    assert_eq!(data["movedFiles"], 1, "{v}");
    assert_eq!(data["movedVersions"], 1, "{v}");

    // Bytes pindah, sumber terhapus.
    assert_eq!(
        std::fs::read(dst.join("uploads/mvf1.txt")).unwrap(),
        b"isi-file-pindah"
    );
    assert_eq!(
        std::fs::read(dst.join("versions/mvv1.txt")).unwrap(),
        b"isi-versi-pindah"
    );
    assert!(
        !src.join("uploads/mvf1.txt").exists(),
        "bytes sumber masih ada"
    );
    assert!(
        !src.join("versions/mvv1.txt").exists(),
        "bytes versi sumber masih ada"
    );

    // Baris DB menunjuk lokasi baru.
    let loc: Option<String> = sqlx::query("SELECT storageLocation FROM File WHERE id = 'mvf1'")
        .fetch_one(&pool)
        .await
        .unwrap()
        .get("storageLocation");
    assert_eq!(loc.as_deref(), Some("loc-dst"));
    let loc: Option<String> =
        sqlx::query("SELECT storageLocation FROM FileVersion WHERE id = 'mvv1'")
            .fetch_one(&pool)
            .await
            .unwrap()
            .get("storageLocation");
    assert_eq!(loc.as_deref(), Some("loc-dst"));

    // Sumber dikembalikan enabled=true (finally).
    let cfg: String =
        sqlx::query("SELECT value FROM AppSettings WHERE \"key\" = 'storage_locations'")
            .fetch_one(&pool)
            .await
            .unwrap()
            .get("value");
    let parsed: Value = serde_json::from_str(&cfg).unwrap();
    let src_entry = parsed
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["id"] == "loc-src")
        .unwrap();
    assert_eq!(src_entry["enabled"], true, "finally harus restore: {cfg}");

    // Pindah ke default → storageLocation NULL, bytes di upload_dir.
    let (st, v) = req(
        &app,
        "POST",
        "/api/admin/storage-locations/move",
        Some(&admin),
        Some(json!({ "fromId": "loc-dst", "toId": "default" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["movedFiles"], 1, "{v}");
    let loc: Option<String> = sqlx::query("SELECT storageLocation FROM File WHERE id = 'mvf1'")
        .fetch_one(&pool)
        .await
        .unwrap()
        .get("storageLocation");
    assert!(loc.is_none(), "ke default → NULL: {loc:?}");
    assert_eq!(
        std::fs::read(upload.join("uploads/mvf1.txt")).unwrap(),
        b"isi-file-pindah"
    );
    assert!(!dst.join("uploads/mvf1.txt").exists());

    let _ = std::fs::remove_dir_all(&work);
}

// ── plugins ─────────────────────────────────────────────────────────────

#[tokio::test]
async fn plugins_flow() {
    let (db_path, pool) = tmp_db("plug").await;
    insert_user(&pool, "admP", "admp@ravaa.local", "admin").await;
    insert_user(&pool, "usrP", "usrp@ravaa.local", "user").await;

    let upload = workdir("plug");
    let app = build_app(AppState::new(
        Arc::new(test_config(db_path.clone(), upload.clone())),
        pool.clone(),
    ));
    let admin = login(&app, "admp@ravaa.local", "secret123").await;
    let user = login(&app, "usrp@ravaa.local", "secret123").await;

    // Gate → 401.
    let (st, v) = req(&app, "GET", "/api/admin/plugins", Some(&user), None).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED, "{v}");
    assert_eq!(v["error"], "Unauthorized");

    // Manifest uji di <cwd>/plugins (cwd test = root paket).
    let plug_dir = std::path::Path::new("plugins");
    let _ = std::fs::remove_dir_all(plug_dir);
    std::fs::create_dir_all(plug_dir.join("testplugin")).unwrap();
    std::fs::write(
        plug_dir.join("testplugin/manifest.json"),
        r#"{ "id": "testplugin", "name": "Test Plugin", "version": "2.0.0",
            "description": "uji", "author": "ravaa" }"#,
    )
    .unwrap();

    // GET — 1 plugin; `category` absen dari manifest → tak muncul.
    let (st, v) = req(&app, "GET", "/api/admin/plugins", Some(&admin), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let plugins = v["data"]["plugins"].as_array().unwrap();
    assert_eq!(plugins.len(), 1, "{v}");
    let p = &plugins[0];
    assert_eq!(p["id"], "testplugin");
    assert_eq!(p["name"], "Test Plugin");
    assert_eq!(p["version"], "2.0.0");
    assert_eq!(p["author"], "ravaa");
    assert!(p.get("category").is_none(), "kunci absen harus hilang: {p}");
    assert_eq!(p["enabled"], false, "{p}");
    assert_eq!(
        v["data"]["stats"],
        json!({ "total": 1, "enabled": 0, "disabled": 1 }),
        "{v}"
    );

    // PATCH validasi.
    let (st, v) = req(
        &app,
        "PATCH",
        "/api/admin/plugins",
        Some(&admin),
        Some(json!({ "enabled": true })),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"], "Invalid request");
    let (st, v) = req(
        &app,
        "PATCH",
        "/api/admin/plugins",
        Some(&admin),
        Some(json!({ "pluginId": "" })),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"], "Invalid request");
    let (st, v) = req(
        &app,
        "PATCH",
        "/api/admin/plugins",
        Some(&admin),
        Some(json!({ "pluginId": "x" })),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"], "Invalid request");

    // Enable → list + stats berubah.
    let (st, v) = req(
        &app,
        "PATCH",
        "/api/admin/plugins",
        Some(&admin),
        Some(json!({ "pluginId": "testplugin", "enabled": true })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["enabledPlugins"], json!(["testplugin"]), "{v}");
    let (st, v) = req(&app, "GET", "/api/admin/plugins", Some(&admin), None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["data"]["plugins"][0]["enabled"], true, "{v}");
    assert_eq!(v["data"]["stats"]["enabled"], 1, "{v}");

    // Disable → kembali kosong.
    let (st, v) = req(
        &app,
        "PATCH",
        "/api/admin/plugins",
        Some(&admin),
        Some(json!({ "pluginId": "testplugin", "enabled": false })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["enabledPlugins"], json!([]), "{v}");

    // user biasa → 401.
    let (st, _) = req(
        &app,
        "PATCH",
        "/api/admin/plugins",
        Some(&user),
        Some(json!({ "pluginId": "x", "enabled": true })),
    )
    .await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    let _ = std::fs::remove_dir_all(plug_dir);
    let _ = std::fs::remove_dir_all(&upload);
}
