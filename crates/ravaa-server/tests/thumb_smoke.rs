#![cfg(not(feature = "postgres"))]
//! Integration test thumbnail & photos — mirror
//! `app/api/files/[fileId]/thumb/route.ts` (akses, ETag/304, SVG asli, cache
//! WebP 480px, fallback berkas asli saat generate gagal) + ekstensi poster
//! video via ffmpeg, dan `app/api/files/photos/route.ts` (gate plugin).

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
use serde_json::Value;
use std::path::{Path, PathBuf};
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
    }
}

fn json_body(value: Value) -> Body {
    Body::from(serde_json::to_vec(&value).unwrap())
}

async fn body_json(res: axum::response::Response) -> Value {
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

/// GET mentah: kembalikan status + semua header + body bytes (bukan JSON).
async fn get_raw(
    app: &axum::Router,
    uri: &str,
    cookie: Option<&str>,
    extra: &[(&str, &str)],
) -> (StatusCode, Vec<(String, String)>, Vec<u8>) {
    let mut req = Request::builder().uri(uri);
    if let Some(t) = cookie {
        req = req.header(header::COOKIE, format!("token={t}"));
    }
    for (k, v) in extra {
        req = req.header(*k, *v);
    }
    let res = app
        .clone()
        .oneshot(req.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let headers = res
        .headers()
        .iter()
        .map(|(k, v)| (k.as_str().to_string(), v.to_str().unwrap_or("").to_string()))
        .collect();
    let bytes = to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap()
        .to_vec();
    (status, headers, bytes)
}

fn header_get<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

async fn insert_user(pool: &sqlx::SqlitePool, id: &str, email: &str) {
    let hash = bcrypt::hash("secret123", 12).unwrap();
    sqlx::query(
        "INSERT INTO User (id, email, password, fullName, role, storageLimit, storageUsed, isActive, createdAt, updatedAt) \
         VALUES (?, ?, ?, ?, 'user', 5368709120, 0, 1, ?, ?)",
    )
    .bind(id)
    .bind(email)
    .bind(&hash)
    .bind(id)
    .bind(db::prisma_now())
    .bind(db::prisma_now())
    .execute(pool)
    .await
    .expect("insert user");
}

#[allow(clippy::too_many_arguments)]
async fn insert_file(
    pool: &sqlx::SqlitePool,
    id: &str,
    owner: &str,
    name: &str,
    mime: &str,
    rel: &str,
    size: i64,
    created_at: &str,
    trashed: bool,
) {
    sqlx::query(
        "INSERT INTO File (id, name, folderId, ownerId, filePath, storageLocation, mimeType, fileSize, isTrashed, createdAt, updatedAt) \
         VALUES (?, ?, NULL, ?, ?, NULL, ?, ?, ?, ?, ?)",
    )
    .bind(id)
    .bind(name)
    .bind(owner)
    .bind(rel)
    .bind(mime)
    .bind(size)
    .bind(trashed)
    .bind(created_at)
    .bind(created_at)
    .execute(pool)
    .await
    .expect("insert file");
}

/// PNG 600x400 gradient — menguji jalur resize (melebihi 480px).
fn make_png(w: u32, h: u32) -> Vec<u8> {
    use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
    let mut img = RgbaImage::new(w, h);
    for (x, y, p) in img.enumerate_pixels_mut() {
        *p = Rgba([(x % 256) as u8, (y % 256) as u8, 128, 255]);
    }
    let mut out = std::io::Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(img)
        .write_to(&mut out, ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

/// MP4 nyata 2 detik via ffmpeg — `false` bila ffmpeg tak tersedia
/// (test poster video di-skip, kontrak lama tetap diuji).
fn make_test_mp4(path: &Path) -> bool {
    std::process::Command::new("ffmpeg")
        .args([
            "-y",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc=duration=2:size=320x240:rate=10",
            "-pix_fmt",
            "yuv420p",
        ])
        .arg(path)
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn assert_webp(body: &[u8]) {
    assert!(body.len() > 12, "body webp terlalu pendek: {}", body.len());
    assert_eq!(&body[..4], b"RIFF", "bukan RIFF");
    assert_eq!(&body[8..12], b"WEBP", "bukan WEBP");
}

#[tokio::test]
async fn thumb_flow() {
    let pid = std::process::id();
    let db_path = std::env::temp_dir().join(format!("ravaa-drive-test-thumb-{pid}.db"));
    // upload_root/`thumbs` = sibling `upload_root/uploads` (mirror
    // dirname(UPLOAD_DIR)/thumbs pada route lama).
    let upload_root = std::env::temp_dir().join(format!("ravaa-thumb-uploads-{pid}"));
    let _ = std::fs::remove_file(&db_path);
    let _ = std::fs::remove_dir_all(&upload_root);
    std::fs::create_dir_all(upload_root.join("uploads")).unwrap();

    let pool = db::connect(&db_path).await.expect("buka db");
    insert_user(&pool, "th-owner", "thumb-owner@ravaa.local").await;
    insert_user(&pool, "th-other", "thumb-other@ravaa.local").await;
    std::fs::create_dir_all(upload_root.join("uploads/th-owner")).unwrap();

    let now = "2026-01-01T10:00:00.000+00:00";

    // Gambar PNG 600x400 (resize jalur).
    let png = make_png(600, 400);
    let rel_img = "th-owner/foto.png";
    std::fs::write(upload_root.join("uploads").join(rel_img), &png).unwrap();
    insert_file(
        &pool,
        "f-img",
        "th-owner",
        "foto.png",
        "image/png",
        rel_img,
        png.len() as i64,
        now,
        false,
    )
    .await;

    // Teks (bukan gambar/video) → 400.
    let txt = b"halo";
    let rel_txt = "th-owner/catatan.txt";
    std::fs::write(upload_root.join("uploads").join(rel_txt), txt).unwrap();
    insert_file(
        &pool,
        "f-txt",
        "th-owner",
        "catatan.txt",
        "text/plain",
        rel_txt,
        txt.len() as i64,
        now,
        false,
    )
    .await;

    // SVG → disajikan apa adanya.
    let svg = b"<svg xmlns='http://www.w3.org/2000/svg' width='10' height='10'/>";
    let rel_svg = "th-owner/lambang.svg";
    std::fs::write(upload_root.join("uploads").join(rel_svg), svg).unwrap();
    insert_file(
        &pool,
        "f-svg",
        "th-owner",
        "lambang.svg",
        "image/svg+xml",
        rel_svg,
        svg.len() as i64,
        now,
        false,
    )
    .await;

    // PNG korup (mime image/png tapi isi sampah) → generate gagal → fallback
    // berkas asli (200 + isi sama persis).
    let corrupt = b"bukan-png-sungguhan";
    let rel_corrupt = "th-owner/rusak.png";
    std::fs::write(upload_root.join("uploads").join(rel_corrupt), corrupt).unwrap();
    insert_file(
        &pool,
        "f-corrupt",
        "th-owner",
        "rusak.png",
        "image/png",
        rel_corrupt,
        corrupt.len() as i64,
        now,
        false,
    )
    .await;

    // Video: MP4 nyata (bila ffmpeg ada) + sampah.
    let rel_vid = "th-owner/klip.mp4";
    let mp4_ok = make_test_mp4(&upload_root.join("uploads").join(rel_vid));
    if mp4_ok {
        let size = std::fs::metadata(upload_root.join("uploads").join(rel_vid))
            .unwrap()
            .len() as i64;
        insert_file(
            &pool,
            "f-vid",
            "th-owner",
            "klip.mp4",
            "video/mp4",
            rel_vid,
            size,
            now,
            false,
        )
        .await;
        // Upload tanpa Content-Type → mime octet-stream, tapi ekstensi video:
        // tetap wajib dapat poster (ekstensi diperiksa, bukan mime saja).
        let rel_raw = "th-owner/klip-raw.mp4";
        std::fs::copy(
            upload_root.join("uploads").join(rel_vid),
            upload_root.join("uploads").join(rel_raw),
        )
        .unwrap();
        insert_file(
            &pool,
            "f-vidraw",
            "th-owner",
            "klip-raw.mp4",
            "application/octet-stream",
            rel_raw,
            size,
            now,
            false,
        )
        .await;
    }
    let garbage = b"ini-bukan-video";
    let rel_bad = "th-owner/sampah.mp4";
    std::fs::write(upload_root.join("uploads").join(rel_bad), garbage).unwrap();
    insert_file(
        &pool,
        "f-vidbad",
        "th-owner",
        "sampah.mp4",
        "video/mp4",
        rel_bad,
        garbage.len() as i64,
        now,
        false,
    )
    .await;

    let app = build_app(AppState::new(
        Arc::new(test_config(db_path.clone(), upload_root.join("uploads"))),
        pool.clone(),
    ));
    let t_owner = login(&app, "thumb-owner@ravaa.local", "secret123").await;
    let t_other = login(&app, "thumb-other@ravaa.local", "secret123").await;

    // ── 1. anonim tanpa token → 404 "Not found" (anti-enumeration) ─────
    let (st, _, b) = get_raw(&app, "/api/files/f-img/thumb", None, &[]).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    assert_eq!(b, b"Not found", "body 404 anon");

    // ── 2. sesi non-pemilik → 403 "Access denied" ─────────────────────
    let (st, _, b) = get_raw(&app, "/api/files/f-img/thumb", Some(&t_other), &[]).await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    assert_eq!(b, b"Access denied");

    // ── 3. id tak ada → 404 ────────────────────────────────────────────
    let (st, _, b) = get_raw(&app, "/api/files/tidak-ada/thumb", Some(&t_owner), &[]).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    assert_eq!(b, b"Not found");

    // ── 4. teks → 400 "Not an image" ──────────────────────────────────
    let (st, _, b) = get_raw(&app, "/api/files/f-txt/thumb", Some(&t_owner), &[]).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert_eq!(b, b"Not an image");

    // ── 5. pemilik → 200 image/webp + cache di <root>/thumbs ──────────
    let (st, h, b) = get_raw(&app, "/api/files/f-img/thumb", Some(&t_owner), &[]).await;
    assert_eq!(st, StatusCode::OK, "thumb owner");
    assert_eq!(header_get(&h, "content-type"), Some("image/webp"));
    assert_eq!(
        header_get(&h, "cache-control"),
        Some("public, max-age=31536000, immutable")
    );
    assert_webp(&b);
    let thumb_path = upload_root.join("thumbs/f-img.webp");
    assert!(thumb_path.exists(), "cache thumb ada: {thumb_path:?}");
    // Hasil resize 600x400 → 480x320 (fit inside).
    let dim = image::image_dimensions(&thumb_path).expect("webp ter-decode");
    assert_eq!(dim, (480, 320), "ukuran thumb fit-inside 480");
    let etag = header_get(&h, "etag").expect("etag").to_string();
    assert!(etag.starts_with("\"f-img-"), "etag = {etag}");

    // ── 6. If-None-Match → 304 body kosong ────────────────────────────
    let (st, _, b304) = get_raw(
        &app,
        "/api/files/f-img/thumb",
        Some(&t_owner),
        &[("if-none-match", &etag)],
    )
    .await;
    assert_eq!(st, StatusCode::NOT_MODIFIED);
    assert!(b304.is_empty(), "304 tanpa body");

    // ── 7. request ulang → pakai cache (webp valid lagi) ───────────────
    let (st, _, b2) = get_raw(&app, "/api/files/f-img/thumb", Some(&t_owner), &[]).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(b, b2, "thumb kedua identik (dari cache)");

    // ── 8. SVG → disajikan apa adanya ──────────────────────────────────
    let (st, h, b) = get_raw(&app, "/api/files/f-svg/thumb", Some(&t_owner), &[]).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(header_get(&h, "content-type"), Some("image/svg+xml"));
    assert_eq!(b, svg, "svg asli tanpa rasterisasi");

    // ── 9. PNG korup → generate gagal → fallback berkas asli ───────────
    let (st, h, b) = get_raw(&app, "/api/files/f-corrupt/thumb", Some(&t_owner), &[]).await;
    assert_eq!(st, StatusCode::OK, "fallback asli saat generate gagal");
    assert_eq!(header_get(&h, "content-type"), Some("image/png"));
    assert_eq!(b, corrupt, "isi = berkas asli");

    // ── 10. share token link → anonim bisa akses ──────────────────────
    sqlx::query(
        "INSERT INTO Share (id, shareableType, shareableId, sharedById, visibility, permission, shareToken, updatedAt) \
         VALUES ('sh-thumb-1', 'file', 'f-img', 'th-owner', 'LINK', 'view', 'tok-thumb-1', ?)",
    )
    .bind(db::prisma_now())
    .execute(&pool)
    .await
    .expect("insert share");
    let (st, _, b) = get_raw(&app, "/api/files/f-img/thumb?token=tok-thumb-1", None, &[]).await;
    assert_eq!(st, StatusCode::OK, "share token lolos");
    assert_webp(&b);

    // `?token=` kosong = JS falsy → dianggap tanpa token → 404.
    let (st, _, _) = get_raw(&app, "/api/files/f-img/thumb?token=", None, &[]).await;
    assert_eq!(st, StatusCode::NOT_FOUND, "token kosong = tanpa token");

    // ── 11. video: poster via ffmpeg (bila ada) / sampah → 400 ────────
    if mp4_ok {
        let (st, h, b) = get_raw(&app, "/api/files/f-vid/thumb", Some(&t_owner), &[]).await;
        assert_eq!(st, StatusCode::OK, "poster video");
        assert_eq!(header_get(&h, "content-type"), Some("image/webp"));
        assert_webp(&b);
        assert!(
            upload_root.join("thumbs/f-vid.webp").exists(),
            "cache poster video"
        );
    } else {
        eprintln!("ffmpeg tidak tersedia — test poster video dilewati");
        let (st, _, b) = get_raw(&app, "/api/files/f-vid/thumb", Some(&t_owner), &[]).await;
        assert_eq!(st, StatusCode::BAD_REQUEST);
        assert_eq!(b, b"Not an image");
    }

    // Video sampah → ekstraksi gagal → kontrak lama 400 "Not an image"
    // (frontend jatuh ke elemen <video>).
    let (st, _, b) = get_raw(&app, "/api/files/f-vidbad/thumb", Some(&t_owner), &[]).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert_eq!(b, b"Not an image");

    // Mime octet-stream + ekstensi video → tetap dilayani poster.
    if mp4_ok {
        let (st, h, b) = get_raw(&app, "/api/files/f-vidraw/thumb", Some(&t_owner), &[]).await;
        assert_eq!(
            st,
            StatusCode::OK,
            "poster utk mime octet-stream berekstensi video"
        );
        assert_eq!(header_get(&h, "content-type"), Some("image/webp"));
        assert_webp(&b);
    }

    // Ekstensi video tapi isinya sampah → 400 (bukan gambar, bukan video).
    let rel_badext = "th-owner/sampah-raw.mp4";
    std::fs::write(upload_root.join("uploads").join(rel_badext), garbage).unwrap();
    insert_file(
        &pool,
        "f-badext",
        "th-owner",
        "sampah-raw.mp4",
        "application/octet-stream",
        rel_badext,
        garbage.len() as i64,
        now,
        false,
    )
    .await;
    let (st, _, b) = get_raw(&app, "/api/files/f-badext/thumb", Some(&t_owner), &[]).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert_eq!(b, b"Not an image");

    let _ = std::fs::remove_dir_all(&upload_root);
    let _ = std::fs::remove_file(&db_path);
}

#[tokio::test]
async fn photos_flow() {
    let pid = std::process::id();
    let db_path = std::env::temp_dir().join(format!("ravaa-drive-test-photos-{pid}.db"));
    let upload_root = std::env::temp_dir().join(format!("ravaa-photos-uploads-{pid}"));
    let _ = std::fs::remove_file(&db_path);
    let _ = std::fs::remove_dir_all(&upload_root);
    std::fs::create_dir_all(upload_root.join("uploads")).unwrap();

    let pool = db::connect(&db_path).await.expect("buka db");
    insert_user(&pool, "ph-owner", "photos-owner@ravaa.local").await;
    insert_user(&pool, "ph-other", "photos-other@ravaa.local").await;
    std::fs::create_dir_all(upload_root.join("uploads/ph-owner")).unwrap();
    std::fs::create_dir_all(upload_root.join("uploads/ph-other")).unwrap();

    // Milik owner: 2 gambar (urut createdAt desc), 1 teks, 1 gambar trash.
    insert_file(
        &pool,
        "p-1",
        "ph-owner",
        "lama.png",
        "image/png",
        "ph-owner/a.png",
        10,
        "2026-01-01T10:00:00.000+00:00",
        false,
    )
    .await;
    insert_file(
        &pool,
        "p-2",
        "ph-owner",
        "baru.jpg",
        "image/jpeg",
        "ph-owner/b.jpg",
        20,
        "2026-01-02T10:00:00.000+00:00",
        false,
    )
    .await;
    insert_file(
        &pool,
        "p-3",
        "ph-owner",
        "catatan.txt",
        "text/plain",
        "ph-owner/c.txt",
        30,
        "2026-01-03T10:00:00.000+00:00",
        false,
    )
    .await;
    insert_file(
        &pool,
        "p-4",
        "ph-owner",
        "hapus.png",
        "image/png",
        "ph-owner/d.png",
        40,
        "2026-01-04T10:00:00.000+00:00",
        true,
    )
    .await;
    // Milik other.
    insert_file(
        &pool,
        "p-5",
        "ph-other",
        "lain.png",
        "image/png",
        "ph-other/e.png",
        50,
        "2026-01-05T10:00:00.000+00:00",
        false,
    )
    .await;

    let app = build_app(AppState::new(
        Arc::new(test_config(db_path.clone(), upload_root.join("uploads"))),
        pool.clone(),
    ));
    let t_owner = login(&app, "photos-owner@ravaa.local", "secret123").await;
    let t_other = login(&app, "photos-other@ravaa.local", "secret123").await;

    async fn photos_json(app: &axum::Router, token: &str) -> (StatusCode, Value) {
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/files/photos")
                    .header(header::COOKIE, format!("token={token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let st = res.status();
        (st, body_json(res).await)
    }

    // ── 1. anonim → 401 shape persis ───────────────────────────────────
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/files/photos")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        body_json(res).await,
        serde_json::json!({ "success": false, "error": "Unauthorized" })
    );

    // ── 2. tanpa UserPlugin → 403 pesan persis ────────────────────────
    let (st, v) = photos_json(&app, &t_owner).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "{v}");
    assert_eq!(v["error"], "Plugin photos not enabled for this user");

    // ── 3. plugin aktif → 200, hanya gambar owner, non-trash, desc ────
    let now = db::prisma_now();
    sqlx::query(
        "INSERT INTO UserPlugin (id, userId, pluginId, enabled, createdAt, updatedAt) \
         VALUES ('up-ph-1', 'ph-owner', 'photos', 1, ?, ?)",
    )
    .bind(&now)
    .bind(&now)
    .execute(&pool)
    .await
    .expect("insert userplugin");

    let (st, v) = photos_json(&app, &t_owner).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["success"], true);
    let files = v["data"]["files"].as_array().expect("files array");
    let ids: Vec<&str> = files.iter().map(|f| f["id"].as_str().unwrap()).collect();
    assert_eq!(
        ids,
        ["p-2", "p-1"],
        "desc: terbaru dulu, tanpa teks/trash/other"
    );
    // fileSize BigInt → string; urutan kunci = select Prisma lama.
    assert!(files[0]["fileSize"].is_string(), "fileSize string");
    assert_eq!(files[0]["fileSize"], "20");
    assert_eq!(files[0]["isStarred"], false);
    let keys: Vec<&str> = files[0]
        .as_object()
        .unwrap()
        .keys()
        .map(|s| s.as_str())
        .collect();
    assert_eq!(
        keys,
        [
            "id",
            "name",
            "mimeType",
            "fileSize",
            "isStarred",
            "createdAt",
            "folderId"
        ]
    );
    assert_eq!(
        files[0]["createdAt"], "2026-01-02T10:00:00.000Z",
        "dt_to_iso ala Prisma"
    );
    assert!(files[0]["folderId"].is_null());

    // ── 4. other:403 dulu, setelah plugin → hanya miliknya ────────────
    let (st, _) = photos_json(&app, &t_other).await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    sqlx::query(
        "INSERT INTO UserPlugin (id, userId, pluginId, enabled, createdAt, updatedAt) \
         VALUES ('up-ph-2', 'ph-other', 'photos', 1, ?, ?)",
    )
    .bind(&now)
    .bind(&now)
    .execute(&pool)
    .await
    .expect("insert userplugin other");
    let (st, v) = photos_json(&app, &t_other).await;
    assert_eq!(st, StatusCode::OK);
    let ids: Vec<&str> = v["data"]["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["p-5"], "hanya milik sesi");

    let _ = std::fs::remove_dir_all(&upload_root);
    let _ = std::fs::remove_file(&db_path);
}
