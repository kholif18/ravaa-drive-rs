#![cfg(not(feature = "postgres"))]
//! Coverage lanjutan `files/routes/create.rs` dan `files/routes/bytes.rs`:
//! - create: template tak dikenal/valid (paksa ekstensi + bytes OOXML),
//!   nama kosong, tanpa sesi (401), folder tak ada (404), izin view pada
//!   folder (403) lalu edit (owner = pemilik folder), jalur token
//!   (tanpa sesi → 404 "User not found" quirk; dengan sesi → owner token),
//!   dedup nama ` (1)`/` (2)`;
//! - bytes: Content-Disposition percent-encoding (spasi/`&`/non-ASCII),
//!   raw ETag/304 (hanya Cache-Control), mime teks no-store, Range
//!   (terbatas, terbuka, suffix diperlakukan 0-N, sampah → 0-0, prefix
//!   non-`bytes=` diabaikan), allowDownload=false (download 403, raw 200),
//!   maxViews (raw tak menambah, download menambah), password via cookie
//!   `share_<token>`, token folder descendant, share sesi langsung &
//!   leluhur, token expired/revoked, cap kedalaman 100.

use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
};
use ravaa_server::files::share_link::hash_link_password;
use ravaa_server::test_support::{send_json, TestFixture};
use serde_json::json;
use tower::ServiceExt;

