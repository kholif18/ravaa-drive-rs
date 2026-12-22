#![cfg(not(feature = "postgres"))]
//! Integration test Fase 3: WOPI + launcher office.
//!
//! Mirror `app/api/wopi/**/route.ts` + `app/office/[fileId]/page.tsx` lama:
//! CheckFileInfo (field persis), GetFile/PutFile (alur simpan = content
//! route), 501 lock/rename, izin owner/share, launcher (plugin, format
//! office, discovery Collabora palsu → URL final + roundtrip token).

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use ravaa_server::{
    build_app,
    config::{Config, CorsOrigins},
    db,
    state::AppState,
    wopi,
};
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

fn json_body(value: serde_json::Value) -> Body {
    Body::from(serde_json::to_vec(&value).unwrap())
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

/// GET mentah (tanpa parsing body).
async fn get_raw(
    app: &axum::Router,
    uri: &str,
    cookie: Option<&str>,
) -> (StatusCode, Vec<u8>, String) {
    let mut rb = Request::builder().uri(uri);
    if let Some(c) = cookie {
        rb = rb.header(header::COOKIE, c);
    }
    let res = app
        .clone()
        .oneshot(rb.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let ctype = res
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let bytes = to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap()
        .to_vec();
    (status, bytes, ctype)
}

async fn get_json(
    app: &axum::Router,
    uri: &str,
    cookie: Option<&str>,
) -> (StatusCode, serde_json::Value) {
    let (status, bytes, _) = get_raw(app, uri, cookie).await;
    let text = String::from_utf8_lossy(&bytes);
    let v = serde_json::from_str(&text).unwrap_or_else(|_| panic!("bukan JSON: {text}"));
    (status, v)
}

/// POST JSON mentah.
async fn post_json(
    app: &axum::Router,
    uri: &str,
    cookie: Option<&str>,
    body: serde_json::Value,
) -> (StatusCode, serde_json::Value) {
    let mut rb = Request::builder()
        .method("POST")
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(c) = cookie {
        rb = rb.header(header::COOKIE, c);
    }
    let res = app
        .clone()
        .oneshot(rb.body(json_body(body)).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let bytes = to_bytes(res.into_body(), usize::MAX).await.unwrap();
    let text = String::from_utf8_lossy(&bytes);
    let v = serde_json::from_str(&text).unwrap_or_else(|_| panic!("bukan JSON: {text}"));
    (status, v)
}

/// POST byte mentah (PutFile WOPI tanpa content-type khusus).
async fn post_bytes(app: &axum::Router, uri: &str, data: &[u8]) -> StatusCode {
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(uri)
                .body(Body::from(data.to_vec()))
                .unwrap(),
        )
        .await
        .unwrap();
    res.status()
}

/// Server discovery Collabora palsu (1-request, cukup untuk launcher).
async fn spawn_discovery(xml: &'static str) -> u16 {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let mut buf = [0u8; 4096];
            let _ = tokio::io::AsyncReadExt::read(&mut sock, &mut buf).await;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                xml.len(),
                xml
            );
            let _ = tokio::io::AsyncWriteExt::write_all(&mut sock, resp.as_bytes()).await;
            let _ = tokio::io::AsyncWriteExt::shutdown(&mut sock).await;
        }
    });
    port
}

