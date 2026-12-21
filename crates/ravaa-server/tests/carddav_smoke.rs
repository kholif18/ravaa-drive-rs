#![cfg(not(feature = "postgres"))]
//! Integration test CardDAV: discovery → PROPFIND → PUT .vcf → GET →
//! REPORT (addressbook-query + text-match + sync-collection + multiget) →
//! DELETE, dengan isolation antar-user.
//!
//! Meniru alur klien sungguhan (Thunderbird buku alamat / DAVx5 contacts).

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
        upload_dir: std::env::temp_dir().join("ravaa-carddav-uploads"),
        static_dir: std::env::temp_dir().join("ravaa-carddav-dist-missing"),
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

const USER_ID: &str = "carddav-user-1";
const CARD_ID: &str = "card-smoke-1";

fn sample_vcf() -> String {
    [
        "BEGIN:VCARD",
        "VERSION:3.0",
        "FN:Siti Rahmawati",
        "N:Rahmawati;Siti;;;",
        "UID:card-smoke-1",
        "EMAIL:siti@example.com",
        "TEL;TYPE=CELL:+62 812-2222-2222",
        "ORG:PT Sejahtera",
        "END:VCARD",
        "",
    ]
    .join("\r\n")
}

#[tokio::test]
async fn carddav_flow() {
    let db_path = std::env::temp_dir().join(format!(
        "ravaa-drive-test-carddav-{}.db",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&db_path);
    let pool = db::sqlite::connect(&db_path).await.expect("buka db");

    let hash = bcrypt::hash("secret123", 4).unwrap();
    sqlx::query(
        "INSERT INTO User (id, email, password, fullName, role, storageLimit, storageUsed, isActive, createdAt, updatedAt) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(USER_ID)
    .bind("carddav@test.local")
    .bind(&hash)
    .bind("CardDAV Tester")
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
    let auth = basic_auth("carddav@test.local", "secret123");
    let book = format!("/carddav/users/{USER_ID}/contacts/");

    // 1. Tanpa auth → 401 + WWW-Authenticate
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PROPFIND")
                .uri("/carddav/")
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

    // 2. Discovery /.well-known/carddav → 301
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/.well-known/carddav")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::MOVED_PERMANENTLY);
    assert_eq!(res.headers().get(header::LOCATION).unwrap(), "/carddav/");

    // 3. OPTIONS → DAV: addressbook + sync-collection
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("OPTIONS")
                .uri("/carddav/")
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
    assert!(dav.contains("addressbook"), "DAV: {dav}");
    assert!(dav.contains("sync-collection"), "DAV: {dav}");

    // 4. PROPFIND root → current-user-principal
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PROPFIND")
                .uri("/carddav/")
                .header(header::AUTHORIZATION, &auth)
                .header("Depth", "0")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::MULTI_STATUS);
    let xml = body_string(res).await;
    assert!(
        xml.contains(&format!("/carddav/principals/{USER_ID}/")),
        "principal href: {xml}"
    );

    // 5. PROPFIND principal → addressbook-home-set
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PROPFIND")
                .uri(format!("/carddav/principals/{USER_ID}"))
                .header(header::AUTHORIZATION, &auth)
                .header("Depth", "0")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::MULTI_STATUS);
    let xml = body_string(res).await;
    assert!(xml.contains("addressbook-home-set"), "{xml}");
    // home-set menunjuk addressbook-home (bukan langsung ke buku)
    let home = format!("/carddav/users/{USER_ID}/");
    assert!(xml.contains(&home), "home href: {xml}");

    // 6. PROPFIND home Depth:1 → buku virtual `contacts` selalu ada
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PROPFIND")
                .uri(format!("/carddav/users/{USER_ID}"))
                .header(header::AUTHORIZATION, &auth)
                .header("Depth", "1")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::MULTI_STATUS);
    let xml = body_string(res).await;
    assert!(xml.contains("<C:addressbook/>"), "resourcetype: {xml}");
    assert!(xml.contains("displayname>Kontak"), "nama buku: {xml}");

    // 7. PROPFIND orang lain → 404 (isolation)
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PROPFIND")
                .uri("/carddav/users/user-lain/contacts/")
                .header(header::AUTHORIZATION, &auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NOT_FOUND);

    // 8. PUT kartu → 201 + ETag
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri(format!("{book}{CARD_ID}.vcf"))
                .header(header::AUTHORIZATION, &auth)
                .header(header::CONTENT_TYPE, "text/vcard; charset=utf-8")
                .body(Body::from(sample_vcf()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    assert!(res.headers().get("ETag").is_some(), "PUT baru → ETag");

    // 9. GET kartu → 200, FN & EMAIL utuh
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("{book}{CARD_ID}.vcf"))
                .header(header::AUTHORIZATION, &auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert!(
        res.headers()
            .get(header::CONTENT_TYPE)
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("text/vcard"),
        "content-type text/vcard"
    );
    let body = body_string(res).await;
    assert!(body.contains("FN:Siti Rahmawati"), "{body}");
    assert!(body.contains("EMAIL:siti@example.com"), "{body}");

    // 10. PUT ulang (update) → 204
    let updated = sample_vcf().replace("Siti Rahmawati", "Siti R. Amalia");
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri(format!("{book}{CARD_ID}.vcf"))
                .header(header::AUTHORIZATION, &auth)
                .body(Body::from(updated))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NO_CONTENT);

    // 11. REPORT addressbook-query → kartu + address-data
    let query = r#"<?xml version="1.0" encoding="utf-8"?>
<C:addressbook-query xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:carddav">
  <D:prop><D:getetag/><C:address-data/></D:prop>
</C:addressbook-query>"#;
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("REPORT")
                .uri(book.as_str())
                .header(header::AUTHORIZATION, &auth)
                .body(Body::from(query))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::MULTI_STATUS);
    let xml = body_string(res).await;
    assert!(xml.contains(&format!("{CARD_ID}.vcf")), "href: {xml}");
    assert!(xml.contains("FN:Siti R. Amalia"), "address-data: {xml}");

    // 12. REPORT text-match "siti" → cocok; "budi" → kosong
    let q_match = query.replace(
        "</D:prop>",
        "</D:prop><C:filter><C:prop-filter name=\"FN\"><C:text-match>Siti</C:text-match></C:prop-filter></C:filter>",
    );
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("REPORT")
                .uri(book.as_str())
                .header(header::AUTHORIZATION, &auth)
                .body(Body::from(q_match.clone()))
                .unwrap(),
        )
        .await
        .unwrap();
    let xml = body_string(res).await;
    assert!(xml.contains(&format!("{CARD_ID}.vcf")), "match: {xml}");

    let q_nomatch = q_match.replace("Siti", "Budiman");
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("REPORT")
                .uri(book.as_str())
                .header(header::AUTHORIZATION, &auth)
                .body(Body::from(q_nomatch))
                .unwrap(),
        )
        .await
        .unwrap();
    let xml = body_string(res).await;
    assert!(
        !xml.contains(&format!("{CARD_ID}.vcf")),
        "tanpa match: {xml}"
    );

    // 13. REPORT sync-collection pertama → delta penuh + token
    let sync = r#"<?xml version="1.0" encoding="utf-8"?>
