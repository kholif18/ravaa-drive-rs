#![cfg(not(feature = "postgres"))]
//! Smoke test Kalender lokal.

use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
};
use ravaa_server::{
    build_app,
    config::{Config, CorsOrigins},
    db,
    state::AppState,
};
use serde_json::Value;
use std::{path::PathBuf, sync::Arc};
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
        upload_dir: std::env::temp_dir().join("ravaa-calendar-uploads"),
        static_dir: std::env::temp_dir().join("ravaa-calendar-dist-missing"),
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

async fn json_body(res: axum::response::Response) -> Value {
    let bytes = to_bytes(res.into_body(), usize::MAX).await.unwrap();
    serde_json::from_slice(&bytes).unwrap_or(Value::Null)
}

async fn login(app: &axum::Router, email: &str) -> String {
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/login")
                .header("content-type", "application/json")
                .body(Body::from(format!(
                    r#"{{"email":"{email}","password":"secret123"}}"#
                )))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    res.headers()
        .get_all(axum::http::header::SET_COOKIE)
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

#[tokio::test]
async fn calendar_crud_range_owner_isolation_and_validation() {
    let db_path = std::env::temp_dir().join(format!("ravaa-calendar-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&db_path);
    let pool = db::sqlite::connect(&db_path).await.expect("buka db");

    let hash = bcrypt::hash("secret123", 4).unwrap();
    sqlx::query("INSERT INTO User (id,email,password,role,storageLimit,storageUsed,isActive,createdAt,updatedAt) VALUES (?, ?, ?, 'user', 5368709120, 0, 1, ?, ?)")
        .bind("cal-user-1").bind("cal1@example.test").bind(&hash).bind(db::prisma_now()).bind(db::prisma_now())
        .execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO User (id,email,password,role,storageLimit,storageUsed,isActive,createdAt,updatedAt) VALUES (?, ?, ?, 'user', 5368709120, 0, 1, ?, ?)")
        .bind("cal-user-2").bind("cal2@example.test").bind(&hash).bind(db::prisma_now()).bind(db::prisma_now())
        .execute(&pool).await.unwrap();

    let app = build_app(AppState::new(Arc::new(test_config(db_path.clone())), pool));
    let token1 = login(&app, "cal1@example.test").await;
    let token2 = login(&app, "cal2@example.test").await;

    // Buat kalender
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/calendars")
                .header(axum::http::header::COOKIE, format!("token={token1}"))
                .header("content-type", "application/json")
                .body(Body::from(
                    r##"{"name":"Kerja","color":"#2563eb","timezone":"Asia/Jakarta"}"##,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let body = json_body(res).await;
    assert_eq!(body["success"], true, "create calendar gagal: {body}");
    let calendar_id = body["data"]["calendar"]["id"].as_str().unwrap().to_string();

    // Buat event valid
    let res = app.clone().oneshot(
        Request::builder().method("POST").uri("/api/calendar-events")                .header(axum::http::header::COOKIE, format!("token={token1}"))
            .header("content-type", "application/json")
            .body(Body::from(format!(r#"{{"calendarId":"{}","title":"Standup","startAt":"2026-12-18T09:00:00+07:00","endAt":"2026-12-18T09:30:00+07:00","alarms":[{{"minutes":10,"action":"DISPLAY"}}]}}"#, calendar_id))).unwrap()
    ).await.unwrap();
    let body = json_body(res).await;
    assert_eq!(body["success"], true, "create event gagal: {body}");
    let event_id = body["data"]["event"]["id"].as_str().unwrap().to_string();

    // Event punya range dan alarm
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("/api/calendar-events?calendarId={calendar_id}"))
                .header(axum::http::header::COOKIE, format!("token={token1}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let body = json_body(res).await;
    assert_eq!(body["data"]["events"].as_array().unwrap().len(), 1);

    // OAuth Google belum dikonfigurasi → status harus terprediksi dengan aman
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/calendar/google/status")
                .header(axum::http::header::COOKIE, format!("token={token1}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let body = json_body(res).await;
    assert_eq!(body["success"], true);
    assert_eq!(body["data"]["configured"], false);
    assert_eq!(body["data"]["connected"], false);

    // Validasi end sebelum start
    let res = app.clone().oneshot(
        Request::builder().method("POST").uri("/api/calendar-events")                .header(axum::http::header::COOKIE, format!("token={token1}"))
            .header("content-type", "application/json")
            .body(Body::from(format!(r#"{{"calendarId":"{}","title":"Invalid","startAt":"2026-12-18T12:00:00Z","endAt":"2026-12-18T11:00:00Z"}}"#, calendar_id))).unwrap()
    ).await.unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);

    // User lain tidak bisa mengubah/menghapus event milik user1
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri(format!("/api/calendar-events/{event_id}"))
                .header(axum::http::header::COOKIE, format!("token={token2}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NOT_FOUND);

    let _ = std::fs::remove_file(&db_path);
}
