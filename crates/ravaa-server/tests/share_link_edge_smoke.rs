#![cfg(not(feature = "postgres"))]
//! Coverage `files/share_link.rs` — ketiga fungsi publiknya:
//! - `validate_link_access`: token kosong/tak dikenal, visibility PRIVATE
//!   ber-token, revoked/expired (410), expiresAt sampah (lolos), maxViews,
//!   increment viewCount, password (401/403/200), target hilang/trashed
//!   (file & folder), shareableType asing (lolos validasi);
//! - `resolve_folder_token`: pesan "Share link not found" berbeda, revoked/
//!   expired/maxViews (410), link file (403), view-only (403 vs lolos
//!   require_edit=false), quirk link berpassword tetap lolos, folder
//!   trashed (404), bukan descendant (404), folder hilang (404), cap
//!   kedalaman 100 pada rantai folder panjang;
//! - `is_file_accessible_via_link` (sebelumnya dead-code tak teruji):
//!   cocok/tak cocok file, folder leluhur, file di root, file hilang,
//!   tipe asing, token rusak.

use axum::http::StatusCode;
use ravaa_server::files::share_link::{
    hash_link_password, is_file_accessible_via_link, resolve_folder_token, validate_link_access,
};
use ravaa_server::state::AppState;
use ravaa_server::test_support::{send_json, TestFixture};
use serde_json::json;
use std::sync::Arc;

