#![cfg(not(feature = "postgres"))]
//! Integration test batch 10: `GET /api/files/duplicates` — mirror
//! `app/api/files/duplicates/route.ts` (hashing lazy SHA-1 batch 200,
//! grup identik, urut `size*count` DESC, `fileSize` number, skip bytes
//! hilang, file trashed/orang lain tak ikut).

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
use serde_json::{json, Value};
use sqlx::Row;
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
                .body(json_body(json!({ "email": email, "password": password })))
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

async fn get(app: &axum::Router, uri: &str, token: Option<&str>) -> (StatusCode, Value) {
    let mut rb = Request::builder().method("GET").uri(uri);
    if let Some(t) = token {
        rb = rb.header(header::COOKIE, format!("token={t}"));
    }
    let res = app
        .clone()
        .oneshot(rb.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = res.status();
    (status, body_json(res).await)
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

/// Insert baris File + bytes-nya (kecuali `with_bytes = false`).
#[allow(clippy::too_many_arguments)]
async fn insert_file(
    pool: &sqlx::SqlitePool,
    id: &str,
    owner: &str,
    name: &str,
    content: &[u8],
    trashed: bool,
    content_hash: Option<&str>,
    with_bytes: bool,
) {
    if with_bytes {
        let dir = std::env::temp_dir()
            .join("ravaa-test-uploads")
            .join("uploads");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(format!("{id}.txt")), content).unwrap();
    }
    sqlx::query(
        "INSERT INTO File (id, name, filePath, fileSize, mimeType, ownerId, isTrashed, contentHash, createdAt, updatedAt) \
         VALUES (?, ?, ?, ?, 'text/plain', ?, ?, ?, ?, ?)",
    )
    .bind(id)
    .bind(name)
    .bind(format!("uploads/{id}.txt"))
    .bind(content.len() as i64)
    .bind(owner)
    .bind(trashed)
    .bind(content_hash)
    .bind(db::prisma_now())
    .bind(db::prisma_now())
    .execute(pool)
    .await
    .expect("insert file");
}

async fn tmp_db(tag: &str) -> (PathBuf, sqlx::SqlitePool) {
    let pid = std::process::id();
    let db_path = std::env::temp_dir().join(format!("ravaa-dup-{tag}-{pid}.db"));
    let _ = std::fs::remove_file(&db_path);
    let pool = db::connect(&db_path).await.expect("buka db");
    (db_path, pool)
}

#[tokio::test]
async fn duplicates_flow() {
    let (db_path, pool) = tmp_db("d").await;
    insert_user(&pool, "d1", "d1@ravaa.local").await;
    insert_user(&pool, "d2", "d2@ravaa.local").await;

    // A & B identik ("DUP-DUP-DUP!"), C unik, D trashed (identik A/B),
    // E milik d2 (identik A/B), H tanpa bytes (hash gagal).
    insert_file(
        &pool,
        "A",
        "d1",
        "a.txt",
        b"DUP-DUP-DUP!",
        false,
        None,
        true,
    )
    .await;
    insert_file(
        &pool,
        "B",
        "d1",
        "b.txt",
        b"DUP-DUP-DUP!",
        false,
        None,
        true,
    )
    .await;
    insert_file(
        &pool,
        "C",
        "d1",
        "c.txt",
        b"UNIK-BANGET!",
        false,
        None,
        true,
    )
    .await;
    insert_file(&pool, "D", "d1", "d.txt", b"DUP-DUP-DUP!", true, None, true).await;
    insert_file(
        &pool,
        "E",
        "d2",
        "e.txt",
        b"DUP-DUP-DUP!",
        false,
        None,
        true,
    )
    .await;
    insert_file(&pool, "H", "d1", "h.txt", b"", false, None, false).await;
    // F & G sudah ter-hash dengan hash palsu sama (tak perlu di-hash lagi).
    insert_file(
        &pool,
        "F",
        "d1",
        "f.txt",
        b"isi-f",
        false,
        Some("fffffakehash"),
        true,
    )
    .await;
    insert_file(
        &pool,
        "G",
        "d1",
        "g.txt",
        b"isi-g",
        false,
        Some("fffffakehash"),
        true,
    )
    .await;

    let app = build_app(AppState::new(
        Arc::new(test_config(db_path.clone())),
        pool.clone(),
    ));
    let t1 = login(&app, "d1@ravaa.local", "secret123").await;

    // 401 tanpa sesi.
    let (st, _) = get(&app, "/api/files/duplicates", None).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    let (st, v) = get(&app, "/api/files/duplicates", Some(&t1)).await;
    assert_eq!(st, StatusCode::OK, "{v}");

    let d = &v["data"];
    // totalFiles: non-trashed milik d1 = A,B,C,H,F,G (6) — D trashed, E d2.
    assert_eq!(d["totalFiles"], 6, "{v}");
    // hashedNow: A,B,C sukses (3); H gagal (bytes hilang) → tak dihitung.
    assert_eq!(d["hashedNow"], 3, "{v}");
    // remainingToHash: hanya H yang masih tanpa hash.
    assert_eq!(d["remainingToHash"], 1, "{v}");

    let groups = d["groups"].as_array().unwrap();
    assert_eq!(groups.len(), 2, "grup A+B dan F+G: {v}");

    // Urut size*count DESC: F+G (5*2=10) vs A+B (12*2=24) → A+B dulu.
    let g0 = &groups[0];
    // Urutan anggota = updatedAt DESC (tie → rowid) — bandingkan tanpa urutan.
    let mut ids0: Vec<&str> = g0["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["id"].as_str().unwrap())
        .collect();
    ids0.sort_unstable();
    assert_eq!(ids0, vec!["A", "B"], "grup pertama: {v}");
    assert_eq!(g0["count"], 2);
    assert_eq!(g0["size"], 12);
    // fileSize = number (Number() Prisma BigInt — bukan string).
    assert!(
        g0["files"][0]["fileSize"].is_number(),
        "fileSize number: {g0}"
    );
    // updatedAt = string ISO.
    let upd = g0["files"][0]["updatedAt"].as_str().unwrap();
    assert!(upd.ends_with('Z') && upd.contains('T'), "ISO: {upd}");

    let g1 = &groups[1];
    let mut ids1: Vec<&str> = g1["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["id"].as_str().unwrap())
        .collect();
    ids1.sort_unstable();
    assert_eq!(ids1, vec!["F", "G"], "grup kedua (pre-hash): {v}");
    assert_eq!(g1["hash"], "fffffakehash");

    // Hash tersimpan di DB (A,B,C) — H tetap NULL.
    let hashed: i64 = sqlx::query("SELECT COUNT(*) FROM File WHERE contentHash IS NOT NULL")
        .fetch_one(&pool)
        .await
        .unwrap()
        .get(0);
    assert_eq!(hashed, 5, "A,B,C,F,G");
    let h_hash: Option<String> = sqlx::query("SELECT contentHash FROM File WHERE id = 'H'")
        .fetch_one(&pool)
        .await
        .unwrap()
        .get("contentHash");
    assert!(h_hash.is_none(), "H tetap tanpa hash (bytes hilang)");

    // Permintaan kedua: sisa H sudah dicoba lagi → hashedNow 0, tetap 1.
    let (st, v2) = get(&app, "/api/files/duplicates", Some(&t1)).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v2["data"]["hashedNow"], 0, "{v2}");
    assert_eq!(v2["data"]["remainingToHash"], 1, "H terus gagal: {v2}");

    // Bersihkan bytes uji (jangan sentuh dir bersama — test bin lain pakai).
    for id in ["A", "B", "C", "D", "E", "F", "G"] {
        let _ = std::fs::remove_file(
            std::env::temp_dir()
                .join("ravaa-test-uploads")
                .join("uploads")
                .join(format!("{id}.txt")),
        );
    }
}

#[tokio::test]
async fn duplicates_batch_limit() {
    let (db_path, pool) = tmp_db("batch").await;
    insert_user(&pool, "b1", "b1@ravaa.local").await;

    // 205 file tanpa hash → batch pertama 200, sisa 5.
    for i in 0..205 {
        insert_file(
            &pool,
            &format!("b{i}"),
            "b1",
            &format!("b{i}.txt"),
            b"isi-sama",
            false,
            None,
            true,
        )
        .await;
    }

    let app = build_app(AppState::new(
        Arc::new(test_config(db_path.clone())),
        pool.clone(),
    ));
    let t1 = login(&app, "b1@ravaa.local", "secret123").await;

    let (st, v) = get(&app, "/api/files/duplicates", Some(&t1)).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["hashedNow"], 200, "batch = HASH_BATCH_SIZE: {v}");
    assert_eq!(v["data"]["remainingToHash"], 5, "{v}");

    let (st, v2) = get(&app, "/api/files/duplicates", Some(&t1)).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v2["data"]["hashedNow"], 5, "lanjutan: {v2}");
    assert_eq!(v2["data"]["remainingToHash"], 0, "{v2}");

    // Semua identik → 1 grup berisi 205 file.
    let groups = v2["data"]["groups"].as_array().unwrap();
    assert_eq!(groups.len(), 1, "{v2}");
    assert_eq!(groups[0]["count"], 205);
    assert_eq!(groups[0]["files"].as_array().unwrap().len(), 205);

    for i in 0..205 {
        let _ = std::fs::remove_file(
            std::env::temp_dir()
                .join("ravaa-test-uploads")
                .join("uploads")
                .join(format!("b{i}.txt")),
        );
    }
}