#[tokio::test]
async fn wopi_flow() {
    // Launcher memakai COLLABORA_URL dari environment — dikunci manual di
    // test ini (binary test terpisah per file, aman dari race).
    std::env::remove_var("COLLABORA_URL");
    std::env::remove_var("COLLABORA_URL_LAN");
    std::env::remove_var("COLLABORA_URL_TUNNEL");
    std::env::remove_var("WOPI_INTERNAL_URL");

    let id = std::process::id();
    let db_path = std::path::PathBuf::from(":memory:");
    let upload_dir = std::env::temp_dir().join(format!("ravaa-test-wopi-uploads-{id}"));
    let _ = std::fs::remove_dir_all(&upload_dir);
    let pool = db::connect(&db_path).await.expect("buka db");

    // ── Seed: owner + admin + file docx (ada byte fisik) + file trashed ──
    let hash = bcrypt::hash("secret123", 12).unwrap();
    for (id, email, role) in [
        ("owner-1", "owner@ravaa.local", "user"),
        ("admin-1", "admin@ravaa.local", "admin"),
    ] {
        sqlx::query(
            "INSERT INTO User (id, email, password, fullName, role, storageLimit, storageUsed, isActive, createdAt, updatedAt) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(id)
        .bind(email)
        .bind(&hash)
        .bind(id)
        .bind(role)
        .bind(5_368_709_120i64)
        .bind(0i64)
        .bind(true)
        .bind(db::prisma_now())
        .bind(db::prisma_now())
        .execute(&pool)
        .await
        .expect("insert user");
    }

    std::fs::create_dir_all(upload_dir.join("wopi")).unwrap();
    std::fs::write(upload_dir.join("wopi/laporan.docx"), b"BYTES-LAMA").unwrap();
    std::fs::write(upload_dir.join("wopi/arsip.docx"), b"ARSIP-LAMA").unwrap();

    for (fid, name, trashed) in [
        ("file-docx", "laporan.docx", false),
        ("file-md", "catatan.md", false),
        ("file-trash", "arsip.docx", true),
    ] {
        sqlx::query(
            "INSERT INTO File (id, name, filePath, fileSize, mimeType, ownerId, isTrashed, storageLocation, createdAt, updatedAt) \
             VALUES (?, ?, ?, ?, ?, ?, ?, NULL, ?, ?)",
        )
        .bind(fid)
        .bind(name)
        .bind(format!("wopi/{name}"))
        .bind(if trashed { 9i64 } else { 10i64 })
        .bind(if name.ends_with(".md") { "text/markdown" } else { "application/vnd.openxmlformats-officedocument.wordprocessingml.document" })
        .bind("owner-1")
        .bind(trashed)
        .bind(db::prisma_now())
        .bind(db::prisma_now())
        .execute(&pool)
        .await
        .expect("insert file");
    }

    // Share view-only ke file-docx (untuk jalur shareToken).
    sqlx::query(
        "INSERT INTO Share (id, shareableType, shareableId, sharedById, visibility, permission, shareToken, updatedAt) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind("share-1")
    .bind("file")
    .bind("file-docx")
    .bind("owner-1")
    .bind("LINK")
    .bind("view")
    .bind("share-token-view")
    .bind(db::prisma_now())
    .execute(&pool)
    .await
    .expect("insert share");

    let state = AppState::new(
        Arc::new(test_config(db_path.clone(), upload_dir.clone())),
        pool.clone(),
    );
    let app = build_app(state.clone());
    let t_owner = login(&app, "owner@ravaa.local", "secret123").await;
    let t_admin = login(&app, "admin@ravaa.local", "secret123").await;
    let owner_cookie = format!("token={t_owner}");
    let admin_cookie = format!("token={t_admin}");

    // ── 1. CheckFileInfo — field persis route lama ───────────────────────
    let tok = wopi::create_wopi_token(&state, "file-docx", Some("owner-1"), None).unwrap();
    let (st, v) = get_json(
        &app,
        &format!("/api/wopi/files/file-docx?access_token={tok}"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["BaseFileName"], "laporan.docx");
    assert_eq!(v["Size"], 10);
    assert!(v["Version"].as_str().unwrap().parse::<i64>().is_ok());
    assert_eq!(v["OwnerId"], "owner-1");
    assert_eq!(v["UserId"], "owner-1");
    assert_eq!(v["UserFriendlyName"], "owner-1");
    assert_eq!(v["UserCanWrite"], true);
    assert_eq!(v["UserCanNotWriteRelative"], false);
    assert_eq!(v["ReadOnly"], false);
    assert_eq!(v["SupportsUpdate"], true);
    assert_eq!(v["IsAnonymousUser"], false);
    assert_eq!(v["HidePrintOption"], false);
    assert_eq!(v["HideSaveOption"], false);

    // ── 2. POST CheckFileInfo → 501 (lock/rename/saas tidak didukung) ───
    let (st, v) = post_json(
        &app,
        "/api/wopi/files/file-docx",
        None,
        serde_json::json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_IMPLEMENTED);
    assert_eq!(v["error"], "Not implemented");
    assert!(
        v.get("success").is_none(),
        "body WOPI tanpa envelope success"
    );

    // ── 3. GetFile — byte + content-type ─────────────────────────────────
    let (st, bytes, ctype) = get_raw(
        &app,
        &format!("/api/wopi/files/file-docx/contents?access_token={tok}"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(bytes, b"BYTES-LAMA");
    assert!(
        ctype.starts_with("application/vnd.openxmlformats"),
        "{ctype}"
    );

    // ── 4. PutFile — simpan hasil edit (versi lama + update baris) ───────
    let st = post_bytes(
        &app,
        &format!("/api/wopi/files/file-docx/contents?access_token={tok}"),
        b"BYTES-BARU-YANG-LEBIH-PANJANG",
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let row =
        sqlx::query("SELECT fileSize, contentHash, filePath FROM File WHERE id = 'file-docx'")
            .fetch_one(&pool)
            .await
            .unwrap();
    let size: i64 = row.get("fileSize");
    assert_eq!(size, 29);
    let ch: Option<String> = row.get("contentHash");
    assert!(ch.is_none(), "contentHash di-reset");
    assert_eq!(
        std::fs::read(upload_dir.join("wopi/laporan.docx")).unwrap(),
        b"BYTES-BARU-YANG-LEBIH-PANJANG"
    );
    // Byte lama hidup di FileVersion dengan path sendiri.
    let ver = sqlx::query("SELECT filePath, fileSize FROM FileVersion WHERE fileId = 'file-docx'")
        .fetch_one(&pool)
        .await
        .unwrap();
    let ver_rel: String = ver.get("filePath");
    assert_ne!(
        ver_rel, "wopi/laporan.docx",
        "versi tak boleh menunjuk path aktif"
    );
    assert_eq!(
        std::fs::read(upload_dir.join(&ver_rel)).unwrap(),
        b"BYTES-LAMA"
    );
    let ver_size: i64 = ver.get("fileSize");
    assert_eq!(ver_size, 10);

    // ── 5. Token salah / hilang / fileId beda ────────────────────────────
    let (st, v) = get_json(&app, "/api/wopi/files/file-docx", None).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
    assert_eq!(v["error"], "Missing access token");
    let wrong = wopi::create_wopi_token(&state, "file-md", Some("owner-1"), None).unwrap();
    let (st, v) = get_json(
        &app,
        &format!("/api/wopi/files/file-docx?access_token={wrong}"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
    assert_eq!(v["error"], "Invalid access token");

    // ── 5b. Token kedaluwarsa → 401 ──────────────────────────────────────
    let wopi_secret = std::env::var("COLLABORA_WOPI_SECRET")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "ravaa-drive-wopi-secret-key".to_string());
    let now_ts = chrono::Utc::now().timestamp();
    let enc_key = jsonwebtoken::EncodingKey::from_secret(wopi_secret.as_bytes()).unwrap();
    let expired = jsonwebtoken::encode(
        &jsonwebtoken::Header::new(jsonwebtoken::Algorithm::HS256),
        &wopi::WopiClaims {
            file_id: "file-docx".into(),
            user_id: Some("owner-1".into()),
            share_token: None,
            exp: (now_ts - 3600) as u64,
            iat: Some((now_ts - 7200) as u64),
        },
        &enc_key,
    )
    .unwrap();
    let (st, v) = get_json(
        &app,
        &format!("/api/wopi/files/file-docx?access_token={expired}"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::UNAUTHORIZED, "token kedaluwarsa: {v}");
    assert_eq!(v["error"], "Invalid access token");

    // ── 6. File trashed → 404 ────────────────────────────────────────────
    let tok_trash = wopi::create_wopi_token(&state, "file-trash", Some("owner-1"), None).unwrap();
    let (st, v) = get_json(
        &app,
        &format!("/api/wopi/files/file-trash?access_token={tok_trash}"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    assert_eq!(v["error"], "File not found");

    // ── 7. Share view-only: boleh baca, ditulis ditolak ──────────────────
    let tok_share =
        wopi::create_wopi_token(&state, "file-docx", None, Some("share-token-view")).unwrap();
    let (st, v) = get_json(
        &app,
        &format!("/api/wopi/files/file-docx?access_token={tok_share}"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["UserCanWrite"], false);
    assert_eq!(v["ReadOnly"], true);
    assert_eq!(v["IsAnonymousUser"], true);
    assert_eq!(v["UserId"], "anonymous");
    assert_eq!(
        v["UserFriendlyName"], "owner-1",
        "guest: nama pemilik sbg fallback"
    );
    let st = post_bytes(
        &app,
        &format!("/api/wopi/files/file-docx/contents?access_token={tok_share}"),
        b"HAK-TAK-BOLEH",
    )
    .await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    // ── 8. Launcher: tanpa sesi & tanpa token → 401 unauthenticated ─────
    let (st, v) = get_json(&app, "/api/office/file-docx", None).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
    assert_eq!(v["code"], "unauthenticated");

    // ── 9. Launcher: user tanpa plugin office → 403 plugin ───────────────
    let (st, v) = get_json(&app, "/api/office/file-docx", Some(&owner_cookie)).await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    assert_eq!(v["code"], "plugin");

    // Owner diberi plugin office — langkah launcher berikut memakai
    // cookie owner (admin bukan pemilik file root → kini ditolak,
    // lihat langkah 11b).
    {
        let now = db::prisma_now();
        sqlx::query(
            "INSERT INTO UserPlugin (id, userId, pluginId, enabled, createdAt, updatedAt) \
             VALUES ('up-owner-office', 'owner-1', 'office', 1, ?, ?)",
        )
        .bind(&now)
        .bind(&now)
        .execute(&pool)
        .await
        .expect("insert userplugin office owner");
    }

    // ── 10. Launcher: bukan format office → 404 not_office ───────────────
    let (st, v) = get_json(&app, "/api/office/file-md", Some(&admin_cookie)).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    assert_eq!(v["code"], "not_office");

    // ── 11. Launcher: Collabora belum dikonfigurasi ─────────────────────
    let (st, v) = get_json(&app, "/api/office/file-docx", Some(&owner_cookie)).await;
    assert_eq!(st, StatusCode::NOT_IMPLEMENTED, "{v}");
    assert_eq!(v["code"], "not_configured");

    // ── 11b. Admin BUKAN pemilik file root → 403 denied (regresi quirk
    // folder_permission(None)=Owner pada can_view_file).
    let (st, v) = get_json(&app, "/api/office/file-docx", Some(&admin_cookie)).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "{v}");
    assert_eq!(v["code"], "denied");

    // ── 12. Launcher share guest: lewati plugin → not_configured ─────────
    let (st, v) = get_json(&app, "/api/office/file-docx?token=share-token-view", None).await;
    assert_eq!(st, StatusCode::NOT_IMPLEMENTED, "{v}");
    assert_eq!(v["code"], "not_configured");

    // ── 13. Discovery palsu → URL editor final + roundtrip token ─────────
    let xml = "<wopi-discovery>\
               <action name=\"edit\" urlsrc=\"https://collabora.example/browser/abc123/cool.html?\"/>\
               <action name=\"view\" urlsrc=\"https://collabora.example/browser/abc123/cool.html?\"/>\
               </wopi-discovery>";
    let port = spawn_discovery(Box::leak(xml.to_string().into_boxed_str())).await;
    std::env::set_var("COLLABORA_URL", format!("http://127.0.0.1:{port}"));

    let (st, v) = get_json(&app, "/api/office/file-docx", Some(&owner_cookie)).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let url = v["data"]["url"].as_str().unwrap().to_string();
    // Origin template (https://collabora.example) dinormalisasi ke URL
    // Collabora menghadap browser — tanpa itu LAN http akan ERR_SSL.
    assert!(
        url.starts_with(&format!(
            "http://127.0.0.1:{port}/browser/abc123/cool.html?"
        )),
        "url = {url}"
    );
    assert!(url.contains("access_token="), "url = {url}");
    assert!(
        url.contains("WOPISrc=http%3A%2F%2Fapp%3A2713%2Fapi%2Fwopi%2Ffiles%2Ffile-docx"),
        "url = {url}"
    );

    // Ambil access_token dari URL → pakai persis seperti Collabora.
    let at = url
        .split("access_token=")
        .nth(1)
        .and_then(|s| s.split('&').next())
        .expect("access_token di url")
        .to_string();
    let (st, v) = get_json(
        &app,
        &format!("/api/wopi/files/file-docx?access_token={at}"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "roundtrip token: {v}");
    assert_eq!(v["BaseFileName"], "laporan.docx");

    std::env::remove_var("COLLABORA_URL");
    let _ = std::fs::remove_dir_all(&upload_dir);
}