#[allow(clippy::too_many_arguments)]
async fn seed_share(
    fx: &TestFixture,
    id: &str,
    stype: &str,
    sid: &str,
    with_user: Option<&str>,
    visibility: &str,
    permission: &str,
    token: Option<&str>,
    pw_hash: Option<&str>,
    max_views: Option<i64>,
    view_count: i64,
    expires: Option<&str>,
    revoked: Option<&str>,
) {
    let now = ravaa_server::db::prisma_now();
    sqlx::query(
        "INSERT INTO Share (id, shareableType, shareableId, sharedById, sharedWithId, visibility, permission, shareToken, passwordHash, maxViews, viewCount, expiresAt, revokedAt, updatedAt) \
         VALUES (?, ?, ?, 'sl1', ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(id)
    .bind(stype)
    .bind(sid)
    .bind(with_user)
    .bind(visibility)
    .bind(permission)
    .bind(token)
    .bind(pw_hash)
    .bind(max_views)
    .bind(view_count)
    .bind(expires)
    .bind(revoked)
    .bind(&now)
    .execute(&fx.pool())
    .await
    .expect("seed share");
}

/// Share LINK standar (tanpa password/kuota/kedaluwarsa).
async fn link_share(
    fx: &TestFixture,
    id: &str,
    stype: &str,
    sid: &str,
    permission: &str,
    token: &str,
) {
    seed_share(
        fx,
        id,
        stype,
        sid,
        None,
        "LINK",
        permission,
        Some(token),
        None,
        None,
        0,
        None,
        None,
    )
    .await;
}

#[tokio::test]
async fn share_link_validate_resolve_and_accessible() {
    let fx = TestFixture::new("sharelink").await.unwrap();
    fx.seed_user(
        "sl1",
        "sl-owner@ravaa.local",
        "secret123",
        "user",
        5_368_709_120,
    )
    .await
    .unwrap();
    fx.seed_user(
        "sl2",
        "sl-other@ravaa.local",
        "secret123",
        "user",
        5_368_709_120,
    )
    .await
    .unwrap();
    let state = AppState::new(Arc::new(fx.config()), fx.pool());
    let now = ravaa_server::db::prisma_now();

    let seed_folder = |id: &'static str, parent: Option<&'static str>, trashed: bool| {
        let fx2 = fx.pool();
        let now2 = now.clone();
        async move {
            sqlx::query(
                "INSERT INTO Folder (id, name, parentId, ownerId, isTrashed, createdAt, updatedAt) VALUES (?, ?, ?, 'sl1', ?, ?, ?)",
            )
            .bind(id)
            .bind(id)
            .bind(parent)
            .bind(trashed)
            .bind(&now2)
            .bind(&now2)
            .execute(&fx2)
            .await
            .expect("seed folder");
        }
    };
    seed_folder("sl-f", None, false).await;
    seed_folder("sl-sub", Some("sl-f"), false).await;
    seed_folder("sl-tf", None, true).await;
    seed_folder("sl-ug", None, false).await;

    let seed_file = |id: &'static str, folder: Option<&'static str>, trashed: bool| {
        let pool = fx.pool();
        let now2 = now.clone();
        async move {
            sqlx::query(
                "INSERT INTO File (id, name, folderId, ownerId, filePath, mimeType, fileSize, isTrashed, createdAt, updatedAt) \
                 VALUES (?, ?, ?, 'sl1', 'x.bin', 'text/plain', 1, ?, ?, ?)",
            )
            .bind(id)
            .bind(id)
            .bind(folder)
            .bind(trashed)
            .bind(&now2)
            .bind(&now2)
            .execute(&pool)
            .await
            .expect("seed file");
        }
    };
    seed_file("sl-file", Some("sl-sub"), false).await;
    seed_file("sl-rootfile", None, false).await;
    seed_file("sl-trashedfile", Some("sl-sub"), true).await;

    // Rantai folder 105 tingkat untuk cap kedalaman resolve/descendant.
    for i in 0..105 {
        let id = format!("sl-c{i}");
        let parent: Option<String> = if i == 0 {
            None
        } else {
            Some(format!("sl-c{}", i - 1))
        };
        sqlx::query(
            "INSERT INTO Folder (id, name, parentId, ownerId, isTrashed, createdAt, updatedAt) VALUES (?, ?, ?, 'sl1', 0, ?, ?)",
        )
        .bind(&id)
        .bind(&id)
        .bind(&parent)
        .bind(&now)
        .bind(&now)
        .execute(&fx.pool())
        .await
        .unwrap();
    }

    // ── validate_link_access ───────────────────────────────────────────
    // token absen/kosong → 400; tak dikenal → 404 "Share not found".
    let e = validate_link_access(&state, None, None, false)
        .await
        .unwrap_err();
    assert_eq!(
        (e.0, e.1.as_str()),
        (StatusCode::BAD_REQUEST, "Invalid share link")
    );
    let e = validate_link_access(&state, Some(""), None, false)
        .await
        .unwrap_err();
    assert_eq!(e.0, StatusCode::BAD_REQUEST);
    let e = validate_link_access(&state, Some("tidak-ada"), None, false)
        .await
        .unwrap_err();
    assert_eq!(
        (e.0, e.1.as_str()),
        (StatusCode::NOT_FOUND, "Share not found")
    );

    // PRIVATE + sharedWithId + token terisi → tetap 404 (visibility gate).
    seed_share(
        &fx,
        "v-priv",
        "file",
        "sl-file",
        Some("sl2"),
        "PRIVATE",
        "view",
        Some("tok-priv"),
        None,
        None,
        0,
        None,
        None,
    )
    .await;
    let e = validate_link_access(&state, Some("tok-priv"), None, false)
        .await
        .unwrap_err();
    assert_eq!(
        e.0,
        StatusCode::NOT_FOUND,
        "PRIVATE bertoken tak valid sbg link"
    );

    // revoked / expired / maxViews habis → 410 masing-masing.
    seed_share(
        &fx,
        "v-rev",
        "file",
        "sl-file",
        None,
        "LINK",
        "view",
        Some("tok-rev"),
        None,
        None,
        0,
        None,
        Some(&now),
    )
    .await;
    let e = validate_link_access(&state, Some("tok-rev"), None, false)
        .await
        .unwrap_err();
    assert_eq!(
        (e.0, e.1.as_str()),
        (StatusCode::GONE, "Share link revoked")
    );
    seed_share(
        &fx,
        "v-exp",
        "file",
        "sl-file",
        None,
        "LINK",
        "view",
        Some("tok-exp"),
        None,
        None,
        0,
        Some("2020-01-01T00:00:00.000+00:00"),
        None,
    )
    .await;
    let e = validate_link_access(&state, Some("tok-exp"), None, false)
        .await
        .unwrap_err();
    assert_eq!(
        (e.0, e.1.as_str()),
        (StatusCode::GONE, "Share link expired")
    );
    seed_share(
        &fx,
        "v-max",
        "file",
        "sl-file",
        None,
        "LINK",
        "view",
        Some("tok-max"),
        None,
        Some(2),
        2,
        None,
        None,
    )
    .await;
    let e = validate_link_access(&state, Some("tok-max"), None, false)
        .await
        .unwrap_err();
    assert_eq!(
        (e.0, e.1.as_str()),
        (StatusCode::GONE, "Share link limit reached")
    );

    // expiresAt masa depan & sampah-tanggal: keduanya lolos cek expired.
    seed_share(
        &fx,
        "v-expf",
        "file",
        "sl-file",
        None,
        "LINK",
        "view",
        Some("tok-expf"),
        None,
        None,
        0,
        Some("2999-01-01T00:00:00.000+00:00"),
        None,
    )
    .await;
    assert!(validate_link_access(&state, Some("tok-expf"), None, false)
        .await
        .is_ok());
    seed_share(
        &fx,
        "v-expg",
        "file",
        "sl-file",
        None,
        "LINK",
        "view",
        Some("tok-expg"),
        None,
        None,
        0,
        Some("bukan-tanggal"),
        None,
    )
    .await;
    assert!(
        validate_link_access(&state, Some("tok-expg"), None, false)
            .await
            .is_ok(),
        "tak terparse = tak expired"
    );

    // increment=true menaikkan viewCount (DB + nilai returned); false tidak.
    seed_share(
        &fx,
        "v-inc",
        "file",
        "sl-file",
        None,
        "LINK",
        "view",
        Some("tok-inc"),
        None,
        Some(10),
        0,
        None,
        None,
    )
    .await;
    let acc = validate_link_access(&state, Some("tok-inc"), None, true)
        .await
        .unwrap();
    assert_eq!(acc.share.view_count, 1);
    let vc: i64 = sqlx::query_scalar("SELECT viewCount FROM Share WHERE id = 'v-inc'")
        .fetch_one(&fx.pool())
        .await
        .unwrap();
    assert_eq!(vc, 1, "increment tersimpan");
    let acc = validate_link_access(&state, Some("tok-inc"), None, false)
        .await
        .unwrap();
    assert_eq!(acc.share.view_count, 1, "tanpa increment nilai apa adanya");
    let vc: i64 = sqlx::query_scalar("SELECT viewCount FROM Share WHERE id = 'v-inc'")
        .fetch_one(&fx.pool())
        .await
        .unwrap();
    assert_eq!(vc, 1, "increment=false tak menulis");

    // password: wajib (401), salah (403), benar (200).
    let pw = hash_link_password("linkpass");
    seed_share(
        &fx,
        "v-pw",
        "file",
        "sl-file",
        None,
        "LINK",
        "view",
        Some("tok-pw"),
        Some(&pw),
        None,
        0,
        None,
        None,
    )
    .await;
    let e = validate_link_access(&state, Some("tok-pw"), None, false)
        .await
        .unwrap_err();
    assert_eq!(
        (e.0, e.1.as_str()),
        (StatusCode::UNAUTHORIZED, "Password required")
    );
    let e = validate_link_access(&state, Some("tok-pw"), Some("salah"), false)
        .await
        .unwrap_err();
    assert_eq!(
        (e.0, e.1.as_str()),
        (StatusCode::FORBIDDEN, "Invalid password")
    );
    assert!(
        validate_link_access(&state, Some("tok-pw"), Some("linkpass"), false)
            .await
            .is_ok()
    );

    // target hilang / file trashed / folder trashed → 404 Share not found.
    link_share(&fx, "v-ghost", "file", "ghost-file", "view", "tok-ghost").await;
    let e = validate_link_access(&state, Some("tok-ghost"), None, false)
        .await
        .unwrap_err();
    assert_eq!(
        (e.0, e.1.as_str()),
        (StatusCode::NOT_FOUND, "Share not found"),
        "target hilang"
    );
    link_share(&fx, "v-trf", "file", "sl-trashedfile", "view", "tok-trf").await;
    let e = validate_link_access(&state, Some("tok-trf"), None, false)
        .await
        .unwrap_err();
    assert_eq!(e.0, StatusCode::NOT_FOUND, "file trashed");
    link_share(&fx, "v-trfolder", "folder", "sl-tf", "view", "tok-trfolder").await;
    let e = validate_link_access(&state, Some("tok-trfolder"), None, false)
        .await
        .unwrap_err();
    assert_eq!(e.0, StatusCode::NOT_FOUND, "folder trashed");

    // shareableType asing: target_trashed=false → validasi lolos.
    link_share(&fx, "v-weird", "weird", "sl-file", "view", "tok-weird").await;
    let acc = validate_link_access(&state, Some("tok-weird"), None, false)
        .await
        .unwrap();
    assert_eq!(acc.share.shareable_type, "weird");

    // ── resolve_folder_token ───────────────────────────────────────────
    let e = resolve_folder_token(&state, None, Some("sl-f"), false)
        .await
        .unwrap_err();
    assert_eq!(e.0, StatusCode::BAD_REQUEST);
    let e = resolve_folder_token(&state, Some("tidak-ada"), Some("sl-f"), false)
        .await
        .unwrap_err();
    assert_eq!(
        (e.0, e.1.as_str()),
        (StatusCode::NOT_FOUND, "Share link not found"),
        "pesan beda dari validate"
    );
    seed_share(
        &fx,
        "r-rev",
        "folder",
        "sl-f",
        None,
        "LINK",
        "edit",
        Some("tok-r-rev"),
        None,
        None,
        0,
        None,
        Some(&now),
    )
    .await;
    let e = resolve_folder_token(&state, Some("tok-r-rev"), Some("sl-f"), true)
        .await
        .unwrap_err();
    assert_eq!(
        (e.0, e.1.as_str()),
        (StatusCode::GONE, "Share link revoked")
    );
    seed_share(
        &fx,
        "r-exp",
        "folder",
        "sl-f",
        None,
        "LINK",
        "edit",
        Some("tok-r-exp"),
        None,
        None,
        0,
        Some("2020-01-01T00:00:00.000+00:00"),
        None,
    )
    .await;
    let e = resolve_folder_token(&state, Some("tok-r-exp"), Some("sl-f"), true)
        .await
        .unwrap_err();
    assert_eq!(e.1, "Share link expired");
    seed_share(
        &fx,
        "r-max",
        "folder",
        "sl-f",
        None,
        "LINK",
        "edit",
        Some("tok-r-max"),
        None,
        Some(1),
        1,
        None,
        None,
    )
    .await;
    let e = resolve_folder_token(&state, Some("tok-r-max"), Some("sl-f"), true)
        .await
        .unwrap_err();
    assert_eq!(e.1, "Share link limit reached");

    // Link file dipakai untuk folder → 403 not-for-folder.
    link_share(&fx, "r-file", "file", "sl-file", "edit", "tok-r-file").await;
    let e = resolve_folder_token(&state, Some("tok-r-file"), Some("sl-f"), true)
        .await
        .unwrap_err();
    assert_eq!(
        (e.0, e.1.as_str()),
        (StatusCode::FORBIDDEN, "Share link is not for a folder")
    );

    // View-only: require_edit → 403; tanpa → Ok.
    link_share(&fx, "r-view", "folder", "sl-f", "view", "tok-r-view").await;
    let e = resolve_folder_token(&state, Some("tok-r-view"), Some("sl-f"), true)
        .await
        .unwrap_err();
    assert_eq!(
        (e.0, e.1.as_str()),
        (StatusCode::FORBIDDEN, "This link is view-only")
    );
    let ok = resolve_folder_token(&state, Some("tok-r-view"), Some("sl-f"), false)
        .await
        .unwrap();
    assert_eq!(ok.permission, "view");
    assert_eq!(ok.owner_user_id, "sl1");

    // Quirk: link berpassword TETAP lolos resolver ini.
    seed_share(
        &fx,
        "r-pw",
        "folder",
        "sl-f",
        None,
        "LINK",
        "edit",
        Some("tok-r-pw"),
        Some(&pw),
        None,
        0,
        None,
        None,
    )
    .await;
    assert!(
        resolve_folder_token(&state, Some("tok-r-pw"), Some("sl-f"), true)
            .await
            .is_ok(),
        "quirk: password diabaikan"
    );

    // Folder trashed (hidden) → 404; tak terkait → 404; descendant → Ok.
    link_share(&fx, "r-tf", "folder", "sl-tf", "edit", "tok-r-tf").await;
    let e = resolve_folder_token(&state, Some("tok-r-tf"), Some("sl-tf"), true)
        .await
        .unwrap_err();
    assert_eq!(
        (e.0, e.1.as_str()),
        (StatusCode::NOT_FOUND, "Folder not found"),
        "trashed hidden"
    );
    link_share(&fx, "r-edit", "folder", "sl-f", "edit", "tok-r-edit").await;
    let e = resolve_folder_token(&state, Some("tok-r-edit"), Some("sl-ug"), true)
        .await
        .unwrap_err();
    assert_eq!(e.0, StatusCode::NOT_FOUND, "bukan descendant");
    assert!(
        resolve_folder_token(&state, Some("tok-r-edit"), Some("sl-sub"), true)
            .await
            .is_ok(),
        "descendant"
    );
    assert!(
        resolve_folder_token(&state, Some("tok-r-edit"), Some("sl-f"), true)
            .await
            .is_ok(),
        "folder itu sendiri"
    );

    // Share menunjuk folder yang sudah hilang dari DB → 404 owner lookup.
    link_share(
        &fx,
        "r-ghost",
        "folder",
        "ghost-folder",
        "edit",
        "tok-r-ghost",
    )
    .await;
    let e = resolve_folder_token(&state, Some("tok-r-ghost"), Some("ghost-folder"), true)
        .await
        .unwrap_err();
    assert_eq!(
        (e.0, e.1.as_str()),
        (StatusCode::NOT_FOUND, "Folder not found")
    );

    // Cap kedalaman: rantai 105 folder, target di dasar → 404.
    link_share(&fx, "r-chain", "folder", "sl-c0", "edit", "tok-r-chain").await;
    let e = resolve_folder_token(&state, Some("tok-r-chain"), Some("sl-c104"), true)
        .await
        .unwrap_err();
    assert_eq!(e.0, StatusCode::NOT_FOUND, "depth > 100 → bukan descendant");
    assert!(
        resolve_folder_token(&state, Some("tok-r-chain"), Some("sl-c50"), true)
            .await
            .is_ok(),
        "dalam batas masih lolos"
    );

    // ── is_file_accessible_via_link ────────────────────────────────────
    link_share(&fx, "a-file", "file", "sl-file", "view", "tok-a-file").await;
    link_share(&fx, "a-fold", "folder", "sl-f", "view", "tok-a-fold").await;
    assert!(
        is_file_accessible_via_link(&state, "sl-file", Some("tok-a-file"), None).await,
        "file cocok"
    );
    assert!(
        !is_file_accessible_via_link(&state, "sl-rootfile", Some("tok-a-file"), None).await,
        "file tak cocok"
    );
    assert!(
        is_file_accessible_via_link(&state, "sl-file", Some("tok-a-fold"), None).await,
        "di subfolder shared"
    );
    assert!(
        !is_file_accessible_via_link(&state, "sl-rootfile", Some("tok-a-fold"), None).await,
        "file root tak di folder mana pun"
    );
    assert!(
        !is_file_accessible_via_link(&state, "ghost-file", Some("tok-a-fold"), None).await,
        "file hilang"
    );
    assert!(
        !is_file_accessible_via_link(&state, "sl-file", Some("tok-weird"), None).await,
        "tipe asing"
    );
    assert!(
        !is_file_accessible_via_link(&state, "sl-file", Some("tidak-ada"), None).await,
        "token rusak"
    );
    assert!(
        !is_file_accessible_via_link(&state, "sl-file", None, None).await,
        "tanpa token"
    );

    // Pemetaan HTTP pesan resolve_folder_token lewat POST /api/folders.
    let app = fx.app();
    let (st, v) = send_json(
        &app,
        "POST",
        "/api/folders?token=tidak-ada",
        None,
        json!({"name": "X", "parentId": "sl-f"}),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND, "{v}");
    assert_eq!(v["error"], "Share link not found");

    fx.cleanup().await;
}
