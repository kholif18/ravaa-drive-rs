#![cfg(not(feature = "postgres"))]
//! Integration test CalDAV: discovery → PROPFIND → MKCALENDAR → PUT event →
//! GET → REPORT (calendar-query + sync-collection) → DELETE.
//!
//! Meniru alur klien sungguhan (Thunderbird/DAVx5): GET `/.well-known/caldav`
//! → ikuti redirect → PROPFIND root → principal → home → collection →
//! `PUT {id}.ics` → `REPORT calendar-query` dengan time-range.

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
        upload_dir: std::env::temp_dir().join("ravaa-caldav-uploads"),
        static_dir: std::env::temp_dir().join("ravaa-caldav-dist-missing"),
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

const USER_ID: &str = "caldav-user-1";
const CAL_ID: &str = "cal-smoke-1";
const EVT_ID: &str = "evt-smoke-1";

/// Dokumen iCalendar untuk PUT.
fn sample_ics() -> String {
    [
        "BEGIN:VCALENDAR",
        "PRODID:-//ravaa-drive//smoke//EN",
        "VERSION:2.0",
        "BEGIN:VEVENT",
        "UID:evt-smoke-1",
        "DTSTAMP:20261220T000000Z",
        "DTSTART:20261222T090000Z",
        "DTEND:20261222T100000Z",
        "SUMMARY:CalDAV smoke test",
        "LOCATION:Ruang Rapat",
        "END:VEVENT",
        "END:VCALENDAR",
        "",
    ]
    .join("\r\n")
}

