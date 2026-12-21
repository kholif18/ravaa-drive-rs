#![cfg(not(feature = "postgres"))]
//! Coverage lanjutan `files/routes/thumb.rs` — cabang yang belum teruji
//! di `thumb_smoke.rs`:
//! - gambar kecil (tanpa resize), cache basi (sumber ditimpa → thumbnail
//!   baru), generate konkuren (dedup), sumber hilang → 500, EXIF
//!   orientation, tulis cache gagal → fallback berkas asli;
//! - akses: token folder untuk file di subfolder (descendant), folder
//!   trashed menyembunyikan dari token (tapi pemilik tetap lolos quirk),
//!   file trashed tertutup untuk token, share sesi leluhur, share file
//!   langsung sesi (hanya bila file punya folderId — quirk), share link
//!   berpassword (benar/salah/tanpa password).

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use ravaa_server::test_support::TestFixture;
use tower::ServiceExt;

async fn get_raw(
    app: &axum::Router,
    uri: &str,
    cookie: Option<&str>,
) -> (StatusCode, Vec<(String, String)>, Vec<u8>) {
    let mut req = Request::builder().uri(uri);
    if let Some(t) = cookie {
        req = req.header(header::COOKIE, format!("token={t}"));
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

async fn seed_folder(
    fx: &TestFixture,
    id: &str,
    name: &str,
    parent: Option<&str>,
    owner: &str,
    trashed: bool,
) {
    let now = ravaa_server::db::prisma_now();
    sqlx::query("INSERT INTO Folder (id, name, parentId, ownerId, isTrashed, createdAt, updatedAt) VALUES (?, ?, ?, ?, ?, ?, ?)")
        .bind(id).bind(name).bind(parent).bind(owner).bind(trashed).bind(&now).bind(&now)
        .execute(&fx.pool()).await.expect("seed folder");
}

async fn seed_file(
    fx: &TestFixture,
    id: &str,
    name: &str,
    folder: Option<&str>,
    rel: &str,
    trashed: bool,
) {
    let now = ravaa_server::db::prisma_now();
    sqlx::query("INSERT INTO File (id, name, folderId, ownerId, filePath, storageLocation, mimeType, fileSize, isStarred, isTrashed, createdAt, updatedAt) VALUES (?, ?, ?, 'ta-owner', ?, NULL, 'image/png', 10, 0, ?, ?, ?)")
        .bind(id).bind(name).bind(folder).bind(rel).bind(trashed).bind(&now).bind(&now)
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
    password_hash: Option<&str>,
) {
    let now = ravaa_server::db::prisma_now();
    sqlx::query("INSERT INTO Share (id, shareableType, shareableId, sharedById, sharedWithId, visibility, permission, shareToken, passwordHash, updatedAt) VALUES (?, ?, ?, 'ta-owner', ?, ?, 'view', ?, ?, ?)")
        .bind(id).bind(stype).bind(sid).bind(with_user).bind(visibility).bind(token).bind(password_hash).bind(&now)
        .execute(&fx.pool()).await.expect("seed share");
}

fn dims_of(bytes: &[u8]) -> (u32, u32) {
    use image::GenericImageView;
    image::load_from_memory(bytes).unwrap().dimensions()
}

fn make_png(w: u32, h: u32) -> Vec<u8> {
    use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
    let mut img = RgbaImage::new(w, h);
    for (x, y, p) in img.enumerate_pixels_mut() {
        *p = Rgba([(x % 256) as u8, (y % 256) as u8, 99, 255]);
    }
    let mut out = std::io::Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(img)
        .write_to(&mut out, ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

/// JPEG 8x4 dengan EXIF Orientation=6 (putar 90° CW) disisipkan manual
/// setelah SOI — thumbnail harus jadi 4x8.
fn make_jpeg_exif_rotated() -> Vec<u8> {
    use image::{DynamicImage, ImageFormat, Rgb, RgbImage};
    let mut img = RgbImage::new(8, 4);
    for p in img.pixels_mut() {
        *p = Rgb([200, 40, 40]);
    }
    let mut out = std::io::Cursor::new(Vec::new());
    DynamicImage::ImageRgb8(img)
        .write_to(&mut out, ImageFormat::Jpeg)
        .unwrap();
    let jpeg = out.into_inner();
    assert_eq!(&jpeg[..2], &[0xFF, 0xD8], "SOI JPEG");
    // TIFF (little-endian): header + IFD0 {1 entry: Orientation=6 SHORT}.
    let mut tiff: Vec<u8> = Vec::new();
    tiff.extend_from_slice(b"Exif\0\0");
    tiff.extend_from_slice(b"II*\0"); // II, magic 42
    tiff.extend_from_slice(&8u32.to_le_bytes()); // IFD0 di offset 8
    tiff.extend_from_slice(&1u16.to_le_bytes()); // 1 entry
    tiff.extend_from_slice(&0x0112u16.to_le_bytes()); // tag Orientation
    tiff.extend_from_slice(&3u16.to_le_bytes()); // type SHORT
    tiff.extend_from_slice(&1u32.to_le_bytes()); // count 1
    tiff.extend_from_slice(&6u16.to_le_bytes()); // value 6
    tiff.extend_from_slice(&[0, 0]); // padding slot nilai 4 byte
    tiff.extend_from_slice(&0u32.to_le_bytes()); // next IFD = 0
    let mut app1: Vec<u8> = Vec::new();
    app1.extend_from_slice(&[0xFF, 0xE1]);
    app1.extend_from_slice(&((tiff.len() + 2) as u16).to_be_bytes());
    app1.extend_from_slice(&tiff);
    let mut out = Vec::with_capacity(jpeg.len() + app1.len());
    out.extend_from_slice(&jpeg[..2]);
    out.extend_from_slice(&app1);
    out.extend_from_slice(&jpeg[2..]);
    out
}

#[tokio::test]
async fn thumb_access_and_cache_edges() {
    let fx = TestFixture::new("thumbacc").await.unwrap();
    fx.seed_user(
        "ta-owner",
        "thumbacc-owner@ravaa.local",
        "secret123",
        "user",
        5_368_709_120,
    )
    .await
    .unwrap();
    fx.seed_user(
        "ta-other",
        "thumbacc-other@ravaa.local",
        "secret123",
        "user",
        5_368_709_120,
    )
    .await
    .unwrap();
    let app = fx.app();
    let t_owner = fx
        .login(&app, "thumbacc-owner@ravaa.local", "secret123")
        .await
        .unwrap();
    let t_other = fx
        .login(&app, "thumbacc-other@ravaa.local", "secret123")
        .await
        .unwrap();

    let up = fx.upload_dir();
    std::fs::create_dir_all(up.join("ta-owner")).unwrap();
    let write = |rel: &str, bytes: &[u8]| std::fs::write(up.join(rel), bytes).unwrap();

    seed_folder(&fx, "ta-f", "Dokumen", None, "ta-owner", false).await;
    seed_folder(&fx, "ta-s", "Sub", Some("ta-f"), "ta-owner", false).await;
    seed_folder(&fx, "ta-g", "Lepas", None, "ta-owner", false).await;
    seed_folder(&fx, "ta-tf", "Tertrash", None, "ta-owner", true).await;

    write("ta-owner/small.png", &make_png(100, 50));
    seed_file(
        &fx,
        "t-small",
        "small.png",
        Some("ta-s"),
        "ta-owner/small.png",
        false,
    )
    .await;
    let big = make_png(600, 400);
    write("ta-owner/big.png", &big);
    seed_file(&fx, "t-big", "big.png", None, "ta-owner/big.png", false).await;
    write("ta-owner/stale.png", &make_png(300, 200));
    seed_file(
        &fx,
        "t-stale",
        "stale.png",
        Some("ta-s"),
        "ta-owner/stale.png",
        false,
    )
    .await;
    seed_file(
        &fx,
        "t-missing",
        "missing.png",
        None,
        "ta-owner/missing.png",
        false,
    )
    .await;
    write("ta-owner/trashed.png", &make_png(40, 40));
    seed_file(
        &fx,
        "t-trashed",
        "trashed.png",
        Some("ta-s"),
        "ta-owner/trashed.png",
        true,
    )
    .await;
    write("ta-owner/g-sky.png", &make_png(60, 60));
    seed_file(
        &fx,
        "t-g",
        "g.png",
        Some("ta-g"),
        "ta-owner/g-sky.png",
        false,
    )
    .await;
    write("ta-owner/root.png", &make_png(60, 60));
    seed_file(
        &fx,
        "t-rootfile",
        "root.png",
        None,
        "ta-owner/root.png",
        false,
    )
    .await;
    write("ta-owner/intrash.png", &make_png(60, 60));
    seed_file(
        &fx,
        "t-in-trashfolder",
        "intrash.png",
        Some("ta-tf"),
        "ta-owner/intrash.png",
        false,
    )
    .await;
    write("ta-owner/exif.jpg", &make_jpeg_exif_rotated());
    // EXIF file bermime jpeg (bukan png) — insert manual ulang mime:
    seed_file(&fx, "t-exif", "exif.jpg", None, "ta-owner/exif.jpg", false).await;
    sqlx::query("UPDATE File SET mimeType = 'image/jpeg' WHERE id = 't-exif'")
        .execute(&fx.pool())
        .await
        .unwrap();

    // ── 1. gambar kecil: tanpa resize (fit-inside clone) ───────────────
    let (st, h, b) = get_raw(&app, "/api/files/t-small/thumb", Some(&t_owner)).await;
    assert_eq!(st, StatusCode::OK, "kecil");
    assert_eq!(header_get(&h, "content-type"), Some("image/webp"));
    let dims = dims_of(&b);
    assert_eq!(dims, (100, 50), "tak diperbesar/diperkecil");

    // ── 2. EXIF orientation diterapkan ─────────────────────────────────
    let (st, _, b) = get_raw(&app, "/api/files/t-exif/thumb", Some(&t_owner)).await;
    assert_eq!(st, StatusCode::OK, "exif");
    let dims = dims_of(&b);
    assert_eq!(dims, (4, 8), "8x4 + Orientation 6 → 4x8: {dims:?}");

    // ── 3. sumber hilang → metadata gagal → 500 teks polos ────────────
    let (st, _, b) = get_raw(&app, "/api/files/t-missing/thumb", Some(&t_owner)).await;
    assert_eq!(st, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(b, b"Internal server error");

    // ── 4. generate konkuren: 8 request serentak, semua webp identik ──
    let mut joins = Vec::new();
    for _ in 0..8 {
        let app2 = app.clone();
        let tok = t_owner.clone();
        joins.push(tokio::spawn(async move {
            get_raw(&app2, "/api/files/t-big/thumb", Some(&tok)).await
        }));
    }
    let mut bodies = Vec::new();
    for j in joins {
        let (st, _, b) = j.await.unwrap();
        assert_eq!(st, StatusCode::OK, "konkuren");
        bodies.push(b);
    }
    assert!(
        bodies.windows(2).all(|w| w[0] == w[1]),
        "hasil konkuren identik"
    );

    // ── 5. cache basi: sumber ditimpa lebih baru → thumbnail baru ──────
    let (st, _, b) = get_raw(&app, "/api/files/t-stale/thumb", Some(&t_owner)).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(dims_of(&b), (300, 200));
    write("ta-owner/stale.png", &make_png(120, 90));
    let (st, _, b) = get_raw(&app, "/api/files/t-stale/thumb", Some(&t_owner)).await;
    assert_eq!(st, StatusCode::OK, "setelah timpa");
    assert_eq!(
        dims_of(&b),
        (120, 90),
        "cache lama dibuang karena sumber lebih baru"
    );

    // ── 6. token folder: file di SUBfolder folder shared (descendant) ──
    seed_share(
        &fx,
        "sh-ta-f",
        "folder",
        "ta-f",
        None,
        "LINK",
        Some("tok-ta-f"),
        None,
    )
    .await;
    let (st, _, _) = get_raw(&app, "/api/files/t-small/thumb?token=tok-ta-f", None).await;
    assert_eq!(st, StatusCode::OK, "token folder leluhur");

    // ── 7. folder trashed: token tertutup; pemilik tetap lolos (quirk) ─
    seed_share(
        &fx,
        "sh-ta-tf",
        "folder",
        "ta-tf",
        None,
        "LINK",
        Some("tok-ta-tf"),
        None,
    )
    .await;
    let (st, _, _) = get_raw(
        &app,
        "/api/files/t-in-trashfolder/thumb?token=tok-ta-tf",
        None,
    )
    .await;
    assert_eq!(
        st,
        StatusCode::FORBIDDEN,
        "folder trashed tertutup dari token"
    );
    let (st, _, _) = get_raw(&app, "/api/files/t-in-trashfolder/thumb", Some(&t_owner)).await;
    assert_eq!(
        st,
        StatusCode::OK,
        "quirk lama: pemilik lolos sebelum cek trash"
    );

    // ── 8. file trashed: token tertutup, pemilik tetap lolos ───────────
    seed_share(
        &fx,
        "sh-ta-tr",
        "file",
        "t-trashed",
        None,
        "LINK",
        Some("tok-ta-tr"),
        None,
    )
    .await;
    let (st, _, _) = get_raw(&app, "/api/files/t-trashed/thumb?token=tok-ta-tr", None).await;
    assert_eq!(
        st,
        StatusCode::FORBIDDEN,
        "file trashed tertutup dari token"
    );
    let (st, _, _) = get_raw(&app, "/api/files/t-trashed/thumb", Some(&t_owner)).await;
    assert_eq!(st, StatusCode::OK, "pemilik tetap dapat thumb file trashed");

    // ── 9. sesi: leluhur folder dibagikan ke user → lolos ──────────────
    seed_share(
        &fx,
        "sh-ta-sess",
        "folder",
        "ta-f",
        Some("ta-other"),
        "PRIVATE",
        None,
        None,
    )
    .await;
    let (st, _, _) = get_raw(&app, "/api/files/t-small/thumb", Some(&t_other)).await;
    assert_eq!(st, StatusCode::OK, "sesi penerima share leluhur");

    // ── 10. sesi: share file langsung + file punya folderId → lolos ────
    seed_share(
        &fx,
        "sh-ta-direct",
        "file",
        "t-g",
        Some("ta-other"),
        "PRIVATE",
        None,
        None,
    )
    .await;
    let (st, _, _) = get_raw(&app, "/api/files/t-g/thumb", Some(&t_other)).await;
    assert_eq!(
        st,
        StatusCode::OK,
        "share file langsung (file dalam folder)"
    );

    // ── 11. quirk: share file langsung di ROOT (folderId NULL) → 403 ───
    seed_share(
        &fx,
        "sh-ta-root",
        "file",
        "t-rootfile",
        Some("ta-other"),
        "PRIVATE",
        None,
        None,
    )
    .await;
    let (st, _, _) = get_raw(&app, "/api/files/t-rootfile/thumb", Some(&t_other)).await;
    assert_eq!(
        st,
        StatusCode::FORBIDDEN,
        "jalur sesi mensyaratkan folderId"
    );

    // ── 12. share link berpassword ─────────────────────────────────────
    let pw_hash = ravaa_server::files::share_link::hash_link_password("linkpass");
    seed_share(
        &fx,
        "sh-ta-pw",
        "file",
        "t-big",
        None,
        "LINK",
        Some("tok-ta-pw"),
        Some(&pw_hash),
    )
    .await;
    let (st, _, _) = get_raw(
        &app,
        "/api/files/t-big/thumb?token=tok-ta-pw&password=linkpass",
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "password benar");
    let (st, _, _) = get_raw(
        &app,
        "/api/files/t-big/thumb?token=tok-ta-pw&password=salah",
        None,
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN, "password salah");
    let (st, _, _) = get_raw(&app, "/api/files/t-big/thumb?token=tok-ta-pw", None).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "tanpa password");

    // ── 13. tulis cache gagal (dir thumbs read-only) → fallback asli ───
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let thumbs = fx.root().join("thumbs");
        std::fs::create_dir_all(&thumbs).unwrap();
        let ro_bytes = make_png(50, 50);
        write("ta-owner/ro.png", &ro_bytes);
        seed_file(&fx, "t-ro", "ro.png", None, "ta-owner/ro.png", false).await;
        std::fs::set_permissions(&thumbs, std::fs::Permissions::from_mode(0o500)).unwrap();
        let (st, h, b) = get_raw(&app, "/api/files/t-ro/thumb", Some(&t_owner)).await;
        std::fs::set_permissions(&thumbs, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(st, StatusCode::OK, "fallback asli saat cache gagal tulis");
        assert_eq!(header_get(&h, "content-type"), Some("image/png"));
        assert_eq!(b, ro_bytes, "byte asli persis");
    }

    fx.cleanup().await;
}
