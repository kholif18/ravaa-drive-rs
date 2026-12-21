#![cfg(not(feature = "postgres"))]
//! Integration test `GET/POST /api/groups` — mirror `app/api/groups/route.ts`.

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

async fn post_json(
    app: &axum::Router,
    uri: &str,
    token: &str,
    body: serde_json::Value,
) -> (StatusCode, serde_json::Value) {
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(uri)
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::COOKIE, format!("token={token}"))
                .body(json_body(body))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = res.status();
    (status, body_json(res).await)
}

async fn get_json(app: &axum::Router, uri: &str, token: &str) -> (StatusCode, serde_json::Value) {
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(uri)
                .header(header::COOKIE, format!("token={token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let status = res.status();
    (status, body_json(res).await)
}

#[tokio::test]
async fn groups_flow() {
    let id = std::process::id();
    let db_path = std::env::temp_dir().join(format!("ravaa-drive-test-groups-{id}.db"));
    let _ = std::fs::remove_file(&db_path);
    let pool = db::connect(&db_path).await.expect("buka db");

    let hash = bcrypt::hash("secret123", 12).unwrap();
    for (uid, email) in [
        ("owner-1", "owner@ravaa.local"),
        ("other-1", "other@ravaa.local"),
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
        .expect("insert user");
    }

    let state = AppState::new(Arc::new(test_config(db_path.clone())), pool.clone());
    let app = build_app(state);
    let t_owner = login(&app, "owner@ravaa.local", "secret123").await;
    let t_other = login(&app, "other@ravaa.local", "secret123").await;

    // ── 1. POST — trim + deskripsi; member pembuat = admin ──────────────
    let (st, v) = post_json(
        &app,
        "/api/groups",
        &t_owner,
        serde_json::json!({ "name": "  Keluarga Besar  ", "description": "Rumah" }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["success"], true);
    let g = &v["data"]["group"];
    let gid = g["id"].as_str().unwrap().to_string();
    assert_eq!(g["name"], "Keluarga Besar", "trim diterapkan");
    assert_eq!(g["description"], "Rumah");
    assert!(g["createdAt"].as_str().unwrap().ends_with('Z'), "ISO Z");
    assert_eq!(g["members"].as_array().unwrap().len(), 1);
    assert_eq!(g["members"][0]["role"], "admin");
    // POST include `members: true` — tanpa join user.
    assert!(g["members"][0].get("user").is_none());

    // ── 2. Nama kosong → 400; nama >50 → terpotong ─────────────────────
    let (st, v) = post_json(
        &app,
        "/api/groups",
        &t_owner,
        serde_json::json!({ "name": "   " }),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert_eq!(v["error"], "Name required");
    let long = "x".repeat(80);
    let (st, v) = post_json(
        &app,
        "/api/groups",
        &t_owner,
        serde_json::json!({ "name": long }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["group"]["name"].as_str().unwrap().len(), 50);

    // ── 3. Duplikat (setelah trim) → 409 ────────────────────────────────
    let (st, v) = post_json(
        &app,
        "/api/groups",
        &t_owner,
        serde_json::json!({ "name": "Keluarga Besar" }),
    )
    .await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(v["error"], "Group already exists");

    // ── 4. GET — hanya grup tempat user anggota; urutan createdAt DESC;
    //        members + user + _count ─────────────────────────────────────
    sqlx::query(
        "INSERT INTO GroupMember (id, groupId, userId, role, createdAt) \
         VALUES ('gm-x', ?, 'other-1', 'member', ?)",
    )
    .bind(&gid)
    .bind(db::prisma_now())
    .execute(&pool)
    .await
    .unwrap();

    let (st, v) = get_json(&app, "/api/groups", &t_other).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let groups = v["data"]["groups"].as_array().unwrap();
    assert_eq!(groups.len(), 1, "hanya grup dengan keanggotaan sendiri");
    assert_eq!(groups[0]["id"], gid);
    assert_eq!(groups[0]["_count"]["members"], 2);
    let members = groups[0]["members"].as_array().unwrap();
    assert_eq!(members.len(), 2);
    let with_user = members.iter().find(|m| m["userId"] == "other-1").unwrap();
    assert_eq!(with_user["user"]["email"], "other@ravaa.local");
    assert_eq!(with_user["user"]["fullName"], "other-1");
    assert_eq!(with_user["role"], "member");

    // Owner melihat 2 grup (Keluarga Besar + potongan 50 char).
    let (st, v) = get_json(&app, "/api/groups", &t_owner).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["data"]["groups"].as_array().unwrap().len(), 2);

    // ── 5. Tanpa sesi → 401 (guard middleware) ──────────────────────────
    let res = app
        .oneshot(
            Request::builder()
                .uri("/api/groups")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

    let _ = std::fs::remove_file(&db_path);
}