#[tokio::test]
async fn caldav_flow() {
    let db_path =
        std::env::temp_dir().join(format!("ravaa-drive-test-caldav-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&db_path);
    let pool = db::sqlite::connect(&db_path).await.expect("buka db");

    let hash = bcrypt::hash("secret123", 4).unwrap();
    sqlx::query(
        "INSERT INTO User (id, email, password, fullName, role, storageLimit, storageUsed, isActive, createdAt, updatedAt) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(USER_ID)
    .bind("caldav@test.local")
    .bind(&hash)
    .bind("CalDAV Tester")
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
    let auth = basic_auth("caldav@test.local", "secret123");

    // 1. Tanpa auth → 401 + WWW-Authenticate
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PROPFIND")
                .uri("/caldav/")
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

    // 2. Discovery /.well-known/caldav → 301 ke /caldav/
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/.well-known/caldav")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::MOVED_PERMANENTLY);
    assert_eq!(
        res.headers().get(header::LOCATION).unwrap(),
        "/caldav/",
        "redirect ke root CalDAV"
    );

    // 3. OPTIONS → DAV: calendar-access + sync-collection
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("OPTIONS")
                .uri("/caldav/")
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
    assert!(dav.contains("calendar-access"), "DAV: {dav}");
    assert!(dav.contains("sync-collection"), "DAV: {dav}");

    // 4. PROPFIND root Depth:0 → current-user-principal
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PROPFIND")
                .uri("/caldav/")
                .header(header::AUTHORIZATION, &auth)
                .header("Depth", "0")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::MULTI_STATUS);
    let xml = body_string(res).await;
    assert!(xml.contains("current-user-principal"), "{xml}");
    assert!(
        xml.contains(&format!("/caldav/principals/{USER_ID}/")),
        "principal href: {xml}"
    );

    // 5. PROPFIND principal → calendar-home-set
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PROPFIND")
                .uri(format!("/caldav/principals/{USER_ID}"))
                .header(header::AUTHORIZATION, &auth)
                .header("Depth", "0")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::MULTI_STATUS);
    let xml = body_string(res).await;
    assert!(xml.contains("calendar-home-set"), "{xml}");
    assert!(
        xml.contains(&format!("/caldav/calendars/{USER_ID}/")),
        "home href: {xml}"
    );

    // 6. PROPFIND home orang lain → 404 (isolation antar user)
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PROPFIND")
                .uri("/caldav/principals/user-lain")
                .header(header::AUTHORIZATION, &auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NOT_FOUND);

    // 7. MKCALENDAR → 201 + Location
    let mkcal = r#"<?xml version="1.0" encoding="utf-8"?>
<C:mkcalendar xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:caldav">
  <D:set><D:prop><D:displayname>Kalender Smoke</D:displayname></D:prop></D:set>
</C:mkcalendar>"#;
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("MKCALENDAR")
                .uri(format!("/caldav/calendars/{USER_ID}/{CAL_ID}"))
                .header(header::AUTHORIZATION, &auth)
                .body(Body::from(mkcal))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    assert_eq!(
        res.headers().get(header::LOCATION).unwrap(),
        format!("/caldav/calendars/{USER_ID}/{CAL_ID}/").as_str()
    );

    // 8. PROPFIND home Depth:1 → daftar kalender + displayname
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PROPFIND")
                .uri(format!("/caldav/calendars/{USER_ID}"))
                .header(header::AUTHORIZATION, &auth)
                .header("Depth", "1")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::MULTI_STATUS);
    let xml = body_string(res).await;
    assert!(xml.contains("Kalender Smoke"), "displayname: {xml}");
    assert!(
        xml.contains(&format!("{CAL_ID}/")),
        "href collection: {xml}"
    );

    // 9. PUT event .ics → 201 + ETag
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri(format!("/caldav/calendars/{USER_ID}/{CAL_ID}/{EVT_ID}.ics"))
                .header(header::AUTHORIZATION, &auth)
                .header(header::CONTENT_TYPE, "text/calendar; charset=utf-8")
                .body(Body::from(sample_ics()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    assert!(
        res.headers().get("ETag").is_some(),
        "PUT baru harus mengembalikan ETag"
    );

    // 10. GET event → 200, body iCalendar utuh
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("/caldav/calendars/{USER_ID}/{CAL_ID}/{EVT_ID}.ics"))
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
            .starts_with("text/calendar"),
        "content-type text/calendar"
    );
    let body = body_string(res).await;
    assert!(body.contains("BEGIN:VEVENT"), "{body}");
    assert!(body.contains("SUMMARY:CalDAV smoke test"), "{body}");
    assert!(body.contains("LOCATION:Ruang Rapat"), "{body}");

    // 11. PUT ulang (update) → 204 No Content
    let updated = sample_ics().replace("CalDAV smoke test", "CalDAV smoke updated");
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri(format!("/caldav/calendars/{USER_ID}/{CAL_ID}/{EVT_ID}.ics"))
                .header(header::AUTHORIZATION, &auth)
                .body(Body::from(updated))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NO_CONTENT);

    // 12. REPORT calendar-query time-range (Des 2026) → event ada + data
    let query = r#"<?xml version="1.0" encoding="utf-8"?>
<C:calendar-query xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:caldav">
  <D:prop><D:getetag/><C:calendar-data/></D:prop>
  <C:filter><C:comp-filter name="VCALENDAR"><C:comp-filter name="VEVENT">
    <C:time-range start="20261201T000000Z" end="20270101T000000Z"/>
  </C:comp-filter></C:comp-filter></C:filter>
