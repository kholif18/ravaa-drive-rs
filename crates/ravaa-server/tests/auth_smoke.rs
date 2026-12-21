#![cfg(not(feature = "postgres"))]
//! Integration test Fase 1: alur auth lengkap lewat router sungguhan
//! (health → 401 guard → login gagal/benar → cookie → /me → 404 API).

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

#[tokio::test]
async fn auth_flow() {
    let db_path =
        std::env::temp_dir().join(format!("ravaa-drive-test-auth-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&db_path);
    let pool = db::sqlite::connect(&db_path).await.expect("buka db");

    let hash = bcrypt::hash("secret123", 12).unwrap();
    sqlx::query(
        "INSERT INTO User (id, email, password, fullName, role, storageLimit, storageUsed, isActive, createdAt, updatedAt) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind("user-test-1")
    .bind("test@ravaa.local")
    .bind(&hash)
    .bind("Tester")
    .bind("user")
    .bind(5_368_709_120i64)
    .bind(0i64)
    .bind(true)
    .bind(crate::db::prisma_now())
    .bind(crate::db::prisma_now())
    .execute(&pool)
    .await
    .expect("insert user uji");

    let app = build_app(AppState::new(Arc::new(test_config(db_path.clone())), pool));

    // 1. health publik
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/health")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let v = body_json(res).await;
    assert_eq!(v["success"], true);
    assert_eq!(v["data"]["status"], "ok");
    assert_eq!(v["data"]["app"], "ravaa-drive");

    // 2. /me tanpa sesi → 401 persis seperti middleware.ts lama
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/auth/me")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    let v = body_json(res).await;
    assert_eq!(v["success"], false);
    assert_eq!(v["error"], "Unauthorized");

    // 3. login password salah → 401 + field password
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/login")
                .header(header::CONTENT_TYPE, "application/json")
                .body(json_body(serde_json::json!({
                    "email": "  TEST@ravaa.LOCAL ", "password": "salah"
                })))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    let v = body_json(res).await;
    assert_eq!(v["error"], "Password salah");
    assert_eq!(v["field"], "password");

    // 4. login benar (email di-trim+lowercase) → 200 + cookie httpOnly 7 hari
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/login")
                .header(header::CONTENT_TYPE, "application/json")
                .body(json_body(serde_json::json!({
                    "email": "  TEST@ravaa.LOCAL ", "password": "secret123"
                })))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let set_cookie = res
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .find(|v| v.to_str().unwrap().starts_with("token="))
        .expect("cookie token harus diset")
        .to_str()
        .unwrap()
        .to_string();
    assert!(set_cookie.contains("HttpOnly"));
    assert!(set_cookie.contains("Max-Age=604800"));
    let token = set_cookie
        .trim_start_matches("token=")
        .split(';')
        .next()
        .unwrap()
        .to_string();
    let v = body_json(res).await;
    assert_eq!(v["success"], true);
    assert_eq!(v["user"]["email"], "test@ravaa.local");

    // 5. /me dengan cookie → user sesi (BigInt sebagai string)
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/auth/me")
                .header(header::COOKIE, format!("token={token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let v = body_json(res).await;
    assert_eq!(v["data"]["user"]["id"], "user-test-1");
    assert_eq!(v["data"]["user"]["storageLimit"], "5368709120");

    // 6. /me dengan Bearer juga jalan (klien Android)
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/auth/me")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    // 7. rute /api tak dikenal → 404 JSON (bukan index.html)
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/tidak-ada")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    let v = body_json(res).await;
    assert_eq!(v["success"], false);

    // 8. logout → cookie dihapus
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/logout")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let cleared = res
        .headers()
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert!(cleared.starts_with("token=;"));
    assert!(cleared.contains("Max-Age=0"));

    // 9. token JWT yang sudah ditandatangani tetap valid lintas-app
    let claims = ravaa_server::auth::jwt::verify(b"test-secret-test-secret-test-secret", &token)
        .expect("jwt verify kompatibel jose");
    assert_eq!(claims.id, "user-test-1");

    let _ = std::fs::remove_file(&db_path);
}