<D:sync-collection xmlns:D="DAV:">
  <D:sync-token/>
  <D:sync-level>1</D:sync-level>
  <D:prop><D:getetag/></D:prop>
</D:sync-collection>"#;
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("REPORT")
                .uri(book.as_str())
                .header(header::AUTHORIZATION, &auth)
                .body(Body::from(sync))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::MULTI_STATUS);
    let xml = body_string(res).await;
    assert!(xml.contains("<D:sync-token>"), "ada token: {xml}");
    assert!(xml.contains(&format!("{CARD_ID}.vcf")), "delta: {xml}");
    let token = xml
        .split("<D:sync-token>")
        .nth(1)
        .and_then(|s| s.split("</D:sync-token>").next())
        .expect("token terbaca")
        .to_string();

    // 14. Sync dengan token sama → tanpa perubahan
    let sync_same = sync.replace(
        "<D:sync-token/>",
        &format!("<D:sync-token>{token}</D:sync-token>"),
    );
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("REPORT")
                .uri(book.as_str())
                .header(header::AUTHORIZATION, &auth)
                .body(Body::from(sync_same))
                .unwrap(),
        )
        .await
        .unwrap();
    let xml = body_string(res).await;
    assert!(
        !xml.contains(&format!("{CARD_ID}.vcf")),
        "tanpa perubahan: {xml}"
    );
    assert!(xml.contains(&token), "token tetap: {xml}");

    // 15. REPORT addressbook-multiget: ada → data; hilang → 404 propstat
    let multiget = format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<C:addressbook-multiget xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:carddav">
  <D:prop><D:getetag/><C:address-data/></D:prop>
  <D:href>{book}{CARD_ID}.vcf</D:href>
  <D:href>{book}tidak-ada.vcf</D:href>
</C:addressbook-multiget>"#
    );
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("REPORT")
                .uri(book.as_str())
                .header(header::AUTHORIZATION, &auth)
                .body(Body::from(multiget))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::MULTI_STATUS);
    let xml = body_string(res).await;
    assert!(xml.contains("FN:Siti R. Amalia"), "data: {xml}");
    assert!(
        xml.contains("tidak-ada.vcf") && xml.contains("404 Not Found"),
        "href hilang → 404: {xml}"
    );

    // 16. PROPFIND buku Depth:1 → kartu terdaftar
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PROPFIND")
                .uri(book.as_str())
                .header(header::AUTHORIZATION, &auth)
                .header("Depth", "1")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let xml = body_string(res).await;
    assert!(xml.contains(&format!("{CARD_ID}.vcf")), "terdaftar: {xml}");

    // 17. DELETE → 204; GET → 404
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri(format!("{book}{CARD_ID}.vcf"))
                .header(header::AUTHORIZATION, &auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("{book}{CARD_ID}.vcf"))
                .header(header::AUTHORIZATION, &auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NOT_FOUND);

    // 18. Buku virtual tidak bisa dihapus
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri(book.as_str())
                .header(header::AUTHORIZATION, &auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::METHOD_NOT_ALLOWED);
}
