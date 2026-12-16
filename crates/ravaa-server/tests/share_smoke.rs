//! Integration test Fase 1: rute share lengkap — create (LINK/email/group),
//! list, delete (soft revoke vs hard delete), bulk-remove, files/shared.
//! Mirror perilaku `app/api/share/*` termasuk quirk-nya.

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
        jwt_secret: b"test-secret-test-secret-test-secret".to_vec(),
        database_path: db_path,
        upload_dir: std::env::temp_dir().join("ravaa-test-uploads"),
        static_dir: std::env::temp_dir().join("ravaa-test-dist-missing"),
        port: 0,
        is_production: false,
        app_url: None,
        trash_retention_days: 30,
        max_login_attempts: 5,
        login_lockout_minutes: 15,
        cors_origins: CorsOrigins::Any,
        max_body_size: 1024 * 1024,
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

async fn send_json(
    app: &axum::Router,
    method: &str,
    uri: &str,
    token: Option<&str>,
    body: serde_json::Value,
) -> (StatusCode, serde_json::Value) {
    let mut rb = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(t) = token {
        rb = rb.header(header::COOKIE, format!("token={t}"));
    }
    let res = app
        .clone()
        .oneshot(rb.body(json_body(body)).unwrap())
        .await
        .unwrap();
    let status = res.status();
    (status, body_json(res).await)
}