</C:calendar-query>"#;
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("REPORT")
                .uri(format!("/caldav/calendars/{USER_ID}/{CAL_ID}"))
                .header(header::AUTHORIZATION, &auth)
                .body(Body::from(query))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::MULTI_STATUS);
    let xml = body_string(res).await;
    assert!(xml.contains(&format!("{EVT_ID}.ics")), "href event: {xml}");
    assert!(
        xml.contains("SUMMARY:CalDAV smoke updated"),
        "calendar-data ikut: {xml}"
    );

    // 13. REPORT calendar-query di luar rentang → tidak ada event
    let query_out = query
        .replace("start=\"20261201T000000Z\"", "start=\"20270101T000000Z\"")
        .replace("end=\"20270101T000000Z\"", "end=\"20270201T000000Z\"");
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("REPORT")
                .uri(format!("/caldav/calendars/{USER_ID}/{CAL_ID}"))
                .header(header::AUTHORIZATION, &auth)
                .body(Body::from(query_out))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::MULTI_STATUS);
    let xml = body_string(res).await;
    assert!(
        !xml.contains(&format!("{EVT_ID}.ics")),
        "event di luar rentang tidak boleh muncul: {xml}"
    );

    // 14. REPORT sync-collection pertama → full delta + sync-token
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
                .uri(format!("/caldav/calendars/{USER_ID}/{CAL_ID}"))
                .header(header::AUTHORIZATION, &auth)
                .body(Body::from(sync))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::MULTI_STATUS);
    let xml = body_string(res).await;
    assert!(xml.contains("<D:sync-token>"), "ada sync-token: {xml}");
    assert!(xml.contains(&format!("{EVT_ID}.ics")), "delta: {xml}");
    let token = xml
        .split("<D:sync-token>")
        .nth(1)
        .and_then(|s| s.split("</D:sync-token>").next())
        .expect("token terbaca")
        .to_string();

    // 15. Sync ulang dengan token sama → tanpa perubahan (hanya token)
    let sync_same = sync.replace(
        "<D:sync-token/>",
        &format!("<D:sync-token>{token}</D:sync-token>"),
    );
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("REPORT")
                .uri(format!("/caldav/calendars/{USER_ID}/{CAL_ID}"))
                .header(header::AUTHORIZATION, &auth)
                .body(Body::from(sync_same))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::MULTI_STATUS);
    let xml = body_string(res).await;
    assert!(
        !xml.contains(&format!("{EVT_ID}.ics")),
        "tanpa perubahan → tanpa event di delta: {xml}"
    );
    assert!(xml.contains(&token), "token tetap: {xml}");

    // 16. PROPFIND collection Depth:1 → event muncul sebagai resource
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PROPFIND")
                .uri(format!("/caldav/calendars/{USER_ID}/{CAL_ID}"))
                .header(header::AUTHORIZATION, &auth)
                .header("Depth", "1")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::MULTI_STATUS);
    let xml = body_string(res).await;
    assert!(
        xml.contains(&format!("{EVT_ID}.ics")),
        "event terdaftar di collection: {xml}"
    );

    // 17. DELETE event → 204, lalu GET → 404
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri(format!("/caldav/calendars/{USER_ID}/{CAL_ID}/{EVT_ID}.ics"))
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
                .uri(format!("/caldav/calendars/{USER_ID}/{CAL_ID}/{EVT_ID}.ics"))
                .header(header::AUTHORIZATION, &auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NOT_FOUND);

    // 18. DELETE kalender → 204, PROPFIND home tak lagi menampilkan
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri(format!("/caldav/calendars/{USER_ID}/{CAL_ID}"))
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
                .method("PROPFIND")
                .uri(format!("/caldav/calendars/{USER_ID}"))
                .header(header::AUTHORIZATION, &auth)
                .header("Depth", "1")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let xml = body_string(res).await;
    assert!(
        !xml.contains(&format!("{CAL_ID}/")),
        "kalender terhapus: {xml}"
    );
}