async fn get_raw(
    app: &axum::Router,
    uri: &str,
    headers: &[(String, String)],
) -> (StatusCode, Vec<(String, String)>, Vec<u8>) {
    let mut req = Request::builder().uri(uri);
    for (k, v) in headers {
        req = req.header(k.as_str(), v.as_str());
    }
    let res = app
        .clone()
        .oneshot(req.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let hs = res
        .headers()
        .iter()
        .map(|(k, v)| (k.as_str().to_string(), v.to_str().unwrap_or("").to_string()))
        .collect();
    let bytes = to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap()
        .to_vec();
    (status, hs, bytes)
}

fn header_get<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

fn cookie(t: &str) -> Vec<(String, String)> {
    vec![("cookie".into(), format!("token={t}"))]
}

async fn seed_folder(fx: &TestFixture, id: &str, parent: Option<&str>) {
    let now = ravaa_server::db::prisma_now();
    sqlx::query("INSERT INTO Folder (id, name, parentId, ownerId, isTrashed, createdAt, updatedAt) VALUES (?, ?, ?, 'cb1', 0, ?, ?)")
        .bind(id).bind(id).bind(parent).bind(&now).bind(&now)
        .execute(&fx.pool()).await.expect("seed folder");
}

async fn seed_file(
    fx: &TestFixture,
    id: &str,
    name: &str,
    folder: Option<&str>,
    rel: &str,
    mime: &str,
    size: i64,
) {
    let now = ravaa_server::db::prisma_now();
    sqlx::query("INSERT INTO File (id, name, folderId, ownerId, filePath, storageLocation, mimeType, fileSize, isStarred, isTrashed, createdAt, updatedAt) VALUES (?, ?, ?, 'cb1', ?, NULL, ?, ?, 0, 0, ?, ?)")
        .bind(id).bind(name).bind(folder).bind(rel).bind(mime).bind(size).bind(&now).bind(&now)
        .execute(&fx.pool()).await.expect("seed file");
}

#[allow(clippy::too_many_arguments)]
async fn seed_share(
    fx: &TestFixture,
    id: &str,
    stype: &str,
    sid: &str,
    with_user: Option<&str>,
    visibility: &str,
    token: Option<&str>,
    pw_hash: Option<&str>,
    max_views: Option<i64>,
    allow_download: bool,
    expires: Option<&str>,
    revoked: Option<&str>,
) {
    let now = ravaa_server::db::prisma_now();
    sqlx::query("INSERT INTO Share (id, shareableType, shareableId, sharedById, sharedWithId, visibility, permission, shareToken, passwordHash, maxViews, allowDownload, expiresAt, revokedAt, updatedAt) VALUES (?, ?, ?, 'cb1', ?, ?, 'view', ?, ?, ?, ?, ?, ?, ?)")
        .bind(id).bind(stype).bind(sid).bind(with_user).bind(visibility).bind(token).bind(pw_hash)
        .bind(max_views).bind(allow_download).bind(expires).bind(revoked).bind(&now)
        .execute(&fx.pool()).await.expect("seed share");
}

struct Setup {
    fx: TestFixture,
    t1: String,
    t2: String,
}

async fn setup(label: &str) -> Setup {
    let fx = TestFixture::new(label).await.unwrap();
    fx.seed_user(
        "cb1",
        "cb-owner@ravaa.local",
        "secret123",
        "user",
        5_368_709_120,
    )
    .await
    .unwrap();
    fx.seed_user(
        "cb2",
        "cb-other@ravaa.local",
        "secret123",
        "user",
        5_368_709_120,
    )
    .await
    .unwrap();
    let app = fx.app();
    let t1 = fx
        .login(&app, "cb-owner@ravaa.local", "secret123")
        .await
        .unwrap();
    let t2 = fx
        .login(&app, "cb-other@ravaa.local", "secret123")
        .await
        .unwrap();

    seed_folder(&fx, "cb-f", None).await;
    seed_folder(&fx, "cb-sub", Some("cb-f")).await;
    seed_folder(&fx, "cb-f2", None).await;
    seed_folder(&fx, "cb-v", None).await;

    let up = fx.upload_dir().join("cb1");
    std::fs::create_dir_all(&up).unwrap();
    std::fs::write(up.join("dl.bin"), b"0123456789ABCDEF").unwrap();
    std::fs::write(up.join("dl2.bin"), b"kedua-file-2").unwrap();
    std::fs::write(up.join("root.txt"), b"halo dunia teks").unwrap();
    std::fs::write(up.join("spasi & ü.txt"), b"unicode").unwrap();

    seed_file(
        &fx,
        "cb-dl",
        "dl.bin",
        Some("cb-sub"),
        "cb1/dl.bin",
        "application/octet-stream",
        16,
    )
    .await;
    seed_file(
        &fx,
        "cb-dl2",
        "dl2.bin",
        Some("cb-f2"),
        "cb1/dl2.bin",
        "application/octet-stream",
        12,
    )
    .await;
    seed_file(
        &fx,
        "cb-rootfile",
        "root.txt",
        None,
        "cb1/root.txt",
        "text/plain",
        15,
    )
    .await;
    seed_file(
        &fx,
        "cb-uni",
        "spasi & ü.txt",
        None,
        "cb1/spasi & ü.txt",
        "text/plain",
        7,
    )
    .await;

    let now = ravaa_server::db::prisma_now();
    seed_share(
        &fx,
        "sh-cb-f",
        "folder",
        "cb-f",
        None,
        "LINK",
        Some("tok-cb-f"),
        None,
        None,
        true,
        None,
        None,
    )
    .await;
    seed_share(
        &fx,
        "sh-cb-f2",
        "folder",
        "cb-f2",
        None,
        "LINK",
        Some("tok-cb-f2"),
        None,
        None,
        true,
        None,
        None,
    )
    .await;
    seed_share(
        &fx,
        "sh-cb-fedit",
        "folder",
        "cb-f",
        None,
        "LINK",
        Some("tok-cb-fedit"),
        None,
        None,
        true,
        None,
        None,
    )
    .await;
    // permission edit untuk link folder f (dipakai jalur token create).
    sqlx::query("UPDATE Share SET permission = 'edit' WHERE id = 'sh-cb-fedit'")
        .execute(&fx.pool())
        .await
        .unwrap();
    seed_share(
        &fx,
        "sh-cb-v",
        "folder",
        "cb-v",
        Some("cb2"),
        "PRIVATE",
        None,
        None,
        None,
        true,
        None,
        None,
    )
    .await;
    seed_share(
        &fx,
        "sh-cb-nodl",
        "file",
        "cb-dl",
        None,
        "LINK",
        Some("tok-nodl"),
        None,
        None,
        false,
        None,
        None,
    )
    .await;
    seed_share(
        &fx,
        "sh-cb-mv",
        "file",
        "cb-dl",
        None,
        "LINK",
        Some("tok-mv"),
        None,
        Some(1),
        true,
        None,
        None,
    )
    .await;
    let pw = hash_link_password("linkpass");
    seed_share(
        &fx,
        "sh-cb-pw",
        "file",
        "cb-dl",
        None,
        "LINK",
        Some("tok-cbpw"),
        Some(&pw),
        None,
        true,
        None,
        None,
    )
    .await;
    seed_share(
        &fx,
        "sh-cb-direct",
        "file",
        "cb-dl",
        Some("cb2"),
        "PRIVATE",
        None,
        None,
        None,
        true,
        None,
        None,
    )
    .await;
    seed_share(
        &fx,
        "sh-cb-anc",
        "folder",
        "cb-f2",
        Some("cb2"),
        "PRIVATE",
        None,
        None,
        None,
        true,
        None,
        None,
    )
    .await;
    seed_share(
        &fx,
        "sh-cb-exp",
        "file",
        "cb-dl",
        None,
        "LINK",
        Some("tok-cbexp"),
        None,
        None,
        true,
        Some("2020-01-01T00:00:00.000+00:00"),
        None,
    )
    .await;
    seed_share(
        &fx,
        "sh-cb-rev",
        "file",
        "cb-dl",
        None,
        "LINK",
        Some("tok-cbrev"),
        None,
        None,
        true,
        None,
        Some(&now),
    )
    .await;

    Setup { fx, t1, t2 }
}

#[tokio::test]
async fn create_edges() {
    let s = setup("createdge").await;
    let app = s.fx.app();

    // 1. Template tak dikenal → 400 SEBELUM cek nama.
    let (st, v) = send_json(
        &app,
        "POST",
        "/api/files/create",
        Some(&s.t1),
        json!({"name": "x", "template": "pdf"}),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"], "Invalid template kind");
    let (_, v) = send_json(
        &app,
        "POST",
        "/api/files/create",
        Some(&s.t1),
        json!({"template": "pdf"}),
    )
    .await;
    assert_eq!(
        v["error"], "Invalid template kind",
        "template divalidasi pertama"
    );

    // 2. Nama kosong/hilang → 400.
    for body in [json!({"name": ""}), json!({})] {
        let (st, v) = send_json(&app, "POST", "/api/files/create", Some(&s.t1), body).await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
        assert_eq!(v["error"], "File name is required");
    }

    // 3. Template valid: ekstensi dipaksa + bytes OOXML (PK zip).
    let (st, v) = send_json(
        &app,
        "POST",
        "/api/files/create",
        Some(&s.t1),
        json!({"name": "laporan.aneh", "template": "word"}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["file"]["name"], "laporan.docx");
    assert_eq!(
        v["data"]["file"]["mimeType"],
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
    );
    let rel = v["data"]["file"]["filePath"].as_str().unwrap().to_string();
    let disk = std::fs::read(s.fx.upload_dir().join(&rel)).unwrap();
    assert_eq!(&disk[..2], b"PK", "bytes OOXML zip");
    let (st, v) = send_json(
        &app,
        "POST",
        "/api/files/create",
        Some(&s.t1),
        json!({"name": "tab", "template": "spreadsheet"}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["file"]["name"], "tab.xlsx");

    // 4. Tanpa sesi/token → 401; folder tak ada → 404.
    let (st, v) = send_json(
        &app,
        "POST",
        "/api/files/create",
        None,
        json!({"name": "x.txt", "content": "x"}),
    )
    .await;
    assert_eq!(st, StatusCode::UNAUTHORIZED, "{v}");
    let (st, v) = send_json(
        &app,
        "POST",
        "/api/files/create",
        Some(&s.t1),
        json!({"name": "x.txt", "folderId": "tidak-ada"}),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND, "{v}");
    assert_eq!(v["error"], "Folder not found");

    // 5. View-share di folder → 403; edit-share → 200 owner=PEMILIK folder.
    let (st, v) = send_json(
        &app,
        "POST",
        "/api/files/create",
        Some(&s.t2),
        json!({"name": "sisip.txt", "folderId": "cb-v"}),
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN, "{v}");
    assert_eq!(
        v["error"],
        "You don't have permission to create files in this folder"
    );
    sqlx::query("UPDATE Share SET permission = 'edit' WHERE id = 'sh-cb-v'")
        .execute(&s.fx.pool())
        .await
        .unwrap();
    let (st, v) = send_json(
        &app,
        "POST",
        "/api/files/create",
        Some(&s.t2),
        json!({"name": "sisip.txt", "folderId": "cb-v"}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(
        v["data"]["file"]["ownerId"], "cb1",
        "owner = pemilik folder, bukan pembuat sesi"
    );

    // 6. Jalur token tanpa sesi → kuota sesi kedua 404 (quirk lama).
    let (st, v) = send_json(
        &app,
        "POST",
        "/api/files/create?token=tok-cb-fedit",
        None,
        json!({"name": "tokenonly.txt", "folderId": "cb-f"}),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND, "{v}");
    assert_eq!(v["error"], "User not found");
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM File WHERE name = 'tokenonly.txt'")
        .fetch_one(&s.fx.pool())
        .await
        .unwrap();
    assert_eq!(n, 0, "tak tercipta pada jalur 404");

    // 7. Token + sesi orang lain → 200, owner = pemilik folder token.
    let (st, v) = send_json(
        &app,
        "POST",
        "/api/files/create?token=tok-cb-fedit",
        Some(&s.t2),
        json!({"name": "tokensesi.txt", "folderId": "cb-f"}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["file"]["ownerId"], "cb1");

    // 8. Dedup nama berurutan.
    for expect in ["sama.txt", "sama (1).txt", "sama (2).txt"] {
        let (st, v) = send_json(
            &app,
            "POST",
            "/api/files/create",
            Some(&s.t1),
            json!({"name": "sama.txt", "content": "isi"}),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{v}");
        assert_eq!(v["data"]["file"]["name"], expect);
    }

    s.fx.cleanup().await;
}

#[tokio::test]
async fn bytes_edges() {
    let s = setup("bytesedge").await;
    let app = s.fx.app();
    let dl = "/api/files/cb-dl/download";
    let raw = "/api/files/cb-dl/raw";

    // 1. Download pemilik: body + disposition polos.
    let (st, h, b) = get_raw(&app, dl, &cookie(&s.t1)).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(b, b"0123456789ABCDEF");
    assert_eq!(
        header_get(&h, "content-disposition"),
        Some("attachment; filename=\"dl.bin\"")
    );

    // 2. Nama unicode/spasi/&: percent-encoding ala encodeURIComponent.
    let (st, h, _) = get_raw(&app, "/api/files/cb-uni/download", &cookie(&s.t1)).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(
        header_get(&h, "content-disposition"),
        Some("attachment; filename=\"spasi%20%26%20%C3%BC.txt\"")
    );

    // 3. Raw teks: no-store + ETag; If-None-Match → 304 hanya Cache-Control.
    let (st, h, _) = get_raw(&app, "/api/files/cb-rootfile/raw", &cookie(&s.t1)).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(
        header_get(&h, "cache-control"),
        Some("no-store, no-cache, must-revalidate, proxy-revalidate")
    );
    let etag = header_get(&h, "etag").expect("etag").to_string();
    assert_eq!(etag, "\"cb-rootfile-15\"");
    let (st, h, b) = get_raw(
        &app,
        "/api/files/cb-rootfile/raw",
        &[
            ("cookie".into(), format!("token={}", s.t1)),
            ("if-none-match".into(), etag),
        ],
    )
    .await;
    assert_eq!(st, StatusCode::NOT_MODIFIED);
    assert!(b.is_empty());
    assert!(
        header_get(&h, "cache-control").is_some(),
        "304 membawa Cache-Control"
    );
    assert!(header_get(&h, "etag").is_none(), "304 TANPA ETag (quirk)");

    // 4. Range: terbatas / terbuka / suffix=0-N (quirk) / sampah=0-0.
    let range = |spec: &str| {
        vec![
            ("cookie".to_string(), format!("token={}", s.t1)),
            ("range".to_string(), spec.to_string()),
        ]
    };
    let (st, h, b) = get_raw(&app, raw, &range("bytes=2-5")).await;
    assert_eq!(st, StatusCode::PARTIAL_CONTENT);
    assert_eq!(b, b"2345");
    assert_eq!(header_get(&h, "content-range"), Some("bytes 2-5/16"));
    assert_eq!(header_get(&h, "accept-ranges"), Some("bytes"));
    assert_eq!(header_get(&h, "content-length"), Some("4"));
    let (st, h, b) = get_raw(&app, raw, &range("bytes=14-")).await;
    assert_eq!(st, StatusCode::PARTIAL_CONTENT);
    assert_eq!(b, b"EF");
    assert_eq!(header_get(&h, "content-range"), Some("bytes 14-15/16"));
    let (st, h, b) = get_raw(&app, raw, &range("bytes=-5")).await;
    assert_eq!(
        st,
        StatusCode::PARTIAL_CONTENT,
        "suffix diperlakukan 0-5: {b:?}"
    );
    assert_eq!(b, b"012345");
    assert_eq!(header_get(&h, "content-range"), Some("bytes 0-5/16"));
    let (st, h, b) = get_raw(&app, raw, &range("bytes=abc-def")).await;
    assert_eq!(st, StatusCode::PARTIAL_CONTENT);
    assert_eq!(b, b"0", "parse gagal → start 0, end 0 (quirk)");
    assert_eq!(header_get(&h, "content-range"), Some("bytes 0-0/16"));
    // Prefix bukan bytes= → diabaikan, 200 penuh.
    let (st, h, b) = get_raw(&app, raw, &range("items=0-3")).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(b.len(), 16);
    assert!(header_get(&h, "content-range").is_none());

    // 5. allowDownload=false: download 403, raw 200 (quirk).
    let (st, _, _) = get_raw(&app, &format!("{dl}?token=tok-nodl"), &[]).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "download ditolak allowDownload");
    let (st, _, b) = get_raw(&app, &format!("{raw}?token=tok-nodl"), &[]).await;
    assert_eq!(st, StatusCode::OK, "raw bebas allowDownload");
    assert_eq!(b, b"0123456789ABCDEF");

    // 6. maxViews=1: raw tak menambah; download menambah lalu habis.
    let (st, _, _) = get_raw(&app, &format!("{raw}?token=tok-mv"), &[]).await;
    assert_eq!(st, StatusCode::OK);
    let (st, _, _) = get_raw(&app, &format!("{raw}?token=tok-mv"), &[]).await;
    assert_eq!(st, StatusCode::OK, "raw kedua tetap (tanpa increment)");
    let (st, _, _) = get_raw(&app, &format!("{dl}?token=tok-mv"), &[]).await;
    assert_eq!(st, StatusCode::OK, "download pertama (increment → 1)");
    let (st, _, _) = get_raw(&app, &format!("{dl}?token=tok-mv"), &[]).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "kuota view habis");
    let vc: i64 = sqlx::query_scalar("SELECT viewCount FROM Share WHERE id = 'sh-cb-mv'")
        .fetch_one(&s.fx.pool())
        .await
        .unwrap();
    assert_eq!(vc, 1);

    // 7. Password via cookie share_<token> (bukan Bearer, bukan ?password=).
    let (st, _, _) = get_raw(
        &app,
        &format!("{dl}?token=tok-cbpw"),
        &[(
            "cookie".into(),
            "foo=bar; share_tok-cbpw=linkpass; x=y".to_string(),
        )],
    )
    .await;
    assert_eq!(st, StatusCode::OK, "cookie password cocok");
    let (st, _, _) = get_raw(
        &app,
        &format!("{dl}?token=tok-cbpw"),
        &[("cookie".into(), "share_tok-cbpw=".to_string())],
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN, "cookie kosong diabaikan");

    // 8. Token folder: descendant lolos, tak terkait 403.
    let (st, _, _) = get_raw(&app, &format!("{dl}?token=tok-cb-f"), &[]).await;
    assert_eq!(st, StatusCode::OK, "file di subfolder dari folder shared");
    let (st, _, _) = get_raw(&app, &format!("{dl}?token=tok-cb-f2"), &[]).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "folder tak terkait");

    // 9. Sesi: share file langsung & share leluhur folder.
    let (st, _, _) = get_raw(&app, dl, &cookie(&s.t2)).await;
    assert_eq!(st, StatusCode::OK, "share file langsung ke cb2");
    let (st, _, b) = get_raw(&app, "/api/files/cb-dl2/download", &cookie(&s.t2)).await;
    assert_eq!(st, StatusCode::OK, "share leluhur cb-f2");
    assert_eq!(b, b"kedua-file-2");

    // 10. Token expired/revoked & tanpa kredensial sama sekali.
    let (st, _, _) = get_raw(&app, &format!("{dl}?token=tok-cbexp"), &[]).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "expired");
    let (st, _, _) = get_raw(&app, &format!("{dl}?token=tok-cbrev"), &[]).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "revoked");
    let (st, _, _) = get_raw(&app, dl, &[]).await;
    assert_eq!(
        st,
        StatusCode::UNAUTHORIZED,
        "gerbang auth: tanpa sesi/token"
    );

    // 11. Cap kedalaman is_descendant (bytes): rantai 105 folder.
    {
        let now = ravaa_server::db::prisma_now();
        let mut parent: Option<String> = None;
        for i in 0..105 {
            let id = format!("dc-{i}");
            sqlx::query("INSERT INTO Folder (id, name, parentId, ownerId, isTrashed, createdAt, updatedAt) VALUES (?, ?, ?, 'cb1', 0, ?, ?)")
                .bind(&id).bind(&id).bind(&parent).bind(&now).bind(&now)
                .execute(&s.fx.pool()).await.unwrap();
            parent = Some(id);
        }
        let deep_rel = "cb1/deep.bin";
        std::fs::write(s.fx.upload_dir().join(deep_rel), b"dalam").unwrap();
        seed_file(
            &s.fx,
            "cb-deep",
            "deep.bin",
            Some("dc-104"),
            deep_rel,
            "application/octet-stream",
            5,
        )
        .await;
        seed_share(
            &s.fx,
            "sh-cb-chain",
            "folder",
            "dc-0",
            None,
            "LINK",
            Some("tok-cb-chain"),
            None,
            None,
            true,
            None,
            None,
        )
        .await;
    }
    let (st, _, _) = get_raw(&app, "/api/files/cb-deep/download?token=tok-cb-chain", &[]).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "depth > 100 → bukan descendant");

    s.fx.cleanup().await;
}
