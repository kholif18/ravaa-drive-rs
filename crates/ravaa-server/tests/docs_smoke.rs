#![cfg(not(feature = "postgres"))]
//! Smoke test dokumentasi API: `/api/docs/openapi.json` dan `/api/docs`.
//!
//! Selain memastikan kedua endpoint hidup, test ini memverifikasi bahwa
//! path-path penting dari `lib.rs` benar-benar muncul di spesifikasi —
//! menjaga agar anotasi `#[utoipa::path]` tidak tertinggal saat route
//! ditambahkan.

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
        upload_dir: std::env::temp_dir().join("ravaa-docs-uploads"),
        static_dir: std::env::temp_dir().join("ravaa-docs-dist-missing"),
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

async fn body_string(res: axum::response::Response) -> String {
    let bytes = to_bytes(res.into_body(), usize::MAX).await.unwrap();
    String::from_utf8_lossy(&bytes).to_string()
}

#[tokio::test]
async fn openapi_spec_is_valid_and_complete() {
    let db_path =
        std::env::temp_dir().join(format!("ravaa-drive-test-docs-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&db_path);
    let pool = db::sqlite::connect(&db_path).await.expect("buka db");
    let app = build_app(AppState::new(Arc::new(test_config(db_path.clone())), pool));

    // 1. /api/docs/openapi.json → 200 + JSON valid
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/docs/openapi.json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert!(
        res.headers()
            .get(axum::http::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.contains("application/json")),
        "content-type harus application/json"
    );

    let spec_text = body_string(res).await;
    let spec: serde_json::Value =
        serde_json::from_str(&spec_text).expect("openapi.json harus JSON valid");

    // 2. Struktur dasar OpenAPI
    assert_eq!(
        spec.get("openapi").and_then(|v| v.as_str()),
        Some("3.1.0"),
        "versi OpenAPI harus 3.1.0"
    );
    let info = spec.get("info").expect("harus ada info");
    assert_eq!(
        info.get("title").and_then(|v| v.as_str()),
        Some("Ravaa-Drive API")
    );

    let paths = spec
        .get("paths")
        .and_then(|v| v.as_object())
        .expect("harus ada paths");
    assert!(
        paths.len() >= 70,
        "minimal 70 path terdokumentasi, dapat {}",
        paths.len()
    );

    // 3. SEMUA path dari lib.rs wajib muncul di spesifikasi.
    //    Kalau route baru ditambahkan di lib.rs tapi tidak didaftarkan di
    //    `ApiDoc::paths` (docs.rs), test ini gagal.
    let required = [
        // public
        "/api/health",
        "/api/auth/login",
        "/api/auth/logout",
        "/api/auth/token",
        "/api/auth/mobile-login",
        "/api/shared/{token}",
        "/api/office/{fileId}",
        "/api/cron/trash",
        "/api/wopi/files/{fileId}",
        "/api/wopi/files/{fileId}/contents",
        // protected
        "/api/auth/me",
        "/api/user/plugins",
        "/api/user/tokens",
        "/api/profile",
        "/api/profile/avatar",
        "/api/activity",
        "/api/groups",
        "/api/notebooks",
        "/api/notebooks/{id}",
        "/api/notes",
        "/api/notes/{id}",
        "/api/notes/{id}/permanent",
        "/api/notes/{id}/restore",
        "/api/todo-lists",
        "/api/todo-lists/{id}",
        "/api/todos",
        "/api/todos/{id}",
        "/api/calendars",
        "/api/calendars/{id}",
        "/api/calendar-events",
        "/api/calendar-events/{id}",
        // files (guarded)
        "/api/files",
        "/api/files/trash",
        "/api/files/storage-stats",
        "/api/search",
        "/api/files/recent",
        "/api/files/duplicates",
        "/api/files/starred",
        "/api/files/bulk-delete",
        "/api/files/bulk-move",
        "/api/files/bulk-share",
        "/api/files/bulk-download",
        "/api/files/copy",
        "/api/files/{fileId}",
        "/api/files/{fileId}/comments",
        "/api/files/{fileId}/comments/{commentId}",
        "/api/files/{fileId}/tags",
        "/api/files/{fileId}/versions",
        "/api/files/{fileId}/versions/{versionId}",
        "/api/files/{fileId}/versions/{versionId}/restore",
        "/api/files/{fileId}/versions/{versionId}/download",
        "/api/files/chunk",
        "/api/folders/{folderId}",
        "/api/folders/{folderId}/download",
        "/api/share",
        "/api/share/{shareId}",
        "/api/share/bulk-remove",
        "/api/files/shared",
        "/api/files/photos",
        // files (conditional)
        "/api/files/create",
        "/api/files/upload",
        "/api/files/upload-folder",
        "/api/files/{fileId}/download",
        "/api/files/{fileId}/raw",
        "/api/files/{fileId}/thumb",
        "/api/files/{fileId}/content",
        "/api/folders",
        // admin
        "/api/admin/users",
        "/api/admin/users/{userId}",
        "/api/admin/settings",
        "/api/admin/stats",
        "/api/admin/tokens",
        "/api/admin/tokens/{id}",
        "/api/admin/storage-locations",
        "/api/admin/storage-locations/move",
        "/api/admin/plugins",
        // docs
        "/api/docs",
        "/api/docs/openapi.json",
    ];
    let missing: Vec<&str> = required
        .iter()
        .copied()
        .filter(|p| !paths.contains_key(*p))
        .collect();
    assert!(
        missing.is_empty(),
        "path berikut terdaftar di lib.rs tapi TIDAK ada di OpenAPI: {missing:?}"
    );

    // 4. Tag terdaftar (kelompok endpoint)
    let tags: Vec<&str> = spec
        .get("tags")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|t| t.get("name").and_then(|n| n.as_str()))
                .collect()
        })
        .unwrap_or_default();
    for expected in [
        "auth", "files", "share", "notes", "todos", "profile", "activity", "groups", "admin",
        "system",
    ] {
        assert!(
            tags.contains(&expected),
            "tag {expected} harus ada: {tags:?}"
        );
    }

    // 5. Skema keamanan tersedia (tombol Authorize)
    let sec = spec
        .pointer("/components/securitySchemes/ravaa_session")
        .expect("securityScheme ravaa_session harus ada");
    assert_eq!(sec.get("type").and_then(|v| v.as_str()), Some("http"));

    // 6. /api/docs → HTML Swagger UI
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/docs")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let html = body_string(res).await;
    assert!(html.contains("swagger-ui"), "harus memuat Swagger UI");
    assert!(
        html.contains("openapi.json"),
        "harus menunjuk ke openapi.json"
    );

    let _ = std::fs::remove_file(&db_path);
}