/// Ekspansi recurrence untuk time-range: event berulang dengan `DTSTART`
/// di luar jendela tetap harus match bila ada occurrence di dalamnya
/// (RFC 4791), dan berhenti setelah `COUNT` habis.
#[tokio::test]
async fn caldav_recurring_time_range() {
    let db_path = std::env::temp_dir().join(format!(
        "ravaa-drive-test-caldav-recur-{}.db",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&db_path);
    let pool = db::sqlite::connect(&db_path).await.expect("buka db");

    let hash = bcrypt::hash("secret123", 4).unwrap();
    sqlx::query(
        "INSERT INTO User (id, email, password, fullName, role, storageLimit, storageUsed, isActive, createdAt, updatedAt) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind("caldav-user-recur")
    .bind("caldav-recur@test.local")
    .bind(&hash)
    .bind("Recur Tester")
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
    let auth = basic_auth("caldav-recur@test.local", "secret123");
    let cal_id = "cal-recur-1";
    let base = format!("/caldav/calendars/caldav-user-recur/{cal_id}");

    // MKCALENDAR
    let mkcal = r#"<?xml version="1.0" encoding="utf-8"?>
<C:mkcalendar xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:caldav">
  <D:set><D:prop><D:displayname>Rekurensi</D:displayname></D:prop></D:set>
</C:mkcalendar>"#;
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("MKCALENDAR")
                .uri(format!("{base}/"))
                .header(header::AUTHORIZATION, &auth)
                .body(Body::from(mkcal))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);

    // PUT event berulang: Senin+Rabu, mulai 5 Jan 2026, COUNT=10 →
    // 5,7,12,14,19,21,26,28 Jan + 2,4 Feb 2026.
    let ics = [
        "BEGIN:VCALENDAR",
        "PRODID:-//ravaa-drive//recur//EN",
        "VERSION:2.0",
        "BEGIN:VEVENT",
        "UID:evt-recur-1",
        "DTSTAMP:20260101T000000Z",
        "DTSTART:20260105T090000Z",
        "DTEND:20260105T100000Z",
        "SUMMARY:Rapat mingguan",
        "RRULE:FREQ=WEEKLY;BYDAY=MO,WE;COUNT=10",
        "END:VEVENT",
        "END:VCALENDAR",
        "",
    ]
    .join("\r\n");
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri(format!("{base}/evt-recur-1.ics"))
                .header(header::AUTHORIZATION, &auth)
                .header(header::CONTENT_TYPE, "text/calendar; charset=utf-8")
                .body(Body::from(ics))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);

    // Helper calendar-query dengan time-range tertentu.
    let query = |start: &str, end: &str| {
        format!(
            r#"<?xml version="1.0" encoding="utf-8"?>
<C:calendar-query xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:caldav">
  <D:prop><D:getetag/><C:calendar-data/></D:prop>
  <C:filter><C:comp-filter name="VCALENDAR"><C:comp-filter name="VEVENT">
    <C:time-range start="{start}" end="{end}"/>
  </C:comp-filter></C:comp-filter></C:filter>
</C:calendar-query>"#
        )
    };
    let report = |body: String| {
        let app = app.clone();
        let auth = auth.clone();
        let base = base.clone();
        async move {
            let res = app
                .oneshot(
                    Request::builder()
                        .method("REPORT")
                        .uri(format!("{base}/"))
                        .header(header::AUTHORIZATION, &auth)
                        .body(Body::from(body))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(res.status(), StatusCode::MULTI_STATUS);
            body_string(res).await
        }
    };

    // 1. Jendela berisi occurrence pertama (5 Jan) → match
    let xml = report(query("20260105T000000Z", "20260106T000000Z")).await;
    assert!(xml.contains("evt-recur-1.ics"), "5 Jan: {xml}");

    // 2. Jendela Februari — DTSTART (5 Jan) DI LUAR, occurrence 2 & 4 Feb
    //    di dalam → tetap match (inti ekspansi recurrence)
    let xml = report(query("20260201T000000Z", "20260210T000000Z")).await;
    assert!(
        xml.contains("evt-recur-1.ics"),
        "Feb (dtstart di luar): {xml}"
    );

    // 3. Jendela Maret — COUNT=10 habis 4 Feb → tidak ada lagi
    let xml = report(query("20260301T000000Z", "20260401T000000Z")).await;
    assert!(!xml.contains("evt-recur-1.ics"), "kuota habis: {xml}");

    // 4. Jendela sebelum DTSTART → tidak match
    let xml = report(query("20251201T000000Z", "20260101T000000Z")).await;
    assert!(!xml.contains("evt-recur-1.ics"), "sebelum dtstart: {xml}");

    // 5. Jendela Jan 19–23 → occurrence 19 & 21 Jan di dalam
    let xml = report(query("20260119T000000Z", "20260123T000000Z")).await;
    assert!(xml.contains("evt-recur-1.ics"), "19-23 Jan: {xml}");
}
