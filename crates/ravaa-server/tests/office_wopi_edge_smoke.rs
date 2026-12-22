#![cfg(not(feature = "postgres"))]
//! Coverage lanjutan `wopi.rs` + `office.rs` — cabang di luar alur utama
//! `wopi_smoke.rs`:
//! - `create/verify_wopi_token`: secret dari env; production tanpa secret
//!   → create 500, verify None;
//! - `resolve_wopi_permission` langsung: file hilang/trashed, user tanpa
//!   akses, share view/edit, share folder leluhur, share expired/tak
//!   dikenal/tipe asing, tanpa identitas;
//! - `get_collabora_url_for_request`: tunnel (APP_URL) > LAN
//!   (localhost/IP:port) > fallback; `get_wopi_internal_url` env;
//! - `extract_action_url`: names berkelompok, `&amp;`, `<actionfoo`,
//!   tag tak berakhir, tanpa '>';
//! - HTTP WOPI: CheckFileInfo ghost (404) & denied (401) & nama berpath
//!   (BaseFileName daun), GetFile denied/trashed (401 — cek izin sebelum
//!   muat baris) & byte hilang (500), PutFile kuota-sesi (400) dan
//!   byte-lama hilang (500) serta tulis versi gagal (500);
//! - launcher office: file hilang/trashed (404 not_found), denied (403),
//!   discovery mati (502), discovery HTTP 500 (502), discovery tanpa aksi
//!   edit (502), pemisah `?`/`&` template, placeholder
//!   `[FILEID]`/`[ACCESS_TOKEN]`, origin sama tak diubah, dan kegagalan
//!   buat token pada mode production (500 internal).
//!
//! Satu fungsi test sekuensial: kedua modul membaca env proses
//! (`COLLABORA_URL*`, `APP_URL`, `COLLABORA_WOPI_SECRET`) yang dimanipulasi
//! di sepanjang test — paralel akan balapan.

use axum::{
    body::{to_bytes, Body},
    http::{header, HeaderMap, Request, StatusCode},
};
use ravaa_server::build_app;
use ravaa_server::error::ApiError;
use ravaa_server::state::AppState;
use ravaa_server::test_support::TestFixture;
use ravaa_server::wopi;
use std::sync::Arc;
use tower::ServiceExt;

const ENV_KEYS: [&str; 7] = [
    "COLLABORA_URL",
    "COLLABORA_URL_LAN",
    "COLLABORA_URL_TUNNEL",
    "COLLABORA_INTERNAL_URL",
    "APP_URL",
    "WOPI_INTERNAL_URL",
    "COLLABORA_WOPI_SECRET",
];

fn clear_env() {
    for k in ENV_KEYS {
        std::env::remove_var(k);
    }
}

async fn get_raw(app: &axum::Router, uri: &str, cookie: Option<&str>) -> (StatusCode, Vec<u8>) {
    let mut req = Request::builder().uri(uri);
    if let Some(t) = cookie {
        req = req.header(header::COOKIE, format!("token={t}"));
    }
    let res = app
        .clone()
        .oneshot(req.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let st = res.status();
    let bytes = to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap()
        .to_vec();
    (st, bytes)
}

async fn get_json(
    app: &axum::Router,
    uri: &str,
    cookie: Option<&str>,
) -> (StatusCode, serde_json::Value) {
    let (st, bytes) = get_raw(app, uri, cookie).await;
    let text = String::from_utf8_lossy(&bytes);
    (
        st,
        serde_json::from_str(&text).unwrap_or(serde_json::Value::Null),
    )
}

async fn put_raw(
    app: &axum::Router,
    uri: &str,
    cookie: Option<&str>,
    data: &[u8],
) -> (StatusCode, Vec<u8>) {
    let mut req = Request::builder().method("POST").uri(uri);
    if let Some(t) = cookie {
        req = req.header(header::COOKIE, format!("token={t}"));
    }
    let res = app
        .clone()
        .oneshot(req.body(Body::from(data.to_vec())).unwrap())
        .await
        .unwrap();
    let st = res.status();
    let bytes = to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap()
        .to_vec();
    (st, bytes)
}

/// Server HTTP palsu satu-respons-untuk-semua-request (discovery Collabora).
async fn spawn_http(status: u16, body: &'static str) -> u16 {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let mut buf = [0u8; 4096];
            let _ = tokio::io::AsyncReadExt::read(&mut sock, &mut buf).await;
            let reason = if status == 200 { "OK" } else { "ERR" };
            let resp = format!(
                "HTTP/1.1 {status} {reason}\r\nContent-Type: text/xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = tokio::io::AsyncWriteExt::write_all(&mut sock, resp.as_bytes()).await;
            let _ = tokio::io::AsyncWriteExt::shutdown(&mut sock).await;
        }
    });
    port
}

fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

/// Seperti [`spawn_http`] tetapi body dibangun dari port server sendiri
/// (untuk template yang origin-nya harus sama persis dengan base URL).
async fn spawn_http_dyn<F>(status: u16, make: F) -> u16
where
    F: Fn(u16) -> String + Send + 'static,
{
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let body: &'static str = leak(make(port));
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let mut buf = [0u8; 4096];
            let _ = tokio::io::AsyncReadExt::read(&mut sock, &mut buf).await;
            let reason = if status == 200 { "OK" } else { "ERR" };
            let resp = format!(
                "HTTP/1.1 {status} {reason}\r\nContent-Type: text/xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = tokio::io::AsyncWriteExt::write_all(&mut sock, resp.as_bytes()).await;
            let _ = tokio::io::AsyncWriteExt::shutdown(&mut sock).await;
        }
    });
    port
}

#[tokio::test]
async fn office_wopi_permission_url_and_launch_edges() {
    clear_env();
    let fx = TestFixture::new("officewopi").await.unwrap();
    fx.seed_user(
        "ow1",
        "ow-owner@ravaa.local",
        "secret123",
        "user",
        5_368_709_120,
    )
    .await
    .unwrap();
    fx.seed_user(
        "ow2",
        "ow-other@ravaa.local",
        "secret123",
        "user",
        5_368_709_120,
    )
    .await
    .unwrap();
    fx.seed_user(
        "owadm",
        "ow-admin@ravaa.local",
        "secret123",
        "admin",
        5_368_709_120,
    )
    .await
    .unwrap();
    let state = AppState::new(Arc::new(fx.config()), fx.pool());
    let app = fx.app();
    let t1 = fx
        .login(&app, "ow-owner@ravaa.local", "secret123")
        .await
        .unwrap();
    let t2 = fx
        .login(&app, "ow-other@ravaa.local", "secret123")
        .await
        .unwrap();
    let tadm = fx
        .login(&app, "ow-admin@ravaa.local", "secret123")
        .await
        .unwrap();

    // Plugin office aktif untuk ow2 (untuk cabang denied launcher).
    {
        let now = ravaa_server::db::prisma_now();
        sqlx::query("INSERT INTO UserPlugin (id, userId, pluginId, enabled, createdAt, updatedAt) VALUES ('up-ow2', 'ow2', 'office', 1, ?, ?)")
            .bind(&now).bind(&now).execute(&fx.pool()).await.unwrap();
    }

    let up = fx.upload_dir().join("w2");
    std::fs::create_dir_all(&up).unwrap();
    for (name, bytes) in [
        ("doc.docx", b"DOCBYTES".as_slice()),
        ("leaf.docx", b"LEAF".as_slice()),
        ("quota.docx", b"Q".as_slice()),
        ("ver.docx", b"VEROLD".as_slice()),
        ("trash.docx", b"TRASH".as_slice()),
        ("admindoc.docx", b"ADMINDOC".as_slice()),
    ] {
        std::fs::write(up.join(name), bytes).unwrap();
    }

    let now = ravaa_server::db::prisma_now();
    let seed_file = |id: &'static str,
                     name: &'static str,
                     folder: Option<&'static str>,
                     rel: &'static str,
                     trashed: bool,
                     size: i64| {
        let pool = fx.pool();
        let now2 = now.clone();
        async move {
            sqlx::query("INSERT INTO File (id, name, folderId, ownerId, filePath, storageLocation, mimeType, fileSize, isTrashed, createdAt, updatedAt) VALUES (?, ?, ?, 'ow1', ?, NULL, 'application/vnd.openxmlformats-officedocument.wordprocessingml.document', ?, ?, ?, ?)")
                .bind(id).bind(name).bind(folder).bind(rel).bind(size).bind(trashed).bind(&now2).bind(&now2)
                .execute(&pool).await.expect("seed file");
        }
    };
    let seed_folder = |id: &'static str, parent: Option<&'static str>| {
        let pool = fx.pool();
        let now2 = now.clone();
        async move {
            sqlx::query("INSERT INTO Folder (id, name, parentId, ownerId, isTrashed, createdAt, updatedAt) VALUES (?, ?, ?, 'ow1', 0, ?, ?)")
                .bind(id).bind(id).bind(parent).bind(&now2).bind(&now2)
                .execute(&pool).await.expect("seed folder");
        }
    };
    seed_folder("w-fold", None).await;
    seed_folder("w-sub", Some("w-fold")).await;
    seed_file("w-doc", "doc.docx", Some("w-fold"), "w2/doc.docx", false, 8).await;
    seed_file(
        "w-admindoc",
        "admindoc.docx",
        None,
        "w2/admindoc.docx",
        false,
        8,
    )
    .await;
    // Launcher bahagia memakai admin sebagai PEMILIK file (pasca-fix
    // can_view_file, admin asing tak lagi lolos di file root).
    sqlx::query("UPDATE File SET ownerId = 'owadm' WHERE id = 'w-admindoc'")
        .execute(&fx.pool())
        .await
        .unwrap();
    seed_file("w-rootfile", "rootfile.docx", None, "w2/doc.docx", false, 8).await;
    seed_file("w-leaf", "sub/leaf.docx", None, "w2/leaf.docx", false, 4).await;
    seed_file(
        "w-subdoc",
        "subdoc.docx",
        Some("w-sub"),
        "w2/doc.docx",
        false,
        8,
    )
    .await;
    seed_file("w-quota", "quota.docx", None, "w2/quota.docx", false, 1).await;
    seed_file("w-ver", "ver.docx", None, "w2/ver.docx", false, 6).await;
    seed_file("w-trash", "trash.docx", None, "w2/trash.docx", true, 5).await;
    seed_file(
        "w-ghost",
        "ghost.docx",
        None,
        "w2/tidak-ada.docx",
        false,
        10,
    )
    .await;

    let seed_share = |id: &'static str,
                      stype: &'static str,
                      sid: &'static str,
                      perm: &'static str,
                      token: &'static str,
                      expires: Option<&'static str>| {
        let pool = fx.pool();
        let now2 = now.clone();
        async move {
            sqlx::query("INSERT INTO Share (id, shareableType, shareableId, sharedById, visibility, permission, shareToken, expiresAt, updatedAt) VALUES (?, ?, ?, 'ow1', 'LINK', ?, ?, ?, ?)")
                .bind(id).bind(stype).bind(sid).bind(perm).bind(token).bind(expires).bind(&now2)
                .execute(&pool).await.expect("seed share");
        }
    };
    seed_share("s-wview", "file", "w-doc", "view", "tok-wview", None).await;
    seed_share("s-wedit", "file", "w-doc", "edit", "tok-wedit", None).await;
    seed_share("s-wfold", "folder", "w-fold", "edit", "tok-wfold", None).await;
    seed_share(
        "s-wexp",
        "file",
        "w-doc",
        "edit",
        "tok-wexp",
        Some("2020-01-01T00:00:00.000+00:00"),
    )
    .await;
    seed_share("s-wweird", "weird", "w-doc", "edit", "tok-wweird", None).await;

    // ── resolve_wopi_permission langsung ───────────────────────────────
    let perm = wopi::resolve_wopi_permission(&state, "w-doc", Some("ow1"), None)
        .await
        .unwrap();
    assert!(perm.can_view && perm.can_edit, "pemilik");
    let perm = wopi::resolve_wopi_permission(&state, "w-doc", Some("ow2"), None)
        .await
        .unwrap();
    assert!(
        !perm.can_view && !perm.can_edit,
        "asing tanpa share (file dalam folder)"
    );
    // Regresi quirk root: file di root milik ow1 tak terbaca ow2.
    let perm = wopi::resolve_wopi_permission(&state, "w-rootfile", Some("ow2"), None)
        .await
        .unwrap();
    assert!(
        !perm.can_view && !perm.can_edit,
        "asing tanpa share (file root)"
    );
    let perm = wopi::resolve_wopi_permission(&state, "w-rootfile", Some("ow1"), None)
        .await
        .unwrap();
    assert!(
        perm.can_view && perm.can_edit,
        "pemilik file root tetap penuh"
    );
    let perm = wopi::resolve_wopi_permission(&state, "ghost", Some("ow1"), None)
        .await
        .unwrap();
    assert!(!perm.can_view, "file hilang → default");
    let perm = wopi::resolve_wopi_permission(&state, "w-trash", Some("ow1"), None)
        .await
        .unwrap();
    assert!(!perm.can_view, "trashed → default");
    let perm = wopi::resolve_wopi_permission(&state, "w-doc", None, Some("tok-wview"))
        .await
        .unwrap();
    assert!(perm.can_view && !perm.can_edit, "share view");
    let perm = wopi::resolve_wopi_permission(&state, "w-doc", None, Some("tok-wedit"))
        .await
        .unwrap();
    assert!(perm.can_view && perm.can_edit, "share edit file");
    let perm = wopi::resolve_wopi_permission(&state, "w-subdoc", None, Some("tok-wfold"))
        .await
        .unwrap();
    assert!(perm.can_view && perm.can_edit, "share edit folder leluhur");
    let perm = wopi::resolve_wopi_permission(&state, "w-doc", None, Some("tok-wexp"))
        .await
        .unwrap();
    assert!(!perm.can_view, "share expired → default");
    let perm = wopi::resolve_wopi_permission(&state, "w-doc", None, Some("tidak-ada"))
        .await
        .unwrap();
    assert!(!perm.can_view, "token tak dikenal → default");
    let perm = wopi::resolve_wopi_permission(&state, "w-doc", None, Some("tok-wweird"))
        .await
        .unwrap();
    assert!(!perm.can_view, "tipe share asing → default");
    let perm = wopi::resolve_wopi_permission(&state, "w-doc", None, None)
        .await
        .unwrap();
    assert!(!perm.can_view && !perm.can_edit, "tanpa identitas");

    // ── Secret token: env terisi vs production-tanpa-secret ────────────
    {
        let mut prod_cfg = fx.config();
        prod_cfg.is_production = true;
        let prod_state = AppState::new(Arc::new(prod_cfg), fx.pool());
        std::env::remove_var("COLLABORA_WOPI_SECRET");
        let err = wopi::create_wopi_token(&prod_state, "w-doc", Some("ow1"), None).unwrap_err();
        assert!(
            matches!(
                err,
                ApiError::Coded(StatusCode::INTERNAL_SERVER_ERROR, _, _)
            ),
            "prod tanpa secret: {err:?}"
        );
        let dev_tok = wopi::create_wopi_token(&state, "w-doc", Some("ow1"), None).unwrap();
        assert!(
            wopi::verify_wopi_token(&prod_state, &dev_tok).is_none(),
            "verify prod-tanpa-secret → None"
        );
        // Env terisi: secret env dipakai apa adanya.
        std::env::set_var("COLLABORA_WOPI_SECRET", "env-secret-untuk-test-ini");
        let env_tok = wopi::create_wopi_token(&state, "w-doc", Some("ow1"), None).unwrap();
        let claims = wopi::verify_wopi_token(&state, &env_tok).expect("token env valid");
        assert_eq!(claims.file_id, "w-doc");
        assert!(
            wopi::verify_wopi_token(&prod_state, &dev_tok).is_none(),
            "secret beda → None"
        );
        std::env::remove_var("COLLABORA_WOPI_SECRET");
    }

    // ── get_collabora_url_for_request: tunnel > LAN > fallback ─────────
    {
        std::env::set_var("COLLABORA_URL", "http://fallback:9980/");
        std::env::set_var("COLLABORA_URL_LAN", "http://lan:9980/");
        std::env::set_var("COLLABORA_URL_TUNNEL", "https://tunnel:9980/");
        std::env::set_var("APP_URL", "https://drive.example.com");
        let with_host = |host: &str, header: &str| {
            let mut h = HeaderMap::new();
            if header == "host" {
                h.insert(header::HOST, host.parse().unwrap());
            } else {
                h.insert("x-forwarded-host", host.parse().unwrap());
            }
            wopi::get_collabora_url_for_request(&h)
        };
        assert_eq!(
            with_host("drive.example.com", "x-forwarded-host"),
            "https://tunnel:9980",
            "tunnel cocok APP_URL (trailing / dibuang)"
        );
        assert_eq!(
            with_host("192.168.10.5:2713", "host"),
            "http://lan:9980",
            "IP LAN"
        );
        assert_eq!(
            with_host("localhost:2713", "host"),
            "http://lan:9980",
            "localhost LAN"
        );
        assert_eq!(
            with_host("example.com", "host"),
            "http://fallback:9980",
            "publik → fallback"
        );
        assert_eq!(
            with_host("1.2.3.4.5", "host"),
            "http://fallback:9980",
            "5 segmen bukan IP"
        );
        assert_eq!(
            with_host("999.1.1.1", "host"),
            "http://lan:9980",
            "quirk regex \\d+: 999 lolos"
        );
        assert_eq!(with_host("host-tanpa-port", "host"), "http://fallback:9980");
        assert_eq!(
            wopi::get_collabora_url_for_request(&HeaderMap::new()),
            "http://fallback:9980",
            "tanpa host → fallback"
        );
        // Tunnel terkonfigurasi di APP_URL tapi env TUNNEL absen → fallback.
        std::env::remove_var("COLLABORA_URL_TUNNEL");
        assert_eq!(
            with_host("drive.example.com", "x-forwarded-host"),
            "http://fallback:9980"
        );
        clear_env();
    }

    // ── get_wopi_internal_url ──────────────────────────────────────────
    assert_eq!(
        wopi::get_wopi_internal_url(),
        "http://app:2713",
        "default compose"
    );
    std::env::set_var("WOPI_INTERNAL_URL", "http://internal:2713/");
    assert_eq!(wopi::get_wopi_internal_url(), "http://internal:2713");
    clear_env();

    // ── extract_action_url ─────────────────────────────────────────────
    let grouped = "<wopi-discovery><action names=\"view edit\" urlsrc=\"http://x/cool.html?a=1&amp;b=2\"/></wopi-discovery>";
    assert_eq!(
        wopi::extract_action_url(grouped, "edit").as_deref(),
        Some("http://x/cool.html?a=1&b=2"),
        "names + &amp;"
    );
    let tricky = "<actionfoo name=\"edit\" urlsrc=\"http://salah\"/><action name=\"edit\" urlsrc=\"http://benar\"/>";
    assert_eq!(
        wopi::extract_action_url(tricky, "edit").as_deref(),
        Some("http://benar"),
        "<actionfoo dilewati"
    );
    assert_eq!(
        wopi::extract_action_url("<action", "edit"),
        None,
        "ujung tepat <action"
    );
    assert_eq!(
        wopi::extract_action_url("<action name=\"edit\"", "edit"),
        None,
        "tanpa >"
    );
    assert_eq!(
        wopi::extract_action_url("<action name=\"view\" urlsrc=\"http://v\"/>", "edit"),
        None,
        "aksi tak ada"
    );

    // ── HTTP WOPI: CheckFileInfo ghost/denied/nama berpath ─────────────
    let tok_ghost = wopi::create_wopi_token(&state, "w-ghost", Some("ow1"), None).unwrap();
    // ghost punya baris (byte hilang) — CheckFileInfo tetap 200:
    let (st, v) = get_json(
        &app,
        &format!("/api/wopi/files/w-ghost?access_token={tok_ghost}"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let tok_missing = wopi::create_wopi_token(&state, "w-tidak-ada", Some("ow1"), None).unwrap();
    let (st, v) = get_json(
        &app,
        &format!("/api/wopi/files/w-tidak-ada?access_token={tok_missing}"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND, "{v}");
    assert_eq!(v["error"], "File not found");
    let tok_denied = wopi::create_wopi_token(&state, "w-doc", Some("ow2"), None).unwrap();
    let (st, v) = get_json(
        &app,
        &format!("/api/wopi/files/w-doc?access_token={tok_denied}"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::UNAUTHORIZED, "{v}");
    assert_eq!(v["error"], "Access denied");
    let tok_leaf = wopi::create_wopi_token(&state, "w-leaf", Some("ow1"), None).unwrap();
    let (st, v) = get_json(
        &app,
        &format!("/api/wopi/files/w-leaf?access_token={tok_leaf}"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(
        v["BaseFileName"], "leaf.docx",
        "nama berpath dinormalisasi ke daun"
    );

    // GetFile: denied & trashed → 401 Access denied (izin dicek sebelum
    // baris dimuat); byte hilang → 500 internal.
    let (st, v) = get_json(
        &app,
        &format!("/api/wopi/files/w-doc/contents?access_token={tok_denied}"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::UNAUTHORIZED, "{v}");
    assert_eq!(v["error"], "Access denied");
    let tok_trash = wopi::create_wopi_token(&state, "w-trash", Some("ow1"), None).unwrap();
    let (st, v) = get_json(
        &app,
        &format!("/api/wopi/files/w-trash/contents?access_token={tok_trash}"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::UNAUTHORIZED, "{v}");
    assert_eq!(
        v["error"], "Access denied",
        "trashed: perm default → 401 sebelum 404"
    );
    let (st, bytes) = get_raw(
        &app,
        &format!("/api/wopi/files/w-ghost/contents?access_token={tok_ghost}"),
        None,
    )
    .await;
    assert_eq!(
        st,
        StatusCode::INTERNAL_SERVER_ERROR,
        "{}",
        String::from_utf8_lossy(&bytes)
    );
    let v: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(v["error"], "Internal server error");

    // PutFile: byte lama hilang → 500 pesan khusus.
    let (st, bytes) = put_raw(
        &app,
        &format!("/api/wopi/files/w-ghost/contents?access_token={tok_ghost}"),
        None,
        b"BARU",
    )
    .await;
    assert_eq!(st, StatusCode::INTERNAL_SERVER_ERROR);
    let v: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(v["error"], "File data is missing on disk");

    // PutFile kuota sesi: cookie sesi ikut → cek delta berjalan.
    let tok_quota = wopi::create_wopi_token(&state, "w-quota", Some("ow1"), None).unwrap();
    sqlx::query("UPDATE User SET storageUsed = 100, storageLimit = 100 WHERE id = 'ow1'")
        .execute(&fx.pool())
        .await
        .unwrap();
    let (st, bytes) = put_raw(
        &app,
        &format!("/api/wopi/files/w-quota/contents?access_token={tok_quota}"),
        Some(&t1),
        b"lebih-panjang-dari-nilai-lama-1-byte",
    )
    .await;
    assert_eq!(
        st,
        StatusCode::BAD_REQUEST,
        "{}",
        String::from_utf8_lossy(&bytes)
    );
    let v: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(v["error"], "Storage limit exceeded");
    // Tanpa cookie sesi (server-to-server murni) → kuota dilewati (quirk).
    let (st, _) = put_raw(
        &app,
        &format!("/api/wopi/files/w-quota/contents?access_token={tok_quota}"),
        None,
        b"tanpa-sesi-juga-besar-sekali",
    )
    .await;
    assert_eq!(st, StatusCode::OK, "tanpa sesi kuota dilewati");
    sqlx::query("UPDATE User SET storageUsed = 0, storageLimit = 5368709120 WHERE id = 'ow1'")
        .execute(&fx.pool())
        .await
        .unwrap();

    // PutFile tulis versi gagal (dir read-only) → 500 internal.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let tok_ver = wopi::create_wopi_token(&state, "w-ver", Some("ow1"), None).unwrap();
        std::fs::set_permissions(&up, std::fs::Permissions::from_mode(0o500)).unwrap();
        let (st, bytes) = put_raw(
            &app,
            &format!("/api/wopi/files/w-ver/contents?access_token={tok_ver}"),
            None,
            b"VERBARU",
        )
        .await;
        std::fs::set_permissions(&up, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(
            st,
            StatusCode::INTERNAL_SERVER_ERROR,
            "{}",
            String::from_utf8_lossy(&bytes)
        );
    }

    // ── Token via header Authorization: Bearer SAJA (gaya Collabora
    // modern — tanpa ini CheckFileInfo membalas "Missing access token"
    // dan editor gagal memuat dokumen) ─────────────────────────────────
    {
        let tok_b = wopi::create_wopi_token(&state, "w-doc", Some("ow1"), None).unwrap();
        async fn get_bearer(
            app: &axum::Router,
            uri: &str,
            auth: Option<String>,
        ) -> (StatusCode, Vec<u8>) {
            let mut r = Request::builder().uri(uri);
            if let Some(a) = auth {
                r = r.header(header::AUTHORIZATION, a);
            }
            let res = app
                .clone()
                .oneshot(r.body(Body::empty()).unwrap())
                .await
                .unwrap();
            let st = res.status();
            let bytes = to_bytes(res.into_body(), usize::MAX).await.unwrap();
            (st, bytes.to_vec())
        }
        // GetFile Bearer-only → byte dokumen.
        let (st, b) = get_bearer(
            &app,
            "/api/wopi/files/w-doc/contents",
            Some(format!("Bearer {tok_b}")),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{}", String::from_utf8_lossy(&b));
        assert_eq!(b, b"DOCBYTES");
        // CheckFileInfo Bearer-only + UserFriendlyName.
        let (st, b) = get_bearer(
            &app,
            "/api/wopi/files/w-doc",
            Some(format!("Bearer {tok_b}")),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{}", String::from_utf8_lossy(&b));
        let v: serde_json::Value = serde_json::from_slice(&b).unwrap();
        assert_eq!(v["UserFriendlyName"], "ow1");
        // Bearer salah → 401 Invalid; query salah menang atas Bearer benar.
        let (st, b) = get_bearer(&app, "/api/wopi/files/w-doc", Some("Bearer salah".into())).await;
        assert_eq!(st, StatusCode::UNAUTHORIZED);
        let v: serde_json::Value = serde_json::from_slice(&b).unwrap();
        assert_eq!(v["error"], "Invalid access token");
        let (st, _) = get_bearer(
            &app,
            "/api/wopi/files/w-doc?access_token=salah",
            Some(format!("Bearer {tok_b}")),
        )
        .await;
        assert_eq!(
            st,
            StatusCode::UNAUTHORIZED,
            "query didahulukan (dan salah)"
        );
    }

    // ── Launcher office: not_found / denied ────────────────────────────
    let (st, v) = get_json(&app, "/api/office/w-tidak-ada", Some(&tadm)).await;
    assert_eq!(st, StatusCode::NOT_FOUND, "{v}");
    assert_eq!(v["code"], "not_found");
    assert_eq!(v["success"], false);
    let (st, v) = get_json(&app, "/api/office/w-trash", Some(&tadm)).await;
    assert_eq!(st, StatusCode::NOT_FOUND, "{v}");
    assert_eq!(v["code"], "not_found", "trashed → not_found");
    let (st, v) = get_json(&app, "/api/office/w-doc", Some(&t2)).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "{v}");
    assert_eq!(v["code"], "denied", "plugin ada, akses tidak ada");

    // ── Discovery mati / HTTP 500 / tanpa aksi edit → 502 ──────────────
    std::env::set_var("COLLABORA_URL", "http://127.0.0.1:1");
    let (st, v) = get_json(&app, "/api/office/w-admindoc", Some(&tadm)).await;
    assert_eq!(st, StatusCode::BAD_GATEWAY, "{v}");
    assert_eq!(v["code"], "discovery_failed");
    assert!(
        v["error"].as_str().unwrap().contains("tidak merespons"),
        "{v}"
    );

    let p500 = spawn_http(500, leak("boom".into())).await;
    std::env::set_var("COLLABORA_URL", format!("http://127.0.0.1:{p500}"));
    let (st, v) = get_json(&app, "/api/office/w-admindoc", Some(&tadm)).await;
    assert_eq!(st, StatusCode::BAD_GATEWAY, "{v}");
    assert_eq!(v["code"], "discovery_failed");

    let noedit = spawn_http(
        200,
        leak(
            "<wopi-discovery><action name=\"view\" urlsrc=\"http://x/v\"/></wopi-discovery>".into(),
        ),
    )
    .await;
    std::env::set_var("COLLABORA_URL", format!("http://127.0.0.1:{noedit}"));
    let (st, v) = get_json(&app, "/api/office/w-admindoc", Some(&tadm)).await;
    assert_eq!(st, StatusCode::BAD_GATEWAY, "{v}");
    assert_eq!(v["code"], "discovery_failed", "aksi edit absen");

    // ── Template: pemisah '&' (sudah ada query) ────────────────────────
    let withq = spawn_http(200, leak("<wopi-discovery><action name=\"edit\" urlsrc=\"http://collabora.example/cool.html?foo=bar\"/></wopi-discovery>".into())).await;
    std::env::set_var("COLLABORA_URL", format!("http://127.0.0.1:{withq}"));
    let (st, v) = get_json(&app, "/api/office/w-admindoc", Some(&tadm)).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let url = v["data"]["url"].as_str().unwrap().to_string();
    assert!(url.contains("?foo=bar&access_token="), "sep &: {url}");

    // ── Template: pemisah '?' (belum ada query) + origin sama ──────────
    let noq = spawn_http_dyn(200, |p| {
        format!("<wopi-discovery><action name=\"edit\" urlsrc=\"http://127.0.0.1:{p}/editor\"/></wopi-discovery>")
    })
    .await;
    std::env::set_var("COLLABORA_URL", format!("http://127.0.0.1:{noq}"));
    let (st, v) = get_json(&app, "/api/office/w-admindoc", Some(&tadm)).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let url = v["data"]["url"].as_str().unwrap().to_string();
    assert!(url.contains("/editor?access_token="), "sep ?: {url}");

    // ── Template: placeholder [FILEID]/[ACCESS_TOKEN]/[EDIT_LOCK_ID] ───
    let ph = spawn_http(200, leak("<wopi-discovery><action name=\"edit\" urlsrc=\"http://collabora.example/cool.html?[FILEID]&amp;t=[ACCESS_TOKEN]&amp;lock=[EDIT_LOCK_ID]\"/></wopi-discovery>".into())).await;
    std::env::set_var("COLLABORA_URL", format!("http://127.0.0.1:{ph}"));
    let (st, v) = get_json(&app, "/api/office/w-admindoc", Some(&tadm)).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let url = v["data"]["url"].as_str().unwrap().to_string();
    assert!(
        url.contains("cool.html?w-admindoc&"),
        "FILEID terganti: {url}"
    );
    assert!(
        !url.contains("access_token="),
        "jalur placeholder tanpa param access_token: {url}"
    );
    assert!(
        !url.contains("[ACCESS_TOKEN]") && !url.contains("[EDIT_LOCK_ID]"),
        "placeholder bersih: {url}"
    );
    assert!(url.contains("WOPISrc="), "WOPISrc tetap ditambah: {url}");

    // ── Fetch internal terpisah dari URL browser publik tak terjangkau ─
    // (hairpin NAT: dari LAN, URL publik sendiri tak ter-resolve balik;
    // discovery diambil dari COLLABORA_INTERNAL_URL, URL editor tetap
    // memakai origin browser publik).
    {
        let port = spawn_http(
            200,
            leak("<wopi-discovery><action name=\"edit\" urlsrc=\"http://collabora-internal-apapun/cool.html?\"/></wopi-discovery>".into()),
        )
        .await;
        std::env::set_var("COLLABORA_URL", "https://office.invalid");
        std::env::set_var("COLLABORA_INTERNAL_URL", format!("http://127.0.0.1:{port}"));
        let (st, v) = get_json(&app, "/api/office/w-admindoc", Some(&tadm)).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        let url = v["data"]["url"].as_str().unwrap().to_string();
        assert!(
            url.starts_with("https://office.invalid/"),
            "origin browser dipertahankan: {url}"
        );
        std::env::remove_var("COLLABORA_INTERNAL_URL");
        std::env::remove_var("COLLABORA_URL");
    }

    // ── Production tanpa secret: discovery OK lalu buat token gagal ────
    {
        std::env::remove_var("COLLABORA_WOPI_SECRET");
        let mut prod_cfg = fx.config();
        prod_cfg.is_production = true;
        let prod_app = build_app(AppState::new(Arc::new(prod_cfg), fx.pool()));
        let ph2 = spawn_http(200, leak("<wopi-discovery><action name=\"edit\" urlsrc=\"http://collabora.example/cool.html?\"/></wopi-discovery>".into())).await;
        std::env::set_var("COLLABORA_URL", format!("http://127.0.0.1:{ph2}"));
        let (st, v) = get_json(&prod_app, "/api/office/w-doc?token=tok-wedit", None).await;
        assert_eq!(st, StatusCode::INTERNAL_SERVER_ERROR, "{v}");
        assert_eq!(v["code"], "internal");
    }

    clear_env();
    fx.cleanup().await;
}
