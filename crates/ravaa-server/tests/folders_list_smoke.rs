#![cfg(not(feature = "postgres"))]
//! Coverage lanjutan TODO Phase 5 untuk `files/routes/folders.rs` dan
//! `files/routes/list.rs` — cabang yang sebelumnya tak teruji:
//! - folders: create (validasi nama, duplikat, parent tak ada, parent
//!   view-only → 403, token edit, tanpa sesi → 401), get (+parent nested,
//!   permission), patch (rename/no-op/bukan pemilik/404), delete soft.
//! - list: folderId root/kosong, folder tak ada, folder trashed
//!   (owner vs orang lain), parsing `limit` ala JS `parseInt`
//!   (hex/biner/oktal/negatif/NaN/0), cursor independen files-vs-folders,
//!   nextCursor fallback folders, `_count` termasuk yang trashed,
//!   listing folder shared sebagai penerima.

use axum::http::StatusCode;
use ravaa_server::test_support::{send_json, TestFixture};
use serde_json::{json, Value};

async fn seed_folder(
    fx: &TestFixture,
    id: &str,
    name: &str,
    parent: Option<&str>,
    owner: &str,
    trashed: bool,
) {
    let now = ravaa_server::db::prisma_now();
    sqlx::query(
        "INSERT INTO Folder (id, name, parentId, ownerId, isTrashed, createdAt, updatedAt) \
         VALUES (?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(id)
    .bind(name)
    .bind(parent)
    .bind(owner)
    .bind(trashed)
    .bind(&now)
    .bind(&now)
    .execute(&fx.pool())
    .await
    .expect("seed folder");
}

async fn seed_file(
    fx: &TestFixture,
    id: &str,
    name: &str,
    folder: Option<&str>,
    owner: &str,
    trashed: bool,
) {
    let now = ravaa_server::db::prisma_now();
    sqlx::query(
        "INSERT INTO File (id, name, folderId, ownerId, filePath, storageLocation, mimeType, fileSize, isStarred, isTrashed, createdAt, updatedAt) \
         VALUES (?, ?, ?, ?, 'x.bin', NULL, 'application/octet-stream', 10, 0, ?, ?, ?)",
    )
    .bind(id)
    .bind(name)
    .bind(folder)
    .bind(owner)
    .bind(trashed)
    .bind(&now)
    .bind(&now)
    .execute(&fx.pool())
    .await
    .expect("seed file");
}

#[allow(clippy::too_many_arguments)]
async fn seed_share(
    fx: &TestFixture,
    id: &str,
    shareable_id: &str,
    by: &str,
    with_user: Option<&str>,
    visibility: &str,
    permission: &str,
    token: Option<&str>,
) {
    let now = ravaa_server::db::prisma_now();
    sqlx::query(
        "INSERT INTO Share (id, shareableType, shareableId, sharedById, sharedWithId, visibility, permission, shareToken, updatedAt) \
         VALUES (?, 'folder', ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(id)
    .bind(shareable_id)
    .bind(by)
    .bind(with_user)
    .bind(visibility)
    .bind(permission)
    .bind(token)
    .bind(&now)
    .execute(&fx.pool())
    .await
    .expect("seed share");
}

fn ids(v: &Value, key: &str) -> Vec<String> {
    v["data"][key]
        .as_array()
        .expect("array")
        .iter()
        .map(|i| i["id"].as_str().unwrap().to_string())
        .collect()
}

#[tokio::test]
async fn folders_crud_and_permissions() {
    let fx = TestFixture::new("folders").await.unwrap();
    fx.seed_user(
        "fo1",
        "folders-owner@ravaa.local",
        "secret123",
        "user",
        5_368_709_120,
    )
    .await
    .unwrap();
    fx.seed_user(
        "fo2",
        "folders-other@ravaa.local",
        "secret123",
        "user",
        5_368_709_120,
    )
    .await
    .unwrap();
    let app = fx.app();
    let t1 = fx
        .login(&app, "folders-owner@ravaa.local", "secret123")
        .await
        .unwrap();
    let t2 = fx
        .login(&app, "folders-other@ravaa.local", "secret123")
        .await
        .unwrap();

    // Tanpa sesi & tanpa token → 401 (guard di handler).
    let (st, v) = send_json(&app, "POST", "/api/folders", None, json!({"name": "X"})).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED, "{v}");
    assert_eq!(v["error"], "Unauthorized");

    // Nama kosong/spasi → 400.
    let (st, v) = send_json(
        &app,
        "POST",
        "/api/folders",
        Some(&t1),
        json!({"name": "  "}),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"], "Folder name is required");

    // Buat di root, lalu duplikat (trim) → 400.
    let (st, v) = send_json(
        &app,
        "POST",
        "/api/folders",
        Some(&t1),
        json!({"name": " Dokumen "}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let folder_id = v["data"]["folder"]["id"].as_str().unwrap().to_string();
    assert_eq!(v["data"]["folder"]["name"], "Dokumen", "nama di-trim");
    assert!(v["data"]["folder"]["parentId"].is_null());
    let (st, v) = send_json(
        &app,
        "POST",
        "/api/folders",
        Some(&t1),
        json!({"name": "Dokumen"}),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"], "A folder with this name already exists");

    // Buat anak; parent tak ada → 404.
    let (st, v) = send_json(
        &app,
        "POST",
        "/api/folders",
        Some(&t1),
        json!({"name": "Anak", "parentId": folder_id}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let child_id = v["data"]["folder"]["id"].as_str().unwrap().to_string();
    let (st, v) = send_json(
        &app,
        "POST",
        "/api/folders",
        Some(&t1),
        json!({"name": "Yatim", "parentId": "tidak-ada"}),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND, "{v}");
    assert_eq!(v["error"], "Parent folder not found");

    // Orang lain tanpa share: parent tak terlihat → 404 yang sama.
    let (st, _) = send_json(
        &app,
        "POST",
        "/api/folders",
        Some(&t2),
        json!({"name": "Sisipan", "parentId": folder_id}),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);

    // Share view-only ke fo2 → 403 pesan khas; naikkan jadi edit → lolos,
    // owner folder baru tetap pemilik asli (fo1).
    seed_share(
        &fx,
        "sh-fo-view",
        &folder_id,
        "fo1",
        Some("fo2"),
        "PRIVATE",
        "view",
        None,
    )
    .await;
    let (st, v) = send_json(
        &app,
        "POST",
        "/api/folders",
        Some(&t2),
        json!({"name": "Sisipan", "parentId": folder_id}),
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN, "{v}");
    assert_eq!(
        v["error"],
        "You don't have permission to create folders in this folder"
    );
    sqlx::query("UPDATE Share SET permission = 'edit' WHERE id = 'sh-fo-view'")
        .execute(&fx.pool())
        .await
        .unwrap();
    let (st, v) = send_json(
        &app,
        "POST",
        "/api/folders",
        Some(&t2),
        json!({"name": "Sisipan", "parentId": folder_id}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    // Quirk rute ini: folder anak via SESI dimiliki pembuatnya (fo2),
    // bukan pemilik folder induk — jalur token di bawah berbeda.
    assert_eq!(v["data"]["folder"]["ownerId"], "fo2");

    // Jalur token: link edit di folder → anonim bisa buat anak;
    // token tanpa parentId → 400; link view-only → 403.
    seed_share(
        &fx,
        "sh-fo-link",
        &folder_id,
        "fo1",
        None,
        "LINK",
        "edit",
        Some("tok-fo-edit"),
    )
    .await;
    let uri = "/api/folders?token=tok-fo-edit";
    let (st, v) = send_json(
        &app,
        "POST",
        uri,
        None,
        json!({"name": "Via Link", "parentId": folder_id}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["folder"]["ownerId"], "fo1");
    let (st, _) = send_json(&app, "POST", uri, None, json!({"name": "Tanpa Parent"})).await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "token tanpa parentId → 400");
    seed_share(
        &fx,
        "sh-fo-linkv",
        &folder_id,
        "fo1",
        None,
        "LINK",
        "view",
        Some("tok-fo-view"),
    )
    .await;
    let (st, _) = send_json(
        &app,
        "POST",
        "/api/folders?token=tok-fo-view",
        None,
        json!({"name": "Gagal", "parentId": folder_id}),
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN, "link view-only tak bisa create");

    // GET detail: parent nested {id,name} + permission owner untuk pemilik.
    let uri = format!("/api/folders/{child_id}");
    let (st, v) = send_json(&app, "GET", &uri, Some(&t1), json!({})).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["folder"]["parent"]["id"], folder_id);
    assert_eq!(v["data"]["folder"]["parent"]["name"], "Dokumen");
    assert_eq!(v["data"]["permission"], "owner");
    // Penerima share leluhur: permission view.
    let (st, v) = send_json(&app, "GET", &uri, Some(&t2), json!({})).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["permission"], "edit", "share edit leluhur");
    // Folder root: parent null.
    let uri_root = format!("/api/folders/{folder_id}");
    let (st, v) = send_json(&app, "GET", &uri_root, Some(&t1), json!({})).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert!(v["data"]["folder"]["parent"].is_null());
    // Tak ada → 404; asing tanpa akses → 403.
    let (st, v) = send_json(&app, "GET", "/api/folders/tidak-ada", Some(&t1), json!({})).await;
    assert_eq!(st, StatusCode::NOT_FOUND, "{v}");
    assert_eq!(v["error"], "Folder not found");
    seed_folder(&fx, "fo-privat", "Privat", None, "fo1", false).await;
    let (st, v) = send_json(&app, "GET", "/api/folders/fo-privat", Some(&t2), json!({})).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "{v}");
    assert_eq!(v["error"], "Access denied");

    // PATCH: rename pemilik; tanpa name = no-op sukses; bukan pemilik → 403;
    // tak ada → 404.
    let (st, v) = send_json(&app, "PATCH", &uri, Some(&t1), json!({"name": "Anak Baru"})).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["folder"]["name"], "Anak Baru");
    let (st, v) = send_json(&app, "PATCH", &uri, Some(&t1), json!({})).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(
        v["data"]["folder"]["name"], "Anak Baru",
        "tanpa name tak berubah"
    );
    let (st, _) = send_json(&app, "PATCH", &uri, Some(&t2), json!({"name": "Rampas"})).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "rename hanya pemilik");
    let (st, _) = send_json(
        &app,
        "PATCH",
        "/api/folders/tidak-ada",
        Some(&t1),
        json!({"name": "X"}),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);

    // DELETE: bukan pemilik → 403; tak ada → 404; pemilik → {success:true}
    // TANPA data, dan baris berubah isTrashed (soft delete).
    let (st, _) = send_json(&app, "DELETE", &uri, Some(&t2), json!({})).await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    let (st, _) = send_json(
        &app,
        "DELETE",
        "/api/folders/tidak-ada",
        Some(&t1),
        json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let (st, v) = send_json(&app, "DELETE", &uri, Some(&t1), json!({})).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v, json!({"success": true}));
    let trashed: i64 = sqlx::query_scalar("SELECT isTrashed FROM Folder WHERE id = ?")
        .bind(&child_id)
        .fetch_one(&fx.pool())
        .await
        .unwrap();
    assert_eq!(trashed, 1, "soft delete");

    fx.cleanup().await;
}

#[tokio::test]
async fn list_quirks_and_cursors() {
    let fx = TestFixture::new("listq").await.unwrap();
    fx.seed_user(
        "lo1",
        "list-owner@ravaa.local",
        "secret123",
        "user",
        5_368_709_120,
    )
    .await
    .unwrap();
    fx.seed_user(
        "lo2",
        "list-other@ravaa.local",
        "secret123",
        "user",
        5_368_709_120,
    )
    .await
    .unwrap();
    let app = fx.app();
    let t1 = fx
        .login(&app, "list-owner@ravaa.local", "secret123")
        .await
        .unwrap();
    let t2 = fx
        .login(&app, "list-other@ravaa.local", "secret123")
        .await
        .unwrap();

    // Struktur: root {fa, fb, ftrash} + file a/b/c (+trashed);
    // fa berisi fc1..fc3 + x.txt (+trashed) — _count menghitung trashed.
    seed_folder(&fx, "l-fa", "A", None, "lo1", false).await;
    seed_folder(&fx, "l-fb", "B", None, "lo1", false).await;
    seed_folder(&fx, "l-ftrash", "Sampah", None, "lo1", true).await;
    seed_folder(&fx, "l-fc1", "C1", Some("l-fa"), "lo1", false).await;
    seed_folder(&fx, "l-fc2", "C2", Some("l-fa"), "lo1", false).await;
    seed_folder(&fx, "l-fc3", "C3", Some("l-fa"), "lo1", false).await;
    seed_file(&fx, "l-fa-file", "a.txt", None, "lo1", false).await;
    seed_file(&fx, "l-fb-file", "b.txt", None, "lo1", false).await;
    seed_file(&fx, "l-fc-file", "c.txt", None, "lo1", false).await;
    seed_file(&fx, "l-trash-file", "z-trashed.txt", None, "lo1", true).await;
    seed_file(&fx, "l-x", "x.txt", Some("l-fa"), "lo1", false).await;
    seed_file(&fx, "l-xtrash", "y-trashed.txt", Some("l-fa"), "lo1", true).await;
    seed_file(
        &fx,
        "l-in-trash",
        "di-dalam.txt",
        Some("l-ftrash"),
        "lo1",
        false,
    )
    .await;

    // Root: hanya non-trashed, urut nama; _count fa = files 2 (incl.
    // trashed), children 3.
    let (st, v) = send_json(&app, "GET", "/api/files", Some(&t1), json!({})).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(ids(&v, "folders"), ["l-fa", "l-fb"]);
    assert_eq!(ids(&v, "files"), ["l-fa-file", "l-fb-file", "l-fc-file"]);
    let fa = &v["data"]["folders"][0];
    assert_eq!(fa["_count"]["files"], 2, "_count files termasuk trashed");
    assert_eq!(fa["_count"]["children"], 3);
    assert!(v["data"]["nextCursor"].is_null(), "tak penuh → null");

    // folderId=root dan kosong setara root.
    for uri in ["/api/files?folderId=root", "/api/files?folderId="] {
        let (st, v) = send_json(&app, "GET", uri, Some(&t1), json!({})).await;
        assert_eq!(st, StatusCode::OK, "{uri}");
        assert_eq!(ids(&v, "files").len(), 3, "{uri}");
    }

    // Folder tak ada → 404.
    let (st, v) = send_json(
        &app,
        "GET",
        "/api/files?folderId=tidak-ada",
        Some(&t1),
        json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND, "{v}");
    assert_eq!(v["error"], "Folder not found");

    // Folder trashed: pemilik tetap bisa mengintip isinya (quirk),
    // orang lain → 404.
    let (st, v) = send_json(
        &app,
        "GET",
        "/api/files?folderId=l-ftrash",
        Some(&t1),
        json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(ids(&v, "files"), ["l-in-trash"]);
    let (st, _) = send_json(
        &app,
        "GET",
        "/api/files?folderId=l-ftrash",
        Some(&t2),
        json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND, "trashed folder orang lain → 404");

    // limit ala parseInt JS:
    // 0 → kosong; NaN ("abc", "-") → 500; hex 0x2 → 2; biner 0b10 → 2;
    // oktal 0o10 → 8 (semua); "2xyz" → 2; negatif → abs; >100 → cap 100.
    let (st, v) = send_json(&app, "GET", "/api/files?limit=0", Some(&t1), json!({})).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(ids(&v, "files").len(), 0);
    assert_eq!(ids(&v, "folders").len(), 0);
    assert!(v["data"]["nextCursor"].is_null());
    for bad in ["abc", "-", "0x", "0b2", "0o9"] {
        let (st, _) = send_json(
            &app,
            "GET",
            &format!("/api/files?limit={bad}"),
            Some(&t1),
            json!({}),
        )
        .await;
        assert_eq!(st, StatusCode::INTERNAL_SERVER_ERROR, "limit={bad} → 500");
    }
    let (_, v) = send_json(&app, "GET", "/api/files?limit=0x2", Some(&t1), json!({})).await;
    assert_eq!(ids(&v, "files").len(), 2, "0x2 = 2: {v}");
    assert_eq!(
        v["data"]["nextCursor"], "l-fb-file",
        "nextCursor = file terakhir"
    );
    let (_, v) = send_json(&app, "GET", "/api/files?limit=0b10", Some(&t1), json!({})).await;
    assert_eq!(ids(&v, "files").len(), 2, "0b10 = 2");
    let (_, v) = send_json(&app, "GET", "/api/files?limit=0o10", Some(&t1), json!({})).await;
    assert_eq!(ids(&v, "files").len(), 3, "0o10 = 8 → semua");
    let (_, v) = send_json(&app, "GET", "/api/files?limit=2xyz", Some(&t1), json!({})).await;
    assert_eq!(ids(&v, "files").len(), 2, "parseInt berhenti di non-digit");
    let (_, v) = send_json(&app, "GET", "/api/files?limit=-2", Some(&t1), json!({})).await;
    assert_eq!(
        ids(&v, "files").len(),
        2,
        "negatif → abs (empiris Prisma lama)"
    );
    let (_, v) = send_json(&app, "GET", "/api/files?limit=999", Some(&t1), json!({})).await;
    assert_eq!(ids(&v, "files").len(), 3, "cap 100, data hanya 3");

    // Cursor file diterapkan independen ke query folders: cursor id file
    // 'b' → files lanjut [c], folders kosong (id cursor tak ada di filter
    // folders → rn > tak-hingga). Cursor tak dikenal → keduanya kosong.
    let (st, v) = send_json(
        &app,
        "GET",
        "/api/files?cursor=l-fb-file",
        Some(&t1),
        json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(ids(&v, "files"), ["l-fc-file"]);
    assert_eq!(ids(&v, "folders").len(), 0, "quirk: cursor sama ke folders");
    let (_, v) = send_json(
        &app,
        "GET",
        "/api/files?cursor=tidak-ada",
        Some(&t1),
        json!({}),
    )
    .await;
    assert_eq!(ids(&v, "files").len(), 0);
    assert_eq!(ids(&v, "folders").len(), 0);

    // nextCursor di fa, limit=2: files 1 (<limit), folders 2 (=limit).
    // Quirk: file terakhir MENANG jadi cursor walau halaman file tak
    // penuh; fallback ke folder hanya bila files kosong (skenario fb).
    let (st, v) = send_json(
        &app,
        "GET",
        "/api/files?folderId=l-fa&limit=2",
        Some(&t1),
        json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(ids(&v, "files"), ["l-x"]);
    assert_eq!(ids(&v, "folders"), ["l-fc1", "l-fc2"]);
    assert_eq!(
        v["data"]["nextCursor"], "l-x",
        "file terakhir diprioritaskan"
    );
    seed_folder(&fx, "l-fd1", "D1", Some("l-fb"), "lo1", false).await;
    seed_folder(&fx, "l-fd2", "D2", Some("l-fb"), "lo1", false).await;
    let (st, v) = send_json(
        &app,
        "GET",
        "/api/files?folderId=l-fb&limit=2",
        Some(&t1),
        json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(ids(&v, "files").len(), 0);
    assert_eq!(
        v["data"]["nextCursor"], "l-fd2",
        "files kosong → folder terakhir"
    );
    let (_, v) = send_json(
        &app,
        "GET",
        "/api/files?folderId=l-fa&cursor=l-fc2",
        Some(&t1),
        json!({}),
    )
    .await;
    assert_eq!(ids(&v, "folders"), ["l-fc3"], "halaman folder berikutnya");
    assert_eq!(ids(&v, "files").len(), 0, "cursor folder tak ada di files");

    // Folder shared: penerima (share view di fa) melihat isi milik owner;
    // asing tanpa share melihat kosong (filter owner pada jalur non-shared).
    seed_share(
        &fx,
        "sh-list",
        "l-fa",
        "lo1",
        Some("lo2"),
        "PRIVATE",
        "view",
        None,
    )
    .await;
    let (st, v) = send_json(
        &app,
        "GET",
        "/api/files?folderId=l-fa",
        Some(&t2),
        json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(
        ids(&v, "files"),
        ["l-x"],
        "penerima share melihat isi owner"
    );
    assert_eq!(ids(&v, "folders").len(), 3);
    fx.seed_user(
        "lo3",
        "list-stranger@ravaa.local",
        "secret123",
        "user",
        5_368_709_120,
    )
    .await
    .unwrap();
    let t3 = fx
        .login(&app, "list-stranger@ravaa.local", "secret123")
        .await
        .unwrap();
    let (st, v) = send_json(
        &app,
        "GET",
        "/api/files?folderId=l-fa",
        Some(&t3),
        json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(ids(&v, "files").len(), 0, "asing: filter owner → kosong");
    assert_eq!(ids(&v, "folders").len(), 0);

    // Penanda shared pada listing pemilik: fa punya share aktif → shared.
    let (_, v) = send_json(&app, "GET", "/api/files", Some(&t1), json!({})).await;
    assert_eq!(v["data"]["folders"][0]["shared"], true, "badge shared");

    fx.cleanup().await;
}
