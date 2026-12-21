#![cfg(not(feature = "postgres"))]
//! Coverage lanjutan `files/routes/content.rs` — jalur yang belum teruji
//! di `content_smoke.rs`:
//! - body JSON rusak → 500; tanpa izin/token → 403;
//! - token share: view (403), edit file (200), edit folder leluhur (200),
//!   folder tak terkait (403), expired (403), tak dikenal (403);
//! - sesi editor non-pemilik via share edit (200);
//! - guard `updatedAt`: string kosong & tak terparse dilewati (200);
//! - quirk kuota: jalur token (tanpa sesi) melewati cek kuota, jalur sesi
//!   tidak — walau kuota pemilik sudah habis;
//! - bytes sumber hilang dari disk → 500 "File data is missing on disk".

use axum::{
    body::Body,
    http::{header, Request, StatusCode},
};
use ravaa_server::test_support::{read_json, send_json, TestFixture};
use serde_json::json;
use tower::ServiceExt;

async fn send_raw(
    app: &axum::Router,
    uri: &str,
    cookie: Option<&str>,
    raw: &[u8],
) -> (StatusCode, serde_json::Value) {
    let mut req = Request::builder()
        .method("PUT")
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(t) = cookie {
        req = req.header(header::COOKIE, format!("token={t}"));
    }
    let res = app
        .clone()
        .oneshot(req.body(Body::from(raw.to_vec())).unwrap())
        .await
        .unwrap();
    let st = res.status();
    (st, read_json(res).await)
}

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
    expires: Option<&str>,
) {
    let now = ravaa_server::db::prisma_now();
    sqlx::query(
        "INSERT INTO Share (id, shareableType, shareableId, sharedById, sharedWithId, visibility, permission, shareToken, expiresAt, updatedAt) \
         VALUES (?, ?, ?, 'ct-owner', ?, ?, ?, ?, ?, ?)",
    )
    .bind(id)
    .bind(stype)
    .bind(sid)
    .bind(with_user)
    .bind(visibility)
    .bind(permission)
    .bind(token)
    .bind(expires)
    .bind(&now)
    .execute(&fx.pool())
    .await
    .expect("seed share");
}

