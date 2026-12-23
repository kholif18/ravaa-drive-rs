#![cfg(not(feature = "postgres"))]
//! Coverage lanjutan `files/routes/upload.rs` — cabang yang belum teruji
//! di `upload_smoke.rs`/`edge_cases_smoke.rs`:
//! - tanpa field file → 400 "No file provided"; body multipart rusak → 400;
//! - konflik tanpa mode → 409 dengan `conflict.name` = nama MENTAH
//!   (termasuk prefix path `sub/...`);
//! - field form `folderId`/`mode` menang atas query; nilai form "null"
//!   diabaikan ke query;
//! - overwrite via form: versioned + FileVersion; proyeksi kuota
//!   overwrite (used − lama + baru) ditolak/diterima sesuai batas;
//! - quirk: upload hanya-token lolos izin folder lalu 404 "User not
//!   found" di cek kuota sesi kedua; tanpa sesi/token → 401.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use ravaa_server::test_support::{read_json, send_json, TestFixture};
use serde_json::{json, Value};
use tower::ServiceExt;

const BOUNDARY: &str = "----ravaaTestBoundary1234";

enum Field {
    Text(&'static str, String),
    File(&'static str, String, Vec<u8>),
    /// Field file TANPA header Content-Type (mime → octet-stream).
    FileNoType(&'static str, String, Vec<u8>),
}

fn mp_body(fields: &[Field]) -> Vec<u8> {
    let mut body: Vec<u8> = Vec::new();
    for f in fields {
        body.extend_from_slice(format!("--{BOUNDARY}\r\n").as_bytes());
        match f {
            Field::Text(name, value) => {
                body.extend_from_slice(
                    format!("Content-Disposition: form-data; name=\"{name}\"\r\n\r\n").as_bytes(),
                );
                body.extend_from_slice(value.as_bytes());
            }
            Field::FileNoType(name, filename, bytes) => {
                body.extend_from_slice(
                    format!(
                        "Content-Disposition: form-data; name=\"{name}\"; filename=\"{filename}\"\r\n\r\n"
                    )
                    .as_bytes(),
                );
                body.extend_from_slice(bytes);
            }
            Field::File(name, filename, bytes) => {
                body.extend_from_slice(
                    format!(
                        "Content-Disposition: form-data; name=\"{name}\"; filename=\"{filename}\"\r\nContent-Type: text/plain\r\n\r\n"
                    )
                    .as_bytes(),
                );
                body.extend_from_slice(bytes);
            }
        }
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{BOUNDARY}--\r\n").as_bytes());
    body
}

async fn post_mp(
    app: &axum::Router,
    uri: &str,
    cookie: Option<&str>,
    body: Vec<u8>,
) -> (StatusCode, Value) {
    let mut req = Request::builder().method("POST").uri(uri).header(
        header::CONTENT_TYPE,
        format!("multipart/form-data; boundary={BOUNDARY}"),
    );
    if let Some(t) = cookie {
        req = req.header(header::COOKIE, format!("token={t}"));
    }
    let res = app
        .clone()
        .oneshot(req.body(Body::from(body)).unwrap())
        .await
        .unwrap();
    let st = res.status();
    (st, read_json(res).await)
}

async fn raw_text(app: &axum::Router, uri: &str, cookie: &str) -> String {
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(uri)
                .header(header::COOKIE, format!("token={cookie}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let bytes = to_bytes(res.into_body(), usize::MAX).await.unwrap();
    String::from_utf8_lossy(&bytes).into_owned()
}

#[tokio::test]
async fn upload_form_conflict_and_quota_edges() {
    let fx = TestFixture::new("upedge").await.unwrap();
    fx.seed_user(
        "ue1",
        "upedge@ravaa.local",
        "secret123",
        "user",
        5_368_709_120,
    )
    .await
    .unwrap();
    let app = fx.app();
    let tok = fx
        .login(&app, "upedge@ravaa.local", "secret123")
        .await
        .unwrap();

    let mk_folder = |name: &'static str| {
        let app = app.clone();
        let tok = tok.clone();
        async move {
            let (st, v) = send_json(
                &app,
                "POST",
                "/api/folders",
                Some(&tok),
                json!({"name": name}),
            )
            .await;
            assert_eq!(st, StatusCode::OK, "{v}");
            v["data"]["folder"]["id"].as_str().unwrap().to_string()
        }
    };
    let fold_a = mk_folder("A").await;
    let fold_b = mk_folder("B").await;

    // 1. Tanpa field file → 400 persis.
    let (st, v) = post_mp(
        &app,
        "/api/files/upload",
        Some(&tok),
        mp_body(&[Field::Text("folderId", fold_a.clone())]),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"], "No file provided");

    // 2. Body multipart rusak (bukan format multipart) → 400 "multipart: …".
    let (st, v) = post_mp(
        &app,
        "/api/files/upload",
        Some(&tok),
        b"sampah-bukan-multipart".to_vec(),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    assert!(
        v["error"].as_str().unwrap().starts_with("multipart:"),
        "{v}"
    );

    // 3. Upload awal: filename berprefix path → leaf disimpan.
    let (st, v) = post_mp(
        &app,
        &format!("/api/files/upload?folderId={fold_a}"),
        Some(&tok),
        mp_body(&[Field::File(
            "file",
            "sub/catatan.txt".into(),
            b"v1-isi".to_vec(),
        )]),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["versioned"], false);
    let file_id = v["data"]["file"]["id"].as_str().unwrap().to_string();
    assert_eq!(v["data"]["file"]["name"], "catatan.txt", "leaf saja");

    // 4. Ulang nama mentah sama tanpa mode → 409 conflict.name RAW.
    let (st, v) = post_mp(
        &app,
        &format!("/api/files/upload?folderId={fold_a}"),
        Some(&tok),
        mp_body(&[Field::File(
            "file",
            "sub/catatan.txt".into(),
            b"v2".to_vec(),
        )]),
    )
    .await;
    assert_eq!(st, StatusCode::CONFLICT, "{v}");
    assert_eq!(v["error"], "File already exists");
    assert_eq!(
        v["conflict"]["name"], "sub/catatan.txt",
        "nama mentah, bukan leaf"
    );

    // 5. Field form folderId menang atas query; form "null" → fallback query.
    let (st, v) = post_mp(
        &app,
        &format!("/api/files/upload?folderId={fold_a}"),
        Some(&tok),
        mp_body(&[
            Field::Text("folderId", fold_b.clone()),
            Field::File("file", "lain.txt".into(), b"di-b".to_vec()),
        ]),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["file"]["folderId"], fold_b, "form menang");
    let (st, v) = post_mp(
        &app,
        &format!("/api/files/upload?folderId={fold_a}"),
        Some(&tok),
        mp_body(&[
            Field::Text("folderId", "null".into()),
            Field::File("file", "kembali.txt".into(), b"di-a".to_vec()),
        ]),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(
        v["data"]["file"]["folderId"], fold_a,
        "\"null\" form diabaikan"
    );

    // 6. Overwrite via mode form: versioned, versi lama tersimpan, disk baru.
    let (st, v) = post_mp(
        &app,
        "/api/files/upload",
        Some(&tok),
        mp_body(&[
            Field::Text("folderId", fold_a.clone()),
            Field::Text("mode", "overwrite".into()),
            Field::File("file", "sub/catatan.txt".into(), b"v2-isi-baru".to_vec()),
        ]),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["versioned"], true);
    let nvers: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM FileVersion WHERE fileId = ?")
        .bind(&file_id)
        .fetch_one(&fx.pool())
        .await
        .unwrap();
    assert_eq!(nvers, 1);
    assert_eq!(
        raw_text(&app, &format!("/api/files/{file_id}/raw"), &tok).await,
        "v2-isi-baru"
    );

    // 7. Proyeksi kuota overwrite: used(100) − lama(11) + baru.
    //    baru 50 → 139 > limit 100 → 400; baru 1 → 90 ≤ 100 → 200.
    sqlx::query("UPDATE User SET storageUsed = 100, storageLimit = 100 WHERE id = 'ue1'")
        .execute(&fx.pool())
        .await
        .unwrap();
    let (st, v) = post_mp(
        &app,
        &format!("/api/files/upload?folderId={fold_a}&mode=overwrite"),
        Some(&tok),
        mp_body(&[Field::File("file", "catatan.txt".into(), vec![b'x'; 50])]),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"], "Storage limit exceeded");
    let (st, v) = post_mp(
        &app,
        &format!("/api/files/upload?folderId={fold_a}&mode=overwrite"),
        Some(&tok),
        mp_body(&[Field::File("file", "catatan.txt".into(), b"z".to_vec())]),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "overwrite kecil lolos proyeksi: {v}");
    assert_eq!(v["data"]["versioned"], true);
    // Kembalikan kuota longgar untuk kasus berikut.
    sqlx::query("UPDATE User SET storageUsed = 0, storageLimit = 5368709120 WHERE id = 'ue1'")
        .execute(&fx.pool())
        .await
        .unwrap();

    // 8. Quirk token-only: izin folder lolos via token edit, lalu cek
    //    kuota sesi kedua gagal → 404 "User not found", tak ada baris baru.
    let now = ravaa_server::db::prisma_now();
    sqlx::query("INSERT INTO Share (id, shareableType, shareableId, sharedById, visibility, permission, shareToken, updatedAt) VALUES ('sh-up', 'folder', ?, 'ue1', 'LINK', 'edit', 'tok-up-edit', ?)")
        .bind(&fold_a).bind(&now)
        .execute(&fx.pool())
        .await
        .unwrap();
    let before: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM File WHERE name = 'baru.txt'")
        .fetch_one(&fx.pool())
        .await
        .unwrap();
    let (st, v) = post_mp(
        &app,
        &format!("/api/files/upload?token=tok-up-edit&folderId={fold_a}"),
        None,
        mp_body(&[Field::File("file", "baru.txt".into(), b"token".to_vec())]),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND, "{v}");
    assert_eq!(v["error"], "User not found");
    let after: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM File WHERE name = 'baru.txt'")
        .fetch_one(&fx.pool())
        .await
        .unwrap();
    assert_eq!(before, after, "tak ada file tercipta pada jalur 404 ini");

    // 9. Tanpa sesi & tanpa token → 401 dari resolve_actor.
    let (st, v) = post_mp(
        &app,
        "/api/files/upload",
        None,
        mp_body(&[Field::File("file", "anon.txt".into(), b"x".to_vec())]),
    )
    .await;
    assert_eq!(st, StatusCode::UNAUTHORIZED, "{v}");
    assert_eq!(v["error"], "Unauthorized");

    // 10. Mode keep-both: nama digandakan " (1)", " (2)" — bukan versi.
    for expect in ["dup.txt", "dup (1).txt", "dup (2).txt"] {
        let uri = if expect == "dup.txt" {
            format!("/api/files/upload?folderId={fold_b}")
        } else {
            format!("/api/files/upload?folderId={fold_b}&mode=keep-both")
        };
        let (st, v) = post_mp(
            &app,
            &uri,
            Some(&tok),
            mp_body(&[Field::File("file", "dup.txt".into(), b"duplikat".to_vec())]),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{v}");
        assert_eq!(v["data"]["file"]["name"], expect);
        assert_eq!(v["data"]["versioned"], false);
    }

    // 11. Tanpa Content-Type pada field file → mime octet-stream.
    let (st, v) = post_mp(
        &app,
        "/api/files/upload",
        Some(&tok),
        mp_body(&[Field::FileNoType(
            "file",
            "tanpa-tipe.bin".into(),
            b"\x00\x01\x02".to_vec(),
        )]),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["file"]["mimeType"], "application/octet-stream");

    fx.cleanup().await;
}

/// Field `dirs` (JSON array path relatif) membuat direktori kosong
/// yang ikut dalam batch upload-folder, di samping folder dari path file.
#[tokio::test]
async fn upload_folder_dirs_creates_empty_folders() {
    let fx = TestFixture::new("uploaddir").await.unwrap();
    fx.seed_user(
        "ud1",
        "upload-dirs@ravaa.local",
        "secret123",
        "user",
        5_368_709_120,
    )
    .await
    .unwrap();
    let app = fx.app();
    let tok = fx
        .login(&app, "upload-dirs@ravaa.local", "secret123")
        .await
        .unwrap();

    let dirs = json!(["Pohon/Kosong", "Pohon/Sub Kosong"]).to_string();
    let (st, v) = post_mp(
        &app,
        "/api/files/upload-folder",
        Some(&tok),
        mp_body(&[
            Field::File("files", "a.txt".into(), b"isi".to_vec()),
            Field::Text("paths", "Pohon/a.txt".into()),
            Field::Text("dirs", dirs),
        ]),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");

    let (st, v) = send_json(
        &app,
        "GET",
        "/api/files?folderId=root",
        Some(&tok),
        json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let pohon_id = v["data"]["folders"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["name"] == "Pohon")
        .expect("folder Pohon ada")["id"]
        .as_str()
        .unwrap()
        .to_string();

    let (st, v) = send_json(
        &app,
        "GET",
        &format!("/api/files?folderId={pohon_id}"),
        Some(&tok),
        json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let folder_names: Vec<&str> = v["data"]["folders"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["name"].as_str().unwrap())
        .collect();
    assert!(
        folder_names.contains(&"Kosong"),
        "folder kosong dibuat: {v}"
    );
    assert!(
        folder_names.contains(&"Sub Kosong"),
        "folder berspasi dibuat: {v}"
    );
    let file_names: Vec<&str> = v["data"]["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["name"].as_str().unwrap())
        .collect();
    assert!(file_names.contains(&"a.txt"), "file ikut ter-upload: {v}");

    fx.cleanup().await;
}
