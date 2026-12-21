#![cfg(not(feature = "postgres"))]
//! Integration test WebDAV: OPTIONS → PROPFIND → MKCOL → PUT → GET → DELETE
//! → MOVE, dengan Basic Auth.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use base64::Engine;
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
        upload_dir: std::env::temp_dir().join("ravaa-dav-uploads"),
        static_dir: std::env::temp_dir().join("ravaa-dav-dist-missing"),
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

fn basic_auth(email: &str, password: &str) -> String {
    let creds = base64::engine::general_purpose::STANDARD.encode(format!("{email}:{password}"));
    format!("Basic {creds}")
}

async fn body_string(res: axum::response::Response) -> String {
    let bytes = to_bytes(res.into_body(), usize::MAX).await.unwrap();
    String::from_utf8_lossy(&bytes).to_string()
}

#[tokio::test]
async fn webdav_flow() {
    let db_path =
        std::env::temp_dir().join(format!("ravaa-drive-test-webdav-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&db_path);
    let pool = db::sqlite::connect(&db_path).await.expect("buka db");

    let hash = bcrypt::hash("secret123", 4).unwrap();
    sqlx::query(
        "INSERT INTO User (id, email, password, fullName, role, storageLimit, storageUsed, isActive, createdAt, updatedAt) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind("dav-user-1")
    .bind("dav@test.local")
    .bind(&hash)
    .bind("DAV Tester")
    .bind("user")
    .bind(5_368_709_120i64)
    .bind(0i64)
    .bind(true)
    .bind(db::prisma_now())
    .bind(db::prisma_now())
    .execute(&pool)
    .await
    .expect("insert user");

    let app = build_app(AppState::new(Arc::new(test_config(db_path.clone())), pool));

    let auth = basic_auth("dav@test.local", "secret123");
    let bad_auth = basic_auth("dav@test.local", "wrong");

    // 1. Tanpa auth → 401 + WWW-Authenticate
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PROPFIND")
                .uri("/webdav")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    assert!(
        res.headers()
            .get(header::WWW_AUTHENTICATE)
            .is_some_and(|v| v.to_str().unwrap().starts_with("Basic")),
        "harus ada WWW-Authenticate"
    );

    // 2. Auth salah → 401
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PROPFIND")
                .uri("/webdav")
                .header(header::AUTHORIZATION, &bad_auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

    // 3. OPTIONS → 200 + header DAV
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("OPTIONS")
                .uri("/webdav")
                .header(header::AUTHORIZATION, &auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let dav = res
        .headers()
        .get("DAV")
        .expect("header DAV harus ada")
        .to_str()
        .unwrap()
        .to_string();
    assert!(dav.contains('1'), "DAV harus support class 1: {dav}");
    let allow = res
        .headers()
        .get("Allow")
        .expect("header Allow harus ada")
        .to_str()
        .unwrap()
        .to_string();
    assert!(
        allow.contains("PROPFIND"),
        "Allow harus ada PROPFIND: {allow}"
    );

    // 4. PROPFIND Depth:0 root → 207 multistatus
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PROPFIND")
                .uri("/webdav")
                .header(header::AUTHORIZATION, &auth)
                .header("Depth", "0")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::MULTI_STATUS);
    let xml = body_string(res).await;
    assert!(xml.contains("<D:multistatus"), "harus multistatus: {xml}");
    assert!(xml.contains("<D:collection/>"), "root = collection: {xml}");

    // 5. MKCOL /webdav/Dokumen → 201
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("MKCOL")
                .uri("/webdav/Dokumen")
                .header(header::AUTHORIZATION, &auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);

    // 6. MKCOL duplikat → 405
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("MKCOL")
                .uri("/webdav/Dokumen")
                .header(header::AUTHORIZATION, &auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::METHOD_NOT_ALLOWED);

    // 7. PUT file baru → 201
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/webdav/Dokumen/hello.txt")
                .header(header::AUTHORIZATION, &auth)
                .body(Body::from("Halo WebDAV!"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);

    // 8. PROPFIND Depth:1 pada /webdav/Dokumen → ada hello.txt
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PROPFIND")
                .uri("/webdav/Dokumen")
                .header(header::AUTHORIZATION, &auth)
                .header("Depth", "1")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::MULTI_STATUS);
    let xml = body_string(res).await;
    assert!(xml.contains("hello.txt"), "harus ada hello.txt: {xml}");
    assert!(
        xml.contains("<D:getcontentlength>12</D:getcontentlength>"),
        "ukuran 12 byte: {xml}"
    );

    // 9. GET file → 200 + isi
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/webdav/Dokumen/hello.txt")
                .header(header::AUTHORIZATION, &auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let content = body_string(res).await;
    assert_eq!(content, "Halo WebDAV!");

    // 10. PUT overwrite → 204
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/webdav/Dokumen/hello.txt")
                .header(header::AUTHORIZATION, &auth)
                .body(Body::from("Versi baru!"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NO_CONTENT);

    // 11. GET lagi → isi baru
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/webdav/Dokumen/hello.txt")
                .header(header::AUTHORIZATION, &auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let content = body_string(res).await;
    assert_eq!(content, "Versi baru!");

    // 12. MOVE rename → 201
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("MOVE")
                .uri("/webdav/Dokumen/hello.txt")
                .header(header::AUTHORIZATION, &auth)
                .header("Destination", "http://localhost/webdav/Dokumen/renamed.txt")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);

    // 13. GET file lama → 404
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/webdav/Dokumen/hello.txt")
                .header(header::AUTHORIZATION, &auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NOT_FOUND);

    // 14. GET file baru → 200
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/webdav/Dokumen/renamed.txt")
                .header(header::AUTHORIZATION, &auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    // 15. DELETE file → 204
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri("/webdav/Dokumen/renamed.txt")
                .header(header::AUTHORIZATION, &auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NO_CONTENT);

    // 16. GET setelah delete → 404
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/webdav/Dokumen/renamed.txt")
                .header(header::AUTHORIZATION, &auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NOT_FOUND);

    // 17. LOCK → 200 + lockdiscovery XML
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("LOCK")
                .uri("/webdav/Dokumen")
                .header(header::AUTHORIZATION, &auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let xml = body_string(res).await;
    assert!(
        xml.contains("<D:lockdiscovery>"),
        "harus lockdiscovery: {xml}"
    );

    // 18. UNLOCK → 204
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("UNLOCK")
                .uri("/webdav/Dokumen")
                .header(header::AUTHORIZATION, &auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NO_CONTENT);

    // 19. PROPFIND file tak ada → 404
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PROPFIND")
                .uri("/webdav/tidak-ada.txt")
                .header(header::AUTHORIZATION, &auth)
                .header("Depth", "0")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NOT_FOUND);

    // 20. DELETE folder → 204 (soft delete)
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri("/webdav/Dokumen")
                .header(header::AUTHORIZATION, &auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NO_CONTENT);

    // 21. PROPFIND root setelah delete → Dokumen tidak ada
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PROPFIND")
                .uri("/webdav")
                .header(header::AUTHORIZATION, &auth)
                .header("Depth", "1")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let xml = body_string(res).await;
    assert!(!xml.contains("Dokumen"), "Dokumen harus terhapus: {xml}");

    let _ = std::fs::remove_file(&db_path);
}

/// Self-test terisolasi (SQLite temp): COPY, Range request, Bearer token,
/// Overwrite=F, dan metode yang tidak didukung.
#[tokio::test]
async fn webdav_copy_range_bearer() {
    let db_path = std::env::temp_dir().join(format!(
        "ravaa-drive-test-webdav2-{}.db",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&db_path);
    let pool = db::sqlite::connect(&db_path).await.expect("buka db");

    let hash = bcrypt::hash("secret123", 4).unwrap();
    sqlx::query(
        "INSERT INTO User (id, email, password, fullName, role, storageLimit, storageUsed, isActive, createdAt, updatedAt) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind("dav-user-2")
    .bind("dav2@test.local")
    .bind(&hash)
    .bind("DAV Tester 2")
    .bind("user")
    .bind(5_368_709_120i64)
    .bind(0i64)
    .bind(true)
    .bind(db::prisma_now())
    .bind(db::prisma_now())
    .execute(&pool)
    .await
    .expect("insert user");

    let app = build_app(AppState::new(Arc::new(test_config(db_path.clone())), pool));
    let auth = basic_auth("dav2@test.local", "secret123");

    // Upload file awal: "0123456789" (10 byte)
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/webdav/angka.txt")
                .header(header::AUTHORIZATION, &auth)
                .body(Body::from("0123456789"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);

    // 1. GET penuh → 200, isi 10 byte
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/webdav/angka.txt")
                .header(header::AUTHORIZATION, &auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        res.headers().get(header::CONTENT_LENGTH).unwrap(),
        "10",
        "Content-Length harus 10"
    );
    assert_eq!(body_string(res).await, "0123456789");

    // 2. Range: bytes=2-5 → 206, "2345"
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/webdav/angka.txt")
                .header(header::AUTHORIZATION, &auth)
                .header(header::RANGE, "bytes=2-5")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(
        res.headers().get(header::CONTENT_RANGE).unwrap(),
        "bytes 2-5/10"
    );
    assert_eq!(body_string(res).await, "2345");

    // 3. Range: bytes=7- → 206, "789"
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/webdav/angka.txt")
                .header(header::AUTHORIZATION, &auth)
                .header(header::RANGE, "bytes=7-")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(body_string(res).await, "789");

    // 4. HEAD → 200 tanpa body, Content-Length tetap ada
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("HEAD")
                .uri("/webdav/angka.txt")
                .header(header::AUTHORIZATION, &auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers().get(header::CONTENT_LENGTH).unwrap(), "10");
    assert_eq!(body_string(res).await, "");

    // 5. COPY → 201
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("COPY")
                .uri("/webdav/angka.txt")
                .header(header::AUTHORIZATION, &auth)
                .header("Destination", "http://localhost/webdav/salinan.txt")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);

    // 6. GET salinan → isi sama
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/webdav/salinan.txt")
                .header(header::AUTHORIZATION, &auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(body_string(res).await, "0123456789");

    // 7. COPY dengan Overwrite: F ke tujuan yang ada → 412
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("COPY")
                .uri("/webdav/angka.txt")
                .header(header::AUTHORIZATION, &auth)
                .header("Destination", "http://localhost/webdav/salinan.txt")
                .header("Overwrite", "F")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::PRECONDITION_FAILED);

    // 8. Bearer token (JWT) → 200, tanpa Basic
    let token = ravaa_server::auth::jwt::sign(
        b"test-secret-test-secret-test-secret",
        "dav-user-2",
        "dav2@test.local",
        "user",
    );
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PROPFIND")
                .uri("/webdav")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header("Depth", "0")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::MULTI_STATUS);

    // 9. Metode tak didukung (PATCH) → 405
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PATCH")
                .uri("/webdav/angka.txt")
                .header(header::AUTHORIZATION, &auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::METHOD_NOT_ALLOWED);

    // 10. PUT ke path dengan parent tak ada → 409/404 (bukan 500)
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/webdav/tidak-ada/x.txt")
                .header(header::AUTHORIZATION, &auth)
                .body(Body::from("isi"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert!(
        res.status() == StatusCode::CONFLICT || res.status() == StatusCode::NOT_FOUND,
        "parent hilang harus 409/404, dapat {}",
        res.status()
    );

    let _ = std::fs::remove_file(&db_path);
}

/// Regresi trailing slash: klien WebDAV (rclone, Finder, Explorer) selalu
/// mengakses `/webdav/` — sebelumnya path ini jatuh ke fallback SPA dan
/// PROPFIND dibalas 405 (Allow: GET, HEAD).
#[tokio::test]
async fn webdav_trailing_slash() {
    let db_path = std::env::temp_dir().join(format!(
        "ravaa-drive-test-webdav3-{}.db",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&db_path);
    let pool = db::sqlite::connect(&db_path).await.expect("buka db");

    let hash = bcrypt::hash("secret123", 4).unwrap();
    sqlx::query(
        "INSERT INTO User (id, email, password, fullName, role, storageLimit, storageUsed, isActive, createdAt, updatedAt) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind("dav-user-3")
    .bind("dav3@test.local")
    .bind(&hash)
    .bind("DAV Tester 3")
    .bind("user")
    .bind(5_368_709_120i64)
    .bind(0i64)
    .bind(true)
    .bind(db::prisma_now())
    .bind(db::prisma_now())
    .execute(&pool)
    .await
    .expect("insert user");

    let app = build_app(AppState::new(Arc::new(test_config(db_path.clone())), pool));
    let auth = basic_auth("dav3@test.local", "secret123");

    // 1. PROPFIND `/webdav/` → 207 Multi-Status (bukan 405 dari fallback SPA)
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PROPFIND")
                .uri("/webdav/")
                .header(header::AUTHORIZATION, &auth)
                .header("Depth", "1")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        res.status(),
        StatusCode::MULTI_STATUS,
        "PROPFIND /webdav/ harus 207"
    );

    // 2. OPTIONS `/webdav/` → 200 + header DAV
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("OPTIONS")
                .uri("/webdav/")
                .header(header::AUTHORIZATION, &auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert!(
        res.headers().get("DAV").is_some(),
        "OPTIONS /webdav/ harus mengirim header DAV"
    );

    // 3. MKCOL `/webdav/baru/` (trailing slash — gaya klien) lalu PROPFIND
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("MKCOL")
                .uri("/webdav/baru/")
                .header(header::AUTHORIZATION, &auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert!(
        res.status() == StatusCode::CREATED || res.status() == StatusCode::OK,
        "MKCOL /webdav/baru/ harus 201/200, dapat {}",
        res.status()
    );

    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PROPFIND")
                .uri("/webdav/baru/")
                .header(header::AUTHORIZATION, &auth)
                .header("Depth", "0")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::MULTI_STATUS);

    let _ = std::fs::remove_file(&db_path);
}