#[tokio::test]
async fn share_flow() {
    let db_path =
        std::env::temp_dir().join(format!("ravaa-drive-test-share-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&db_path);
    let pool = db::connect(&db_path).await.expect("buka db");

    let hash = bcrypt::hash("secret123", 12).unwrap();
    for (id, email, name) in [
        ("owner-1", "owner@ravaa.local", "Owner"),
        ("guest-1", "guest@ravaa.local", "Guest"),
    ] {
        sqlx::query(
            "INSERT INTO User (id, email, password, fullName, role, storageLimit, storageUsed, isActive, createdAt, updatedAt) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(id)
        .bind(email)
        .bind(&hash)
        .bind(name)
        .bind("user")
        .bind(5_368_709_120i64)
        .bind(0i64)
        .bind(true)
        .bind(db::prisma_now())
        .bind(db::prisma_now())
        .execute(&pool)
        .await
        .expect("insert user");
    }
    sqlx::query(
        "INSERT INTO \"Group\" (id, name, description, createdAt, updatedAt) VALUES (?, ?, ?, ?, ?)",
    )
    .bind("group-1")
    .bind("Keluarga")
    .bind(None::<String>)
    .bind(db::prisma_now())
    .bind(db::prisma_now())
    .execute(&pool)
    .await
    .expect("insert group");

    let app = build_app(AppState::new(Arc::new(test_config(db_path.clone())), pool));
    let t1 = login(&app, "owner@ravaa.local", "secret123").await;
    let t2 = login(&app, "guest@ravaa.local", "secret123").await;

    // File milik owner lewat rute create.
    let (st, v) = send_json(
        &app,
        "POST",
        "/api/files/create",
        Some(&t1),
        serde_json::json!({ "name": "catatan.txt", "content": "halo" }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "create: {v}");
    let file_id = v["data"]["file"]["id"].as_str().unwrap().to_string();

    // 1. Validasi permission.
    let (st, v) = send_json(
        &app,
        "POST",
        "/api/share",
        Some(&t1),
        serde_json::json!({ "fileId": file_id, "permission": "admin" }),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert_eq!(
        v["error"],
        "Invalid permission — must be view, comment, or edit"
    );

    // 2. Tanpa fileId/folderId → 400.
    let (st, v) = send_json(
        &app,
        "POST",
        "/api/share",
        Some(&t1),
        serde_json::json!({ "permission": "view" }),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert_eq!(v["error"], "fileId or folderId required");

    // 3. File milik orang lain → 403.
    let (st, v) = send_json(
        &app,
        "POST",
        "/api/share",
        Some(&t2),
        serde_json::json!({ "fileId": file_id }),
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    assert_eq!(v["error"], "Access denied");

    // 4. Create LINK share — quirk: visibility tetap PRIVATE, shareToken 32-hex.
    let (st, v) = send_json(
        &app,
        "POST",
        "/api/share",
        Some(&t1),
        serde_json::json!({ "fileId": file_id, "permission": "view" }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "create link: {v}");
    assert_eq!(v["success"], true);
    let link_share_id = v["data"]["share"]["id"].as_str().unwrap().to_string();
    let token32 = v["data"]["share"]["shareToken"].as_str().unwrap();
    assert_eq!(
        token32.len(),
        32,
        "shareToken randomBytes(16).hex = 32 char"
    );
    assert!(token32.chars().all(|c| c.is_ascii_hexdigit()));
    assert_eq!(
        v["data"]["share"]["visibility"], "PRIVATE",
        "quirk: body visibility diabaikan route"
    );
    assert_eq!(v["data"]["share"]["viewCount"], 0);
    assert_eq!(v["data"]["share"]["allowDownload"], true);
    assert_eq!(v["data"]["share"]["passwordHash"], serde_json::Value::Null);
    // sharedBy ter-attach, sharedWith null.
    assert_eq!(v["data"]["share"]["sharedBy"]["id"], "owner-1");
    assert_eq!(v["data"]["share"]["sharedBy"]["email"], "owner@ravaa.local");
    assert_eq!(v["data"]["share"]["sharedWith"], serde_json::Value::Null);
    // Urutan kunci = urutan kolom schema.prisma (preserve_order).
    let s = serde_json::to_string(&v["data"]["share"]).unwrap();
    let pos = |k: &str| s.find(&format!("\"{k}\"")).expect(k);
    assert!(pos("id") < pos("shareableType"));
    assert!(pos("shareableType") < pos("sharedById"));
    assert!(pos("sharedWithId") < pos("shareToken"));
    assert!(pos("permission") < pos("passwordHash"));
    assert!(pos("viewCount") < pos("revokedAt"));
    assert!(pos("createdAt") < pos("updatedAt"));
    assert!(pos("updatedAt") < pos("sharedBy"));
    assert!(pos("sharedBy") < pos("sharedWith"));

    // 5. Create share ke user via email.
    let (st, v) = send_json(
        &app,
        "POST",
        "/api/share",
        Some(&t1),
        serde_json::json!({ "fileId": file_id, "email": "guest@ravaa.local", "permission": "edit" }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "create email: {v}");
    let email_share_id = v["data"]["share"]["id"].as_str().unwrap().to_string();
    assert_eq!(v["data"]["share"]["sharedWithId"], "guest-1");
    assert_eq!(v["data"]["share"]["sharedWith"]["id"], "guest-1");
    assert_eq!(v["data"]["share"]["permission"], "edit");

    // 6. Email tak dikenal → 404; ke diri sendiri → 400.
    let (st, v) = send_json(
        &app,
        "POST",
        "/api/share",
        Some(&t1),
        serde_json::json!({ "fileId": file_id, "email": "ghost@ravaa.local" }),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    assert_eq!(v["error"], "User not found");
    let (st, v) = send_json(
        &app,
        "POST",
        "/api/share",
        Some(&t1),
        serde_json::json!({ "fileId": file_id, "email": "owner@ravaa.local" }),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert_eq!(v["error"], "Cannot share with yourself");

    // 7. Share ke group.
    let (st, v) = send_json(
        &app,
        "POST",
        "/api/share",
        Some(&t1),
        serde_json::json!({ "fileId": file_id, "groupId": "group-1" }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "create group: {v}");
    assert_eq!(v["data"]["share"]["sharedWithGroupId"], "group-1");
    let (st, v) = send_json(
        &app,
        "POST",
        "/api/share",
        Some(&t1),
        serde_json::json!({ "fileId": file_id, "groupName": "TidakAda" }),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    assert_eq!(v["error"], "Group not found");

    // 8. GET list owner: semua share yang dia buat (link + email + group),
    //    noteId → 410.
    let (st, v) = get_json(&app, &format!("/api/share?fileId={file_id}"), &t1).await;
    assert_eq!(st, StatusCode::OK);
    let shares = v["data"]["shares"].as_array().unwrap();
    assert_eq!(shares.len(), 3, "owner melihat 3 share-nya: {v}");
    assert!(shares.iter().all(|s| s["sharedById"] == "owner-1"));
    let (st, v) = get_json(&app, "/api/share?noteId=n1", &t1).await;
    assert_eq!(st, StatusCode::GONE);
    assert_eq!(v["error"], "Notes moved to Ravaa-Note service (port 3003)");

    // 9. GET list guest: hanya share di mana dia penerima.
    let (st, v) = get_json(&app, &format!("/api/share?fileId={file_id}"), &t2).await;
    assert_eq!(st, StatusCode::OK);
    let shares = v["data"]["shares"].as_array().unwrap();
    assert_eq!(shares.len(), 1, "guest melihat 1 share: {v}");
    assert_eq!(shares[0]["id"], email_share_id);

    // 10. GET /api/files/shared guest → file owner tampil.
    let (st, v) = get_json(&app, "/api/files/shared", &t2).await;
    assert_eq!(st, StatusCode::OK);
    let files = v["data"]["files"].as_array().unwrap();
    assert_eq!(files.len(), 1, "guest melihat 1 file shared: {v}");
    assert_eq!(files[0]["id"], file_id);
    assert_eq!(files[0]["name"], "catatan.txt");
    // Tanpa sesi → 401.
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/files/shared")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

    // 11. bulk-remove oleh guest → 1 baris, lalu list kosong.
    let (st, v) = send_json(
        &app,
        "POST",
        "/api/share/bulk-remove",
        Some(&t2),
        serde_json::json!({ "fileIds": [file_id] }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "bulk-remove: {v}");
    assert_eq!(v["data"]["removed"], 1);
    let (st, v) = get_json(&app, "/api/files/shared", &t2).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["data"]["files"].as_array().unwrap().len(), 0);
    // Penerima berhenti melihat share-nya…
    let (st, v) = get_json(&app, &format!("/api/share?fileId={file_id}"), &t2).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["data"]["shares"].as_array().unwrap().len(), 0);
    // …tapi pemilik masih melihatnya (Google Drive behavior).
    let (st, v) = get_json(&app, &format!("/api/share?fileId={file_id}"), &t1).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["data"]["shares"].as_array().unwrap().len(), 3);
    // Bulk kosong → 400.
    let (st, v) = send_json(
        &app,
        "POST",
        "/api/share/bulk-remove",
        Some(&t2),
        serde_json::json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert_eq!(v["error"], "No items provided");

    // 12. DELETE share email (bukan LINK) → hard delete, balas tanpa data.
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri(format!("/api/share/{email_share_id}"))
                .header(header::COOKIE, format!("token={t1}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let v = body_json(res).await;
    assert_eq!(v, serde_json::json!({ "success": true }));
    let (st, v) = get_json(&app, &format!("/api/share?fileId={file_id}"), &t1).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(
        v["data"]["shares"].as_array().unwrap().len(),
        2,
        "share email terhapus permanen"
    );

    // 13. DELETE share LINK → soft revoke (revokedAt terisi, baris tetap).
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri(format!("/api/share/{link_share_id}"))
                .header(header::COOKIE, format!("token={t1}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let v = body_json(res).await;
    assert_eq!(v, serde_json::json!({ "success": true }));

    // 14. DELETE share milik orang lain → 403; tak dikenal → 404; tanpa sesi → 401.
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri(format!("/api/share/{link_share_id}"))
                .header(header::COOKIE, format!("token={t2}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    let v = body_json(res).await;
    assert_eq!(v["error"], "Access denied");
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri("/api/share/tidak-ada")
                .header(header::COOKIE, format!("token={t1}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    let v = body_json(res).await;
    assert_eq!(v["error"], "Share not found");
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri(format!("/api/share/{link_share_id}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

    let _ = std::fs::remove_file(&db_path);
}