#[tokio::test]
async fn content_token_and_guard_edges() {
    let fx = TestFixture::new("contenttok").await.unwrap();
    fx.seed_user(
        "ct-owner",
        "ct-owner@ravaa.local",
        "secret123",
        "user",
        5_368_709_120,
    )
    .await
    .unwrap();
    fx.seed_user(
        "ct-other",
        "ct-other@ravaa.local",
        "secret123",
        "user",
        5_368_709_120,
    )
    .await
    .unwrap();
    let app = fx.app();
    let t_owner = fx
        .login(&app, "ct-owner@ravaa.local", "secret123")
        .await
        .unwrap();
    let t_other = fx
        .login(&app, "ct-other@ravaa.local", "secret123")
        .await
        .unwrap();

    // Folder F > S (API), file dibuat via API lalu folderId-nya diarahkan
    // ke S lewat SQL (relpath disk tak berubah — cukup untuk logika
    // is_file_inside_folder).
    let (st, v) = send_json(
        &app,
        "POST",
        "/api/folders",
        Some(&t_owner),
        json!({"name": "F"}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let fold_f = v["data"]["folder"]["id"].as_str().unwrap().to_string();
    let (st, v) = send_json(
        &app,
        "POST",
        "/api/folders",
        Some(&t_owner),
        json!({"name": "S", "parentId": fold_f}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let fold_s = v["data"]["folder"]["id"].as_str().unwrap().to_string();
    let (_, v) = send_json(
        &app,
        "POST",
        "/api/folders",
        Some(&t_owner),
        json!({"name": "G"}),
    )
    .await;
    let fold_g = v["data"]["folder"]["id"].as_str().unwrap().to_string();

    let (st, v) = send_json(
        &app,
        "POST",
        "/api/files/create",
        Some(&t_owner),
        json!({"name": "doc.txt", "content": "isi awal"}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let file_id = v["data"]["file"]["id"].as_str().unwrap().to_string();
    sqlx::query("UPDATE File SET folderId = ? WHERE id = ?")
        .bind(&fold_s)
        .bind(&file_id)
        .execute(&fx.pool())
        .await
        .unwrap();
    let uri = format!("/api/files/{file_id}/content");

    // 1. JSON rusak → 500 ala catch route lama.
    let (st, v) = send_raw(&app, &uri, Some(&t_owner), b"{bukan-json").await;
    assert_eq!(st, StatusCode::INTERNAL_SERVER_ERROR, "{v}");
    assert_eq!(v["error"], "Internal server error");

    // 2. Tanpa sesi & tanpa token → 403 pesan persis.
    let (st, v) = send_json(&app, "PUT", &uri, None, json!({"content": "x"})).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "{v}");
    assert_eq!(
        v["error"],
        "Anda tidak memiliki izin untuk mengedit file ini."
    );

    // 3. Token view → 403; token tak dikenal → 403.
    seed_share(
        &fx,
        "sc-view",
        "file",
        &file_id,
        None,
        "LINK",
        "view",
        Some("tok-c-view"),
        None,
    )
    .await;
    let (st, _) = send_json(
        &app,
        "PUT",
        &format!("{uri}?token=tok-c-view"),
        None,
        json!({"content": "x"}),
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN, "token view tak bisa edit");
    let (st, _) = send_json(
        &app,
        "PUT",
        &format!("{uri}?token=tidak-ada"),
        None,
        json!({"content": "x"}),
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN, "token tak dikenal");

    // 4. Token edit file (anonim) → 200 + versi dibuat.
    seed_share(
        &fx,
        "sc-edit",
        "file",
        &file_id,
        None,
        "LINK",
        "edit",
        Some("tok-c-edit"),
        None,
    )
    .await;
    let (st, v) = send_json(
        &app,
        "PUT",
        &format!("{uri}?token=tok-c-edit"),
        None,
        json!({"content": "via token file"}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let nvers: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM FileVersion WHERE fileId = ?")
        .bind(&file_id)
        .fetch_one(&fx.pool())
        .await
        .unwrap();
    assert_eq!(nvers, 1, "konten lama jadi versi");

    // 5. Token expired → 403 walau permission edit.
    seed_share(
        &fx,
        "sc-exp",
        "file",
        &file_id,
        None,
        "LINK",
        "edit",
        Some("tok-c-exp"),
        Some("2020-01-01T00:00:00.000+00:00"),
    )
    .await;
    let (st, _) = send_json(
        &app,
        "PUT",
        &format!("{uri}?token=tok-c-exp"),
        None,
        json!({"content": "x"}),
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN, "token expired");

    // 6. Token edit folder leluhur (file di S, share di F) → 200;
    //    folder tak terkait (G) → 403.
    seed_share(
        &fx,
        "sc-fold",
        "folder",
        &fold_f,
        None,
        "LINK",
        "edit",
        Some("tok-c-fold"),
        None,
    )
    .await;
    let (st, v) = send_json(
        &app,
        "PUT",
        &format!("{uri}?token=tok-c-fold"),
        None,
        json!({"content": "via token folder"}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    seed_share(
        &fx,
        "sc-g",
        "folder",
        &fold_g,
        None,
        "LINK",
        "edit",
        Some("tok-c-g"),
        None,
    )
    .await;
    let (st, _) = send_json(
        &app,
        "PUT",
        &format!("{uri}?token=tok-c-g"),
        None,
        json!({"content": "x"}),
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN, "folder tak terkait");

    // 7. Sesi editor non-pemilik (share edit khusus user) → 200.
    seed_share(
        &fx,
        "sc-sess",
        "file",
        &file_id,
        Some("ct-other"),
        "PRIVATE",
        "edit",
        None,
        None,
    )
    .await;
    let (st, v) = send_json(
        &app,
        "PUT",
        &uri,
        Some(&t_other),
        json!({"content": "via sesi editor"}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");

    // 8. Guard updatedAt: kosong & tak terparse → dilewati (200).
    let (st, _) = send_json(
        &app,
        "PUT",
        &uri,
        Some(&t_owner),
        json!({"content": "guard kosong", "updatedAt": ""}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "updatedAt kosong dilewati");
    let (st, _) = send_json(
        &app,
        "PUT",
        &uri,
        Some(&t_owner),
        json!({"content": "guard sampah", "updatedAt": "bukan-tanggal"}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "updatedAt tak terparse dilewati");

    // 9. Quirk kuota: sesi kena cek (400 saat kuota habis), token tidak.
    sqlx::query("UPDATE User SET storageLimit = 10, storageUsed = 10 WHERE id = 'ct-owner'")
        .execute(&fx.pool())
        .await
        .unwrap();
    let (st, v) = send_json(
        &app,
        "PUT",
        &uri,
        Some(&t_owner),
        json!({"content": "konten yang jauh lebih panjang dari sisa kuota"}),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"], "Storage limit exceeded");
    let (st, v) = send_json(
        &app,
        "PUT",
        &format!("{uri}?token=tok-c-edit"),
        None,
        json!({"content": "konten yang jauh lebih panjang dari sisa kuota"}),
    )
    .await;
    assert_eq!(
        st,
        StatusCode::OK,
        "jalur token melewati kuota (quirk lama): {v}"
    );

    // 9b. Token folder edit untuk file di ROOT (folderId NULL) → 403:
    // is_file_inside_folder langsung false tanpa jalan ke parent.
    // (Kuota pemilik dilonggarkan dulu agar create file baru tak kena
    // sisa kasus 9.)
    sqlx::query("UPDATE User SET storageLimit = 5368709120, storageUsed = 0 WHERE id = 'ct-owner'")
        .execute(&fx.pool())
        .await
        .unwrap();
    let (st, v) = send_json(
        &app,
        "POST",
        "/api/files/create",
        Some(&t_owner),
        json!({"name": "root.txt", "content": "akar"}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let root_id = v["data"]["file"]["id"].as_str().unwrap().to_string();
    let (st, _) = send_json(
        &app,
        "PUT",
        &format!("/api/files/{root_id}/content?token=tok-c-fold"),
        None,
        json!({"content": "x"}),
    )
    .await;
    assert_eq!(
        st,
        StatusCode::FORBIDDEN,
        "token folder tak menjangkau file root"
    );

    // 10. Bytes sumber hilang dari disk → 500 pesan khusus.
    let now = ravaa_server::db::prisma_now();
    sqlx::query("INSERT INTO File (id, name, folderId, ownerId, filePath, storageLocation, mimeType, fileSize, isStarred, isTrashed, createdAt, updatedAt) VALUES ('ct-ghost', 'ghost.txt', NULL, 'ct-owner', 'ct-owner/tidak-ada.txt', NULL, 'text/plain', 3, 0, 0, ?, ?)")
        .bind(&now).bind(&now)
        .execute(&fx.pool())
        .await
        .unwrap();
    let (st, v) = send_json(
        &app,
        "PUT",
        "/api/files/ct-ghost/content",
        Some(&t_owner),
        json!({"content": "x"}),
    )
    .await;
    assert_eq!(st, StatusCode::INTERNAL_SERVER_ERROR, "{v}");
    assert_eq!(v["error"], "File data is missing on disk");

    // 11. Tulis versi gagal (dir pemilik read-only) → 500 internal.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let owner_dir = fx.upload_dir().join("ct-owner");
        assert!(owner_dir.is_dir(), "dir pemilik ada: {owner_dir:?}");
        std::fs::set_permissions(&owner_dir, std::fs::Permissions::from_mode(0o500)).unwrap();
        let (st, v) = send_json(
            &app,
            "PUT",
            &uri,
            Some(&t_owner),
            json!({"content": "tak bisa tulis versi"}),
        )
        .await;
        std::fs::set_permissions(&owner_dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(st, StatusCode::INTERNAL_SERVER_ERROR, "{v}");
    }

    fx.cleanup().await;
}
