#![cfg(not(feature = "postgres"))]
//! Integration test batch 11: `app/api/admin/*` — users, settings, stats,
//! tokens. Mirror byte-match termasuk gate403 vs 401, status 201 create,
//! koersi Math.round/String, dan pesan error Indonesia/Inggris route lama.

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
        max_body_size: 1024 * 1024,
        db_max_connections: 4,
        cookie_secure_override: None,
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

/// Request generik (method + body opsional) → (status, JSON).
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

async fn insert_user(pool: &sqlx::SqlitePool, id: &str, email: &str, role: &str, created: &str) {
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
    .bind(created)
    .bind(created)
    .execute(pool)
    .await
    .expect("insert user");
}

async fn tmp_db(_tag: &str) -> (PathBuf, sqlx::SqlitePool) {
    let db_path = std::path::PathBuf::from(":memory:");
    let pool = db::connect(&db_path).await.expect("buka db");
    (db_path, pool)
}

// ── users ───────────────────────────────────────────────────────────────

#[tokio::test]
async fn users_flow() {
    let (db_path, pool) = tmp_db("users").await;
    insert_user(
        &pool,
        "adm1",
        "adm1@ravaa.local",
        "admin",
        "2026-01-01T00:00:00.000+00:00",
    )
    .await;
    insert_user(
        &pool,
        "usr1",
        "usr1@ravaa.local",
        "user",
        "2026-01-02T00:00:00.000+00:00",
    )
    .await;

    let upload = std::env::temp_dir().join(format!("ravaa-admin-uploads-{}", std::process::id()));
    let app = build_app(AppState::new(
        Arc::new(test_config(db_path.clone(), upload)),
        pool.clone(),
    ));
    let admin = login(&app, "adm1@ravaa.local", "secret123").await;
    let user = login(&app, "usr1@ravaa.local", "secret123").await;

    // Tanpa sesi → 401; user biasa → 403 "Forbidden".
    let (st, _) = req(&app, "GET", "/api/admin/users", None, None).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
    let (st, v) = req(&app, "GET", "/api/admin/users", Some(&user), None).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "{v}");
    assert_eq!(v["error"], "Forbidden");

    // GET list — shape select Prisma (BigInt → string, ISO, plugins []).
    let (st, v) = req(&app, "GET", "/api/admin/users", Some(&admin), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let users = v["data"]["users"].as_array().unwrap();
    assert_eq!(users.len(), 2, "{v}");
    let usr1 = users.iter().find(|u| u["id"] == "usr1").unwrap();
    assert_eq!(usr1["storageLimit"], "5368709120");
    assert_eq!(usr1["storageUsed"], "0");
    assert!(usr1["createdAt"].as_str().unwrap().contains('T'), "{usr1}");
    assert!(usr1["enabledPlugins"].is_array(), "{usr1}");

    // POST — validasi, 201, koersi Math.round, plugin create.
    let (st, v) = req(
        &app,
        "POST",
        "/api/admin/users",
        Some(&admin),
        Some(json!({ "email": "", "password": "x" })),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"], "Email dan password diperlukan");

    let (st, v) = req(
        &app,
        "POST",
        "/api/admin/users",
        Some(&admin),
        Some(json!({
            "email": "baru@ravaa.local",
            "fullName": "",
            "password": "password123",
            "role": "admin",
            "storageLimit": 12.6, // → Math.round(12.6) = 13? TIDAK — FE kirim byte.
            "enabledPlugins": ["notes", "tasks"]
        })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{v}");
    let created = &v["data"]["user"];
    let new_id = created["id"].as_str().unwrap().to_string();
    assert_eq!(created["email"], "baru@ravaa.local");
    assert_eq!(created["fullName"], Value::Null, "'' → null");
    assert_eq!(created["role"], "admin");
    assert_eq!(created["storageLimit"], "13", "Math.round(12.6)=13");
    assert_eq!(
        created["enabledPlugins"].as_array().unwrap().len(),
        2,
        "{created}"
    );
    assert_eq!(created["enabledPlugins"][0]["pluginId"], "notes");
    assert!(
        created["createdAt"].as_str().unwrap().contains('Z')
            || created["createdAt"].as_str().unwrap().contains('+'),
        "{created}"
    );

    // Hash password = bcrypt cost 12.
    let hash: String = sqlx::query("SELECT password FROM User WHERE id = ?")
        .bind(&new_id)
        .fetch_one(&pool)
        .await
        .unwrap()
        .get("password");
    assert!(
        hash.starts_with("$2b$12$") || hash.starts_with("$2a$12$"),
        "{hash}"
    );
    assert!(bcrypt::verify("password123", &hash).unwrap());

    // Duplikat → 409.
    let (st, v) = req(
        &app,
        "POST",
        "/api/admin/users",
        Some(&admin),
        Some(json!({ "email": "baru@ravaa.local", "password": "x" })),
    )
    .await;
    assert_eq!(st, StatusCode::CONFLICT, "{v}");
    assert_eq!(v["error"], "Email sudah digunakan");

    // GET by id — ada / tidak ada.
    let (st, v) = req(
        &app,
        "GET",
        &format!("/api/admin/users/{new_id}"),
        Some(&admin),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["user"]["email"], "baru@ravaa.local");
    let (st, v) = req(&app, "GET", "/api/admin/users/nope", Some(&admin), None).await;
    assert_eq!(st, StatusCode::NOT_FOUND, "{v}");
    assert_eq!(v["error"], "User tidak ditemukan");

    // PATCH — role, storageLimit (Math.round), password, plugin sync.
    let (st, v) = req(
        &app,
        "PATCH",
        &format!("/api/admin/users/{new_id}"),
        Some(&admin),
        Some(json!({
            "role": "user",
            "storageLimit": 7.4,
            "password": "gantibanget",
            "enabledPlugins": ["photos"]
        })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let upd = &v["data"]["user"];
    assert_eq!(upd["role"], "user");
    assert_eq!(upd["storageLimit"], "7", "Math.round(7.4)=7");
    assert_eq!(upd["enabledPlugins"].as_array().unwrap().len(), 1, "{upd}");
    assert_eq!(upd["enabledPlugins"][0]["pluginId"], "photos");
    let hash: String = sqlx::query("SELECT password FROM User WHERE id = ?")
        .bind(&new_id)
        .fetch_one(&pool)
        .await
        .unwrap()
        .get("password");
    assert!(bcrypt::verify("gantibanget", &hash).unwrap());

    // PATCH id tak ada → 404 (P2025).
    let (st, v) = req(
        &app,
        "PATCH",
        "/api/admin/users/nope",
        Some(&admin),
        Some(json!({ "role": "user" })),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND, "{v}");
    assert_eq!(v["error"], "User tidak ditemukan");

    // PATCH email bentrok → 500 (bukan 409 — quirk lama).
    let (st, v) = req(
        &app,
        "PATCH",
        &format!("/api/admin/users/{new_id}"),
        Some(&admin),
        Some(json!({ "email": "usr1@ravaa.local" })),
    )
    .await;
    assert_eq!(st, StatusCode::INTERNAL_SERVER_ERROR, "{v}");
    assert_eq!(v["error"], "Internal server error");

    // DELETE self → 400; tak ada → 404; sukses → {success:true}.
    let (st, v) = req(&app, "DELETE", "/api/admin/users/adm1", Some(&admin), None).await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"], "Tidak dapat menghapus akun sendiri");
    let (st, v) = req(&app, "DELETE", "/api/admin/users/nope", Some(&admin), None).await;
    assert_eq!(st, StatusCode::NOT_FOUND, "{v}");
    assert_eq!(v["error"], "User tidak ditemukan");
    let (st, v) = req(
        &app,
        "DELETE",
        &format!("/api/admin/users/{new_id}"),
        Some(&admin),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v, json!({ "success": true }));

    // DELETE pengguna yang masih punya file → 409 pesan jelas (bukan 500):
    // FK RESTRICT File.ownerId menahan DELETE sampai datanya bersih.
    insert_user(
        &pool,
        "fk1",
        "fk1@ravaa.local",
        "user",
        "2026-01-01T00:00:00.000+00:00",
    )
    .await;
    let now = db::prisma_now();
    sqlx::query(
        "INSERT INTO File (id, name, folderId, ownerId, filePath, mimeType, fileSize, isStarred, isTrashed, createdAt, updatedAt) \
         VALUES ('fk-file', 'f.txt', NULL, 'fk1', 'fk1/f.txt', 'text/plain', 1, 0, 0, ?, ?)",
    )
    .bind(&now)
    .bind(&now)
    .execute(&pool)
    .await
    .expect("insert file fk1");
    let (st, v) = req(&app, "DELETE", "/api/admin/users/fk1", Some(&admin), None).await;
    assert_eq!(st, StatusCode::CONFLICT, "{v}");
    assert!(
        v["error"].as_str().unwrap().contains("masih memiliki data"),
        "{v}"
    );
    // Setelah file-nya dihapus, DELETE pengguna berhasil.
    sqlx::query("DELETE FROM File WHERE id = 'fk-file'")
        .execute(&pool)
        .await
        .unwrap();
    let (st, v) = req(&app, "DELETE", "/api/admin/users/fk1", Some(&admin), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");

    // user biasa tak bisa DELETE.
    let (st, v) = req(&app, "DELETE", "/api/admin/users/usr1", Some(&user), None).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "{v}");
}

// ── settings + stats ────────────────────────────────────────────────────

#[tokio::test]
async fn settings_and_stats() {
    let (db_path, pool) = tmp_db("settings").await;
    insert_user(
        &pool,
        "adm2",
        "adm2@ravaa.local",
        "admin",
        "2026-01-01T00:00:00.000+00:00",
    )
    .await;
    insert_user(
        &pool,
        "usr2",
        "usr2@ravaa.local",
        "user",
        "2026-01-02T00:00:00.000+00:00",
    )
    .await;

    let upload = std::env::temp_dir().join(format!("ravaa-admin-up2-{}", std::process::id()));
    std::fs::create_dir_all(&upload).unwrap();
    let app = build_app(AppState::new(
        Arc::new(test_config(db_path.clone(), upload)),
        pool.clone(),
    ));
    let admin = login(&app, "adm2@ravaa.local", "secret123").await;
    let user = login(&app, "usr2@ravaa.local", "secret123").await;

    // Gate: settings → 401 (bukan 403!).
    let (st, v) = req(&app, "GET", "/api/admin/settings", Some(&user), None).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED, "{v}");
    assert_eq!(v["error"], "Unauthorized");

    // GET — objek flat, kunci urut DEFAULTS.
    let (st, v) = req(&app, "GET", "/api/admin/settings", Some(&admin), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let data = v["data"].as_object().unwrap();
    let keys: Vec<&str> = data.keys().map(|s| s.as_str()).collect();
    assert_eq!(
        keys,
        vec![
            "maintenance_mode",
            "maintenance_block_shares",
            "default_storage_limit",
            "sync_mode",
            "sync_poll_interval",
            "file_version_retention",
            "google_oauth_client_id",
            "google_oauth_client_secret",
            "google_oauth_redirect_uri",
            "google_oauth_enabled",
            "google_oauth_configured",
        ],
        "{v}"
    );
    // Belum ada kredensial Google → configured false, secret kosong.
    assert_eq!(data["google_oauth_configured"], false, "{v}");
    // Redirect URI kosong di DB → GET menampilkan URI efektif dari APP_URL
    // (bukan localhost karangan UI).
    std::env::set_var("APP_URL", "https://drive.example.test");
    let (st, v) = req(&app, "GET", "/api/admin/settings", Some(&admin), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(
        v["data"]["google_oauth_redirect_uri"],
        "https://drive.example.test/api/calendar/google/callback",
        "{v}"
    );
    std::env::remove_var("APP_URL");
    assert_eq!(data["maintenance_mode"], "0");
    assert_eq!(data["default_storage_limit"], "5368709120");

    // PATCH — String() koersi number → "300".
    let (st, v) = req(
        &app,
        "PATCH",
        "/api/admin/settings",
        Some(&admin),
        Some(json!({ "maintenance_mode": "1", "sync_poll_interval": 300 })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["maintenance_mode"], "1");
    assert_eq!(v["data"]["sync_poll_interval"], "300", "String(300)");

    // PATCH tanpa kunci valid → 400; body number → TypeError → 500.
    let (st, v) = req(
        &app,
        "PATCH",
        "/api/admin/settings",
        Some(&admin),
        Some(json!({ "bogus": "1" })),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"], "No valid keys");
    let (st, v) = req(
        &app,
        "PATCH",
        "/api/admin/settings",
        Some(&admin),
        Some(json!(5)),
    )
    .await;
    assert_eq!(st, StatusCode::INTERNAL_SERVER_ERROR, "{v}");

    // Nilai tersimpan persist (baca ulang).
    let (st, v) = req(&app, "GET", "/api/admin/settings", Some(&admin), None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["data"]["maintenance_mode"], "1", "tersimpan: {v}");

    // Kredensial Google: tersimpan, terbaca client_id-nya, secret
    // dimasking, dan configured menjadi true (banner UI hijau).
    let (st, v) = req(
        &app,
        "PATCH",
        "/api/admin/settings",
        Some(&admin),
        Some(json!({
            "google_oauth_client_id": "cid-123.apps.googleusercontent.com",
            "google_oauth_client_secret": "shh-secret-value",
        })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    // Respons PATCH langsung memuat kunci Google + configured (secret dimasking).
    assert_eq!(
        v["data"]["google_oauth_configured"], true,
        "patch resp: {v}"
    );
    assert_eq!(v["data"]["google_oauth_client_secret"], "");
    let (st, v) = req(&app, "GET", "/api/admin/settings", Some(&admin), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(
        v["data"]["google_oauth_client_id"],
        "cid-123.apps.googleusercontent.com"
    );
    assert_eq!(
        v["data"]["google_oauth_client_secret"], "",
        "secret selalu dimasking"
    );
    assert_eq!(
        v["data"]["google_oauth_configured"], true,
        "configured setelah secret terisi: {v}"
    );

    // ── stats ──
    let (st, v) = req(&app, "GET", "/api/admin/stats", Some(&user), None).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "{v}");
    assert_eq!(v["error"], "Forbidden");

    let (st, v) = req(&app, "GET", "/api/admin/stats", Some(&admin), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let s = &v["data"]["stats"];
    for k in [
        "totalUsers",
        "activeUsers",
        "totalFiles",
        "totalFolders",
        "totalStorage",
        "totalSystemStorage",
        "totalStorageUsed",
        "totalShares",
        "uptimeSeconds",
    ] {
        assert!(s[k].is_number(), "bukan number: {k} = {}", s[k]);
    }
    assert_eq!(s["totalUsers"], 2, "{v}");
    assert_eq!(s["activeUsers"], 2, "{v}");
    assert_eq!(s["dbStatus"], "ok", "{v}");
    // hostStorage: object dgn mountPath (atau null bila statfs gagal).
    let hs = &s["hostStorage"];
    if !hs.is_null() {
        assert!(hs["mountPath"].is_string(), "{hs}");
        assert!(
            hs["total"].is_number() && hs["percentUsed"].is_number(),
            "{hs}"
        );
    }
    // totalStorage = Σ storageLimit user (number, bukan string).
    assert_eq!(s["totalStorage"], 2.0 * 5368709120.0, "{v}");
}

// ── tokens ──────────────────────────────────────────────────────────────

#[tokio::test]
async fn tokens_flow() {
    let (db_path, pool) = tmp_db("tokens").await;
    insert_user(
        &pool,
        "adm3",
        "adm3@ravaa.local",
        "admin",
        "2026-01-01T00:00:00.000+00:00",
    )
    .await;
    insert_user(
        &pool,
        "usr3",
        "usr3@ravaa.local",
        "user",
        "2026-01-02T00:00:00.000+00:00",
    )
    .await;

    let upload = std::env::temp_dir().join(format!("ravaa-admin-up3-{}", std::process::id()));
    let app = build_app(AppState::new(
        Arc::new(test_config(db_path.clone(), upload)),
        pool.clone(),
    ));
    let admin = login(&app, "adm3@ravaa.local", "secret123").await;
    let user = login(&app, "usr3@ravaa.local", "secret123").await;

    // Gate 403.
    let (st, v) = req(&app, "GET", "/api/admin/tokens", Some(&user), None).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "{v}");
    assert_eq!(v["error"], "Forbidden");

    // GET awal — kosong, tanpa key tokenHash.
    let (st, v) = req(&app, "GET", "/api/admin/tokens", Some(&admin), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert!(v["data"]["tokens"].as_array().unwrap().is_empty(), "{v}");

    // POST validasi.
    let (st, v) = req(
        &app,
        "POST",
        "/api/admin/tokens",
        Some(&admin),
        Some(json!({ "userId": "usr3" })),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"], "name and userId required");
    let (st, v) = req(
        &app,
        "POST",
        "/api/admin/tokens",
        Some(&admin),
        Some(json!({ "name": "HP", "userId": "nope" })),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND, "{v}");
    assert_eq!(v["error"], "User not found");

    // POST sukses — raw ravaa_+base64url(43), prefix 12, tanpa tokenHash.
    let (st, v) = req(
        &app,
        "POST",
        "/api/admin/tokens",
        Some(&admin),
        Some(json!({ "name": "Android - Redmi", "userId": "usr3" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let raw = v["data"]["token"].as_str().unwrap().to_string();
    assert!(raw.starts_with("ravaa_"), "{raw}");
    assert_eq!(raw.len(), 6 + 43, "base64url 32 byte = 43 char: {raw}");
    let tok = &v["data"]["apiToken"];
    assert_eq!(tok["prefix"], &raw[..12]);
    assert_eq!(tok["scopes"], "drive,notes,tasks,photos");
    assert!(tok.get("tokenHash").is_none(), "tanpa tokenHash: {tok}");
    assert!(tok.get("user").is_none(), "apiToken tanpa user: {tok}");
    assert_eq!(tok["revokedAt"], Value::Null);
    let token_id = tok["id"].as_str().unwrap().to_string();

    // SHA-256 raw tersimpan persis.
    use sha2::{Digest, Sha256};
    let expect = hex::encode(Sha256::digest(raw.as_bytes()));
    let stored: String = sqlx::query("SELECT tokenHash FROM ApiToken WHERE id = ?")
        .bind(&token_id)
        .fetch_one(&pool)
        .await
        .unwrap()
        .get("tokenHash");
    assert_eq!(stored, expect);

    // GET list — include user {email, fullName}, tanpa tokenHash.
    let (st, v) = req(&app, "GET", "/api/admin/tokens", Some(&admin), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let tokens = v["data"]["tokens"].as_array().unwrap();
    assert_eq!(tokens.len(), 1, "{v}");
    let t = &tokens[0];
    assert_eq!(t["user"]["email"], "usr3@ravaa.local");
    assert!(t.get("tokenHash").is_none(), "{t}");
    assert!(t["createdAt"].as_str().unwrap().contains('T'), "{t}");

    // DELETE — sukses lalu 404 "Not found".
    let (st, v) = req(
        &app,
        "DELETE",
        &format!("/api/admin/tokens/{token_id}"),
        Some(&admin),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v, json!({ "success": true }));
    // Route lama = `update` (baris tetap ada) → revoke ulang tetap sukses.
    let (st, v) = req(
        &app,
        "DELETE",
        &format!("/api/admin/tokens/{token_id}"),
        Some(&admin),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "revoke ulang: {v}");
    assert_eq!(v, json!({ "success": true }));
    // Id tak ada → P2025 → 404 "Not found".
    let (st, v) = req(&app, "DELETE", "/api/admin/tokens/nope", Some(&admin), None).await;
    assert_eq!(st, StatusCode::NOT_FOUND, "{v}");
    assert_eq!(v["error"], "Not found");

    // user biasa tak bisa DELETE.
    let (st, _) = req(&app, "DELETE", "/api/admin/tokens/x", Some(&user), None).await;
    assert_eq!(st, StatusCode::FORBIDDEN);
}
