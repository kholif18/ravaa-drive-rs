#![cfg(not(feature = "postgres"))]
//! Integration test My Shares: `GET /api/share?scope=mine|with-me`,
//! enrichment item/grup, `PATCH /api/share/{shareId}` (permission +
//! expiresAt), dan enrichment + share grup di `GET /api/files/shared`.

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
        storage_backend: Default::default(),
        s3_bucket: None,
        s3_region: "us-east-1".to_string(),
        s3_endpoint: None,
        s3_access_key_id: None,
        s3_secret_access_key: None,
        jwt_secret: b"test-secret-test-secret-test-secret".to_vec(),
        database_url: format!("file:{}", db_path.display()),
        database_path: db_path,
        upload_dir: std::env::temp_dir().join("ravaa-test-uploads"),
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
    token: &str,
    body: serde_json::Value,
) -> (StatusCode, serde_json::Value) {
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method(method)
                .uri(uri)
                .header(header::COOKIE, format!("token={token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(json_body(body))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = res.status();
    (status, body_json(res).await)
}

#[tokio::test]
async fn my_shares_flow() {
    let db_path = std::env::temp_dir().join(format!(
        "ravaa-drive-test-myshares-{}.db",
        std::process::id()
    ));
    for suf in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{suf}", db_path.display()));
    }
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
    .bind("Tim")
    .bind(None::<String>)
    .bind(db::prisma_now())
    .bind(db::prisma_now())
    .execute(&pool)
    .await
    .expect("insert group");
    sqlx::query(
        "INSERT INTO GroupMember (id, groupId, userId, role, createdAt) VALUES (?, ?, ?, ?, ?)",
    )
    .bind("gm-1")
    .bind("group-1")
    .bind("guest-1")
    .bind("member")
    .bind(db::prisma_now())
    .execute(&pool)
    .await
    .expect("insert member");
    sqlx::query(
        "INSERT INTO File (id, name, filePath, fileSize, mimeType, ownerId, isStarred, isTrashed, createdAt, updatedAt) \
         VALUES (?, ?, ?, ?, ?, ?, 0, 0, ?, ?)",
    )
    .bind("file-1")
    .bind("rahasia.txt")
    .bind("rahasia.txt")
    .bind(12i64)
    .bind("text/plain")
    .bind("owner-1")
    .bind(db::prisma_now())
    .bind(db::prisma_now())
    .execute(&pool)
    .await
    .expect("insert file");
    sqlx::query(
        "INSERT INTO Folder (id, name, parentId, ownerId, isTrashed, createdAt, updatedAt) \
         VALUES (?, ?, NULL, ?, 0, ?, ?)",
    )
    .bind("folder-1")
    .bind("Dokumen")
    .bind("owner-1")
    .bind(db::prisma_now())
    .bind(db::prisma_now())
    .execute(&pool)
    .await
    .expect("insert folder");
    // File kedua: starred, tanpa share apa pun (kontrol penanda).
    sqlx::query(
        "INSERT INTO File (id, name, filePath, fileSize, mimeType, ownerId, isStarred, isTrashed, createdAt, updatedAt) \
         VALUES (?, ?, ?, ?, ?, ?, 1, 0, ?, ?)",
    )
    .bind("file-2")
    .bind("polos.txt")
    .bind("polos.txt")
    .bind(4i64)
    .bind("text/plain")
    .bind("owner-1")
    .bind(db::prisma_now())
    .bind(db::prisma_now())
    .execute(&pool)
    .await
    .expect("insert file-2");

    let state = AppState::new(Arc::new(test_config(db_path)), pool);
    let app = build_app(state);
    let t_owner = login(&app, "owner@ravaa.local", "secret123").await;
    let t_guest = login(&app, "guest@ravaa.local", "secret123").await;

    // Buat 3 share: direct (user), link publik, grup.
    let (st, v) = send_json(
        &app,
        "POST",
        "/api/share",
        &t_owner,
        serde_json::json!({ "fileId": "file-1", "email": "guest@ravaa.local", "permission": "view" }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "share direct: {v}");
    let direct_id = v["data"]["share"]["id"]
        .as_str()
        .expect("direct id")
        .to_string();

    let (st, v) = send_json(
        &app,
        "POST",
        "/api/share",
        &t_owner,
        serde_json::json!({ "fileId": "file-1" }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "share link: {v}");
    let link_id = v["data"]["share"]["id"]
        .as_str()
        .expect("link id")
        .to_string();
    assert!(v["data"]["share"]["shareToken"]
        .as_str()
        .is_some_and(|t| !t.is_empty()));

    let (st, v) = send_json(
        &app,
        "POST",
        "/api/share",
        &t_owner,
        serde_json::json!({ "folderId": "folder-1", "groupId": "group-1", "permission": "edit" }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "share grup: {v}");

    // scope=mine (owner): 3 share + enrichment item/grup.
    let (st, v) = get_json(&app, "/api/share?scope=mine", &t_owner).await;
    assert_eq!(st, StatusCode::OK);
    let shares = v["data"]["shares"].as_array().expect("shares array");
    assert_eq!(shares.len(), 3, "mine owner: {v}");
    let direct = shares
        .iter()
        .find(|s| s["id"] == direct_id)
        .expect("direct ada di mine");
    assert_eq!(direct["item"]["name"], "rahasia.txt");
    assert_eq!(direct["item"]["type"], "file");
    assert_eq!(direct["sharedWith"]["email"], "guest@ravaa.local");
    let group_share = shares
        .iter()
        .find(|s| s["group"]["name"] == "Tim")
        .expect("share grup ada + group name ter-attach");
    assert_eq!(group_share["item"]["name"], "Dokumen");
    assert_eq!(group_share["item"]["type"], "folder");

    // scope=mine (guest): tidak ada (dia tidak membagikan apa pun).
    let (st, v) = get_json(&app, "/api/share?scope=mine", &t_guest).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["data"]["shares"].as_array().unwrap().len(), 0);

    // Default (tanpa scope) tetap kompatibel: guest melihat direct share.
    let (st, v) = get_json(&app, "/api/share", &t_guest).await;
    assert_eq!(st, StatusCode::OK);
    assert!(
        v["data"]["shares"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["id"] == direct_id),
        "default list guest memuat direct: {v}"
    );

    // scope=with-me (guest): hanya direct.
    let (st, v) = get_json(&app, "/api/share?scope=with-me", &t_guest).await;
    assert_eq!(st, StatusCode::OK);
    let mine = v["data"]["shares"].as_array().unwrap();
    assert_eq!(mine.len(), 1);
    assert_eq!(mine[0]["id"], direct_id);

    // PATCH oleh pemilik: permission + expiresAt (tanggal saja diterima).
    let (st, v) = send_json(
        &app,
        "PATCH",
        &format!("/api/share/{direct_id}"),
        &t_owner,
        serde_json::json!({ "permission": "edit", "expiresAt": "2099-01-01" }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "patch owner: {v}");
    assert_eq!(v["data"]["share"]["permission"], "edit");
    let exp = v["data"]["share"]["expiresAt"]
        .as_str()
        .expect("expiresAt terisi");
    assert!(
        exp.starts_with("2099-01-01"),
        "expiresAt ternormalisasi: {exp}"
    );

    // PATCH oleh bukan pemilik → 403; nilai invalid → 400; kosong → 400.
    let (st, _) = send_json(
        &app,
        "PATCH",
        &format!("/api/share/{direct_id}"),
        &t_guest,
        serde_json::json!({ "permission": "view" }),
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    let (st, _) = send_json(
        &app,
        "PATCH",
        &format!("/api/share/{direct_id}"),
        &t_owner,
        serde_json::json!({ "permission": "root" }),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    let (st, _) = send_json(
        &app,
        "PATCH",
        &format!("/api/share/{direct_id}"),
        &t_owner,
        serde_json::json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    let (st, _) = send_json(
        &app,
        "PATCH",
        "/api/share/tidak-ada",
        &t_owner,
        serde_json::json!({ "permission": "view" }),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);

    // expiresAt null → hapus expiry.
    let (st, v) = send_json(
        &app,
        "PATCH",
        &format!("/api/share/{direct_id}"),
        &t_owner,
        serde_json::json!({ "expiresAt": null }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "patch clear expiry: {v}");
    assert!(v["data"]["share"]["expiresAt"].is_null());

    // Revoke link (DELETE soft) lalu PATCH → 409.
    let (st, _) = send_json(
        &app,
        "DELETE",
        &format!("/api/share/{link_id}"),
        &t_owner,
        serde_json::json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let (st, _) = send_json(
        &app,
        "PATCH",
        &format!("/api/share/{link_id}"),
        &t_owner,
        serde_json::json!({ "permission": "edit" }),
    )
    .await;
    assert_eq!(st, StatusCode::CONFLICT);

    // Setelah revoke, link hilang dari My Shares (scope=mine); direct +
    // grup tetap ada (2).
    let (st, v) = get_json(&app, "/api/share?scope=mine", &t_owner).await;
    assert_eq!(st, StatusCode::OK);
    let mine = v["data"]["shares"].as_array().expect("shares");
    assert_eq!(mine.len(), 2, "link revoked hilang dari mine: {v}");
    assert!(mine.iter().all(|s| s["id"] != link_id));
    // Tab Revoked: hanya link yang sudah dicabut.
    let (st, v) = get_json(&app, "/api/share?scope=mine-revoked", &t_owner).await;
    assert_eq!(st, StatusCode::OK);
    let revoked = v["data"]["shares"].as_array().expect("revoked shares");
    assert_eq!(revoked.len(), 1, "mine-revoked: {v}");
    assert_eq!(revoked[0]["id"], link_id);
    assert!(revoked[0]["revokedAt"]
        .as_str()
        .is_some_and(|s| !s.is_empty()));

    // Shared with me (guest): file direct + folder via GRUP, keduanya
    // membawa enrichment share.sharedBy + permission.
    let (st, v) = get_json(&app, "/api/files/shared", &t_guest).await;
    assert_eq!(st, StatusCode::OK, "files/shared: {v}");
    let files = v["data"]["files"].as_array().expect("files");
    assert_eq!(files.len(), 1);
    assert_eq!(files[0]["share"]["sharedBy"]["email"], "owner@ravaa.local");
    assert_eq!(files[0]["share"]["permission"], "edit");
    let folders = v["data"]["folders"].as_array().expect("folders");
    assert_eq!(folders.len(), 1, "folder grup ikut tampil: {v}");
    assert_eq!(folders[0]["id"], "folder-1");
    assert_eq!(folders[0]["share"]["permission"], "edit");
    assert_eq!(folders[0]["share"]["sharedWithGroupId"], "group-1");

    // ── Penanda visual shared/starred di listing ──────────────────────
    // Link file-1 sudah direvoke di atas → jenisnya tersisa ["user"] saja.
    let (st, v) = get_json(&app, "/api/files", &t_owner).await;
    assert_eq!(st, StatusCode::OK, "list files: {v}");
    let listed = v["data"]["files"].as_array().expect("files list");
    let f1 = listed
        .iter()
        .find(|f| f["id"] == "file-1")
        .expect("file-1 terdaftar");
    assert_eq!(f1["shared"], true);
    let f1_types: Vec<&str> = f1["shareTypes"]
        .as_array()
        .expect("shareTypes")
        .iter()
        .filter_map(|t| t.as_str())
        .collect();
    assert_eq!(
        f1_types,
        vec!["user"],
        "link yang direvoke tidak ikut: {f1}"
    );
    let f2 = listed
        .iter()
        .find(|f| f["id"] == "file-2")
        .expect("file-2 terdaftar");
    assert!(
        f2.get("shared").is_none(),
        "file tanpa share tidak ditandai: {f2}"
    );

    let listed_folders = v["data"]["folders"].as_array().expect("folders list");
    let d1 = listed_folders
        .iter()
        .find(|f| f["id"] == "folder-1")
        .expect("folder-1 terdaftar");
    assert_eq!(d1["shared"], true);
    let d1_types: Vec<&str> = d1["shareTypes"]
        .as_array()
        .expect("shareTypes")
        .iter()
        .filter_map(|t| t.as_str())
        .collect();
    assert_eq!(d1_types, vec!["group"]);

    // Recent ikut tertandai; starred memuat file-2 (belum ada share).
    let (st, v) = get_json(&app, "/api/files/recent", &t_owner).await;
    assert_eq!(st, StatusCode::OK, "recent: {v}");
    let rec = v["data"]["files"].as_array().expect("recent files");
    let rec_f1 = rec
        .iter()
        .find(|f| f["id"] == "file-1")
        .expect("file-1 di recent");
    assert_eq!(rec_f1["shared"], true);
    let (st, v) = get_json(&app, "/api/files/starred", &t_owner).await;
    assert_eq!(st, StatusCode::OK, "starred: {v}");
    let starred = v["data"]["files"].as_array().expect("starred files");
    assert!(starred.iter().any(|f| f["id"] == "file-2"));

    // Link baru di file-2 (starred) → penanda muncul juga di starred.
    let (st, v) = send_json(
        &app,
        "POST",
        "/api/share",
        &t_owner,
        serde_json::json!({ "fileId": "file-2" }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "link file-2: {v}");
    let (st, v) = get_json(&app, "/api/files/starred", &t_owner).await;
    assert_eq!(st, StatusCode::OK);
    let starred = v["data"]["files"].as_array().expect("starred files");
    let sf2 = starred
        .iter()
        .find(|f| f["id"] == "file-2")
        .expect("file-2 di starred");
    assert_eq!(sf2["shared"], true);
    let sf2_types: Vec<&str> = sf2["shareTypes"]
        .as_array()
        .expect("shareTypes")
        .iter()
        .filter_map(|t| t.as_str())
        .collect();
    assert_eq!(sf2_types, vec!["link"]);

    // DELETE kedua pada share yang sudah revoked = hapus permanen dari
    // riwayat (tab Revoked kosong lagi); PATCH tetap tidak bisa menghidupkan.
    let (st, _) = send_json(
        &app,
        "DELETE",
        &format!("/api/share/{link_id}"),
        &t_owner,
        serde_json::json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let (st, v) = get_json(&app, "/api/share?scope=mine-revoked", &t_owner).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["data"]["shares"].as_array().unwrap().len(), 0);
    let (st, _) = send_json(
        &app,
        "PATCH",
        &format!("/api/share/{link_id}"),
        &t_owner,
        serde_json::json!({ "permission": "edit" }),
    )
    .await;
    assert_eq!(
        st,
        StatusCode::NOT_FOUND,
        "share yang sudah dihapus permanen tidak bisa dihidupkan"
    );
}
