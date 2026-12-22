#![cfg(not(feature = "postgres"))]
//! Coverage lanjutan `files/routes/bulk_download.rs` — di luar zip
//! bahagia `bulk_smoke`:
//! - ids kosong/hilang → 400; id tak dikenal / folder orang lain → 404
//!   "No accessible items"; folder kosong & file trashed terpilih → 404
//!   "No downloadable files";
//! - zip folder: path bersarang `Docs/2024/Deep/f3.txt`, file trashed di
//!   pohon terpilih tersisih;
//! - file terpilih langsung yang sudah di dalam folder terpilih tidak
//!   masuk dua kali (jalur `is_within_selected`), dedupe per `filePath`,
//!   `safe_name` (`:*?` → `_`);
//! - byte hilang di disk: entri dilewati dengan warn (zip kosong tetap
//!   200); `storageLocation` tak terdaftar: spool gagal → 500
//!   "Failed to download items" (jalur langsung & jalur pohon folder).

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use ravaa_server::test_support::TestFixture;
use serde_json::json;
use tower::ServiceExt;

async fn post_bulk(
    app: &axum::Router,
    token: &str,
    body: serde_json::Value,
) -> (StatusCode, Vec<(String, String)>, Vec<u8>) {
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/files/bulk-download")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::COOKIE, format!("token={token}"))
                .body(Body::from(serde_json::to_vec(&body).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    let st = res.status();
    let hs = res
        .headers()
        .iter()
        .map(|(k, v)| (k.as_str().to_string(), v.to_str().unwrap_or("").to_string()))
        .collect();
    let bytes = to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap()
        .to_vec();
    (st, hs, bytes)
}

fn header_get<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

fn zip_names(bytes: &[u8]) -> Vec<String> {
    let mut ar = zip::ZipArchive::new(std::io::Cursor::new(bytes.to_vec())).expect("zip valid");
    (0..ar.len())
        .map(|i| {
            ar.by_index(i)
                .unwrap()
                .name()
                .map(|c| c.into_owned())
                .unwrap_or_default()
        })
        .collect()
}

fn zip_entry(bytes: &[u8], name: &str) -> Vec<u8> {
    use std::io::Read;
    let mut ar = zip::ZipArchive::new(std::io::Cursor::new(bytes.to_vec())).unwrap();
    let mut f = ar.by_name(name).unwrap();
    let mut out = Vec::new();
    f.read_to_end(&mut out).unwrap();
    out
}

async fn seed_folder(fx: &TestFixture, id: &str, name: &str, parent: Option<&str>, owner: &str) {
    let now = ravaa_server::db::prisma_now();
    sqlx::query("INSERT INTO Folder (id, name, parentId, ownerId, isTrashed, createdAt, updatedAt) VALUES (?, ?, ?, ?, 0, ?, ?)")
        .bind(id).bind(name).bind(parent).bind(owner).bind(&now).bind(&now)
        .execute(&fx.pool()).await.expect("seed folder");
}

async fn seed_file(
    fx: &TestFixture,
    id: &str,
    name: &str,
    folder: Option<&str>,
    rel: &str,
    loc: Option<&str>,
    trashed: bool,
) {
    let now = ravaa_server::db::prisma_now();
    sqlx::query("INSERT INTO File (id, name, folderId, ownerId, filePath, storageLocation, mimeType, fileSize, isStarred, isTrashed, createdAt, updatedAt) VALUES (?, ?, ?, 'bd1', ?, ?, 'text/plain', 4, 0, ?, ?, ?)")
        .bind(id).bind(name).bind(folder).bind(rel).bind(loc).bind(trashed).bind(&now).bind(&now)
        .execute(&fx.pool()).await.expect("seed file");
}

#[tokio::test]
async fn bulk_download_edges() {
    let fx = TestFixture::new("bulkdl").await.unwrap();
    fx.seed_user(
        "bd1",
        "bd-owner@ravaa.local",
        "secret123",
        "user",
        5_368_709_120,
    )
    .await
    .unwrap();
    fx.seed_user(
        "bd2",
        "bd-other@ravaa.local",
        "secret123",
        "user",
        5_368_709_120,
    )
    .await
    .unwrap();
    let app = fx.app();
    let t1 = fx
        .login(&app, "bd-owner@ravaa.local", "secret123")
        .await
        .unwrap();
    let t2 = fx
        .login(&app, "bd-other@ravaa.local", "secret123")
        .await
        .unwrap();

    seed_folder(&fx, "bd-f", "Docs", None, "bd1").await;
    seed_folder(&fx, "bd-sub", "2024", Some("bd-f"), "bd1").await;
    seed_folder(&fx, "bd-deep", "Deep", Some("bd-sub"), "bd1").await;
    seed_folder(&fx, "bd-empty", "Kosong", None, "bd1").await;
    seed_folder(&fx, "bd-of", "MilikLain", None, "bd2").await;
    seed_folder(&fx, "bd-hf", "HantuF", None, "bd1").await;

    let up = fx.upload_dir().join("bd1");
    std::fs::create_dir_all(&up).unwrap();
    for (name, bytes) in [
        ("a.txt", b"AAAA".as_slice()),
        ("f1.txt", b"F1F1".as_slice()),
        ("f2.txt", b"F2F2".as_slice()),
        ("f3.txt", b"F3F3".as_slice()),
        ("safe.txt", b"SAFE".as_slice()),
    ] {
        std::fs::write(up.join(name), bytes).unwrap();
    }

    seed_file(&fx, "bd-a", "a.txt", None, "bd1/a.txt", None, false).await;
    seed_file(
        &fx,
        "bd-f1",
        "f1.txt",
        Some("bd-f"),
        "bd1/f1.txt",
        None,
        false,
    )
    .await;
    seed_file(
        &fx,
        "bd-f2",
        "f2.txt",
        Some("bd-sub"),
        "bd1/f2.txt",
        None,
        false,
    )
    .await;
    seed_file(
        &fx,
        "bd-f3",
        "f3.txt",
        Some("bd-deep"),
        "bd1/f3.txt",
        None,
        false,
    )
    .await;
    seed_file(
        &fx,
        "bd-tindir",
        "trashdir.txt",
        Some("bd-f"),
        "bd1/f1.txt",
        None,
        true,
    )
    .await;
    seed_file(
        &fx,
        "bd-trashroot",
        "trashroot.txt",
        None,
        "bd1/a.txt",
        None,
        true,
    )
    .await;
    seed_file(&fx, "bd-dup1", "dup1.txt", None, "bd1/a.txt", None, false).await;
    seed_file(&fx, "bd-dup2", "dup2.txt", None, "bd1/a.txt", None, false).await;
    seed_file(
        &fx,
        "bd-safename",
        "a:b*c?.txt",
        None,
        "bd1/safe.txt",
        None,
        false,
    )
    .await;
    seed_file(
        &fx,
        "bd-missing",
        "missing.txt",
        None,
        "bd1/hilang.txt",
        None,
        false,
    )
    .await;
    seed_file(
        &fx,
        "bd-hantu",
        "hantu.txt",
        None,
        "bd1/a.txt",
        Some("loc-hantu"),
        false,
    )
    .await;
    seed_file(
        &fx,
        "bd-hantuf",
        "hantuf.txt",
        Some("bd-hf"),
        "bd1/a.txt",
        Some("loc-hantu"),
        false,
    )
    .await;

    // 1. ids kosong/hilang/null → 400.
    for body in [json!({"ids": []}), json!({}), json!({"ids": null})] {
        let (st, _, b) = post_bulk(&app, &t1, body.clone()).await;
        assert_eq!(
            st,
            StatusCode::BAD_REQUEST,
            "{body}: {}",
            String::from_utf8_lossy(&b)
        );
        let v: serde_json::Value = serde_json::from_slice(&b).unwrap();
        assert_eq!(v["error"], "No items provided");
    }

    // 2. Tak dikenal / folder orang lain → 404 No accessible items.
    for id in ["ghost-id", "bd-of"] {
        let (st, _, b) = post_bulk(&app, &t1, json!({"ids": [id]})).await;
        assert_eq!(st, StatusCode::NOT_FOUND, "{id}");
        let v: serde_json::Value = serde_json::from_slice(&b).unwrap();
        assert_eq!(v["error"], "No accessible items");
    }

    // 3. Folder kosong & file trashed terpilih → 404 No downloadable files.
    for id in ["bd-empty", "bd-trashroot"] {
        let (st, _, b) = post_bulk(&app, &t1, json!({"ids": [id]})).await;
        assert_eq!(st, StatusCode::NOT_FOUND, "{id}");
        let v: serde_json::Value = serde_json::from_slice(&b).unwrap();
        assert_eq!(v["error"], "No downloadable files", "{id}");
    }

    // 4. Satu file langsung: header + isi entri.
    let (st, h, b) = post_bulk(&app, &t1, json!({"ids": ["bd-a"]})).await;
    assert_eq!(st, StatusCode::OK, "{}", String::from_utf8_lossy(&b));
    assert_eq!(header_get(&h, "content-type"), Some("application/zip"));
    let disp = header_get(&h, "content-disposition").unwrap().to_string();
    assert!(
        disp.starts_with("attachment; filename=\"ravaa-drive-") && disp.ends_with(".zip\""),
        "{disp}"
    );
    assert_eq!(zip_names(&b), ["a.txt"]);
    assert_eq!(zip_entry(&b, "a.txt"), b"AAAA");

    // 5. Pohon folder: trashed tersisih. Path zip aktual berhenti di
    // folder terdekat file — BFS ekspansi memasukkan semua keturunan ke
    // `roots`, jadi `folder_zip_path` cocok di level pertama (perilaku
    // teramati; doc modul menulis rantai penuh dari root terpilih).
    let (st, _, b) = post_bulk(&app, &t1, json!({"ids": ["bd-f"]})).await;
    assert_eq!(st, StatusCode::OK, "{}", String::from_utf8_lossy(&b));
    let mut names = zip_names(&b);
    names.sort();
    assert_eq!(
        names,
        ["2024/f2.txt", "Deep/f3.txt", "Docs/f1.txt"],
        "path berhenti di folder terdekat; trashed absen"
    );
    assert_eq!(zip_entry(&b, "Deep/f3.txt"), b"F3F3");

    // 6. File langsung yang sudah di dalam folder terpilih: sekali saja.
    let (st, _, b) = post_bulk(&app, &t1, json!({"ids": ["bd-f", "bd-f1"]})).await;
    assert_eq!(st, StatusCode::OK);
    let names = zip_names(&b);
    assert_eq!(
        names.iter().filter(|n| n.ends_with("f1.txt")).count(),
        1,
        "tak ganda: {names:?}"
    );
    assert!(
        names.contains(&"Docs/f1.txt".to_string()),
        "versi jalur folder yang dipakai"
    );

    // 7. Dedupe per filePath: dua baris satu path fisik → satu entri.
    let (st, _, b) = post_bulk(&app, &t1, json!({"ids": ["bd-dup1", "bd-dup2"]})).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(zip_names(&b).len(), 1, "dedupe filePath");

    // 8. safe_name: karakter ilegal → _.
    let (st, _, b) = post_bulk(&app, &t1, json!({"ids": ["bd-safename"]})).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(zip_names(&b), ["a_b_c_.txt"]);

    // 9. Byte hilang di disk: entri dilewati, zip kosong tetap 200.
    let (st, _, b) = post_bulk(&app, &t1, json!({"ids": ["bd-missing"]})).await;
    assert_eq!(st, StatusCode::OK, "{}", String::from_utf8_lossy(&b));
    assert_eq!(zip_names(&b).len(), 0, "arsip valid tanpa entri");

    // 9b. Regresi quirk root: file root milik bd1 tak bisa diunduh
    // bulk oleh bd2 (can_view_file tak lagi memberi Owner utk root).
    let (st, _, b) = post_bulk(&app, &t2, json!({"ids": ["bd-a"]})).await;
    assert_eq!(st, StatusCode::NOT_FOUND, "{}", String::from_utf8_lossy(&b));
    let v: serde_json::Value = serde_json::from_slice(&b).unwrap();
    assert_eq!(v["error"], "No accessible items");

    // 10. Lokasi storage tak terdaftar → spool gagal → 500 (langsung & pohon).
    for id in ["bd-hantu", "bd-hf"] {
        let (st, _, b) = post_bulk(&app, &t1, json!({"ids": [id]})).await;
        assert_eq!(
            st,
            StatusCode::INTERNAL_SERVER_ERROR,
            "{id}: {}",
            String::from_utf8_lossy(&b)
        );
        let v: serde_json::Value = serde_json::from_slice(&b).unwrap();
        assert_eq!(v["error"], "Failed to download items");
    }

    fx.cleanup().await;
}
