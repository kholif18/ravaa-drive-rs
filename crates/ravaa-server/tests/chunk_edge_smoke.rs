#![cfg(not(feature = "postgres"))]
//! Coverage lanjutan `files/routes/chunk.rs` — di luar alur bahagia
//! `upload_smoke`/`edge_cases_smoke`:
//! - GET: `fileId` hilang/kosong (400), tanpa auth (401), offset resume
//!   dari `.part` yang ada & yang tak ada (0);
//! - POST: multipart rusak (400), field wajib hilang (400 dengan pesan
//!   persis), semantik truncate (index 0) vs append, index NaN tak pernah
//!   terakhir (`received: null`), `parseInt(x,10)` pada `0x1` → 0 dan
//!   `-1`, finalisasi ke folder via field form, `folderId="null"` → root,
//!   nama dari filename field chunk / fallback `"upload"`, mime fallback
//!   octet-stream, nama baris = leaf mentah;
//! - `.chunks` berupa file biasa → tulis `.part` gagal → 500.

use axum::{
    body::Body,
    http::{header, Request, StatusCode},
};
use ravaa_server::test_support::{read_json, send_json, TestFixture};
use serde_json::json;
use tower::ServiceExt;

const BOUNDARY: &str = "----ravaaChunkBoundary9";

enum Field {
    Text(&'static str, String),
    Chunk {
        filename: Option<String>,
        ctype: Option<String>,
        bytes: Vec<u8>,
    },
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
            Field::Chunk {
                filename,
                ctype,
                bytes,
            } => {
                let fname = filename
                    .as_ref()
                    .map(|n| format!("; filename=\"{n}\""))
                    .unwrap_or_default();
                body.extend_from_slice(
                    format!("Content-Disposition: form-data; name=\"chunk\"{fname}\r\n").as_bytes(),
                );
                if let Some(ct) = ctype {
                    body.extend_from_slice(format!("Content-Type: {ct}\r\n").as_bytes());
                }
                body.extend_from_slice(b"\r\n");
                body.extend_from_slice(bytes);
            }
        }
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{BOUNDARY}--\r\n").as_bytes());
    body
}

async fn post_chunk(
    app: &axum::Router,
    uri: &str,
    cookie: Option<&str>,
    body: Vec<u8>,
) -> (StatusCode, serde_json::Value) {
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

/// Satu POST chunk standar; field tambahan ekstra disisipkan sebelum chunk.
fn chunk_fields(
    file_id: &str,
    index: &str,
    total: &str,
    bytes: &[u8],
    extra: Vec<Field>,
) -> Vec<Field> {
    let mut fields = vec![
        Field::Text("fileId", file_id.to_string()),
        Field::Text("chunkIndex", index.to_string()),
        Field::Text("totalChunks", total.to_string()),
    ];
    fields.extend(extra);
    fields.push(Field::Chunk {
        filename: Some("part.bin".into()),
        ctype: Some("application/octet-stream".into()),
        bytes: bytes.to_vec(),
    });
    fields
}

#[tokio::test]
async fn chunk_get_post_edges() {
    let fx = TestFixture::new("chunkedge").await.unwrap();
    fx.seed_user(
        "ch1",
        "chunk-owner@ravaa.local",
        "secret123",
        "user",
        5_368_709_120,
    )
    .await
    .unwrap();
    let app = fx.app();
    let t1 = fx
        .login(&app, "chunk-owner@ravaa.local", "secret123")
        .await
        .unwrap();

    let (st, v) = send_json(
        &app,
        "POST",
        "/api/folders",
        Some(&t1),
        json!({"name": "CH-F"}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let fold = v["data"]["folder"]["id"].as_str().unwrap().to_string();

    // ── GET: validasi + auth + offset ──────────────────────────────────
    let (st, v) = send_json(&app, "GET", "/api/files/chunk", Some(&t1), json!({})).await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"], "fileId required");
    let (st, _) = send_json(
        &app,
        "GET",
        "/api/files/chunk?fileId=",
        Some(&t1),
        json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    let (st, v) = send_json(
        &app,
        "GET",
        "/api/files/chunk?fileId=apapun",
        None,
        json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::UNAUTHORIZED, "{v}");
    let (st, v) = send_json(
        &app,
        "GET",
        "/api/files/chunk?fileId=seq-a",
        Some(&t1),
        json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["offset"], 0, "belum ada .part");

    // ── POST: multipart rusak + field wajib ────────────────────────────
    let (st, v) = post_chunk(&app, "/api/files/chunk", Some(&t1), b"sampah".to_vec()).await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    assert!(
        v["error"].as_str().unwrap().starts_with("multipart:"),
        "{v}"
    );

    let missing_cases: Vec<Vec<Field>> = vec![
        // tanpa field chunk
        vec![
            Field::Text("fileId", "no1".into()),
            Field::Text("chunkIndex", "0".into()),
            Field::Text("totalChunks", "1".into()),
        ],
        // tanpa chunkIndex
        vec![
            Field::Text("fileId", "no2".into()),
            Field::Text("totalChunks", "1".into()),
            Field::Chunk {
                filename: None,
                ctype: None,
                bytes: b"x".to_vec(),
            },
        ],
        // fileId kosong
        vec![
            Field::Text("fileId", "".into()),
            Field::Text("chunkIndex", "0".into()),
            Field::Text("totalChunks", "1".into()),
            Field::Chunk {
                filename: None,
                ctype: None,
                bytes: b"x".to_vec(),
            },
        ],
    ];
    for fields in missing_cases {
        let (st, v) = post_chunk(&app, "/api/files/chunk", Some(&t1), mp_body(&fields)).await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
        assert_eq!(v["error"], "Missing chunk/fileId/chunkIndex/totalChunks");
    }

    // ── Sekuens A: append berurutan + finalisasi ───────────────────────
    let (st, v) = post_chunk(
        &app,
        "/api/files/chunk",
        Some(&t1),
        mp_body(&chunk_fields(
            "seq-a",
            "0",
            "3",
            b"ABCD",
            vec![Field::Text("fileName", "a.bin".into())],
        )),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["offset"], 4);
    assert_eq!(v["data"]["received"], 0);
    let (_, v) = send_json(
        &app,
        "GET",
        "/api/files/chunk?fileId=seq-a",
        Some(&t1),
        json!({}),
    )
    .await;
    assert_eq!(v["data"]["offset"], 4, "offset resume dari .part");
    let (_, v) = post_chunk(
        &app,
        "/api/files/chunk",
        Some(&t1),
        mp_body(&chunk_fields(
            "seq-a",
            "1",
            "3",
            b"EF",
            vec![Field::Text("fileName", "a.bin".into())],
        )),
    )
    .await;
    assert_eq!(v["data"]["offset"], 6, "append");
    assert_eq!(v["data"]["received"], 1);
    let (st, v) = post_chunk(
        &app,
        "/api/files/chunk",
        Some(&t1),
        mp_body(&chunk_fields(
            "seq-a",
            "2",
            "3",
            b"GH",
            vec![Field::Text("fileName", "a.bin".into())],
        )),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["file"]["name"], "a.bin");
    assert_eq!(v["data"]["file"]["fileSize"], "8");
    assert!(v["data"]["file"]["folderId"].is_null());
    let rel = v["data"]["file"]["filePath"].as_str().unwrap().to_string();
    assert_eq!(
        std::fs::read(fx.upload_dir().join(&rel)).unwrap(),
        b"ABCDEFGH"
    );
    let (_, v) = send_json(
        &app,
        "GET",
        "/api/files/chunk?fileId=seq-a",
        Some(&t1),
        json!({}),
    )
    .await;
    assert_eq!(v["data"]["offset"], 0, ".part sudah dipindah final");

    // ── Sekuens B: index 1 dulu (create), lalu 0 me-truncate ───────────
    let (_, v) = post_chunk(
        &app,
        "/api/files/chunk",
        Some(&t1),
        mp_body(&chunk_fields(
            "seq-b",
            "1",
            "3",
            b"XYZ",
            vec![Field::Text("fileName", "b.bin".into())],
        )),
    )
    .await;
    assert_eq!(v["data"]["offset"], 3, "belum ada .part → tulis baru");
    let (_, v) = post_chunk(
        &app,
        "/api/files/chunk",
        Some(&t1),
        mp_body(&chunk_fields(
            "seq-b",
            "0",
            "3",
            b"AB",
            vec![Field::Text("fileName", "b.bin".into())],
        )),
    )
    .await;
    assert_eq!(v["data"]["offset"], 2, "index 0 memotong");
    let _ = post_chunk(
        &app,
        "/api/files/chunk",
        Some(&t1),
        mp_body(&chunk_fields(
            "seq-b",
            "1",
            "3",
            b"CD",
            vec![Field::Text("fileName", "b.bin".into())],
        )),
    )
    .await;
    let (st, v) = post_chunk(
        &app,
        "/api/files/chunk",
        Some(&t1),
        mp_body(&chunk_fields(
            "seq-b",
            "2",
            "3",
            b"E",
            vec![Field::Text("fileName", "b.bin".into())],
        )),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let rel = v["data"]["file"]["filePath"].as_str().unwrap().to_string();
    assert_eq!(std::fs::read(fx.upload_dir().join(&rel)).unwrap(), b"ABCDE");

    // ── Index NaN: tak pernah terakhir, received null ──────────────────
    let (st, v) = post_chunk(
        &app,
        "/api/files/chunk",
        Some(&t1),
        mp_body(&chunk_fields("seq-c", "abc", "3", b"QQ", vec![])),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert!(v["data"]["received"].is_null(), "received NaN → null: {v}");
    assert_eq!(v["data"]["offset"], 2);

    // ── parseInt radix-10: "0x1" dibaca 0 (truncate), "-1" negatif ─────
    let _ = post_chunk(
        &app,
        "/api/files/chunk",
        Some(&t1),
        mp_body(&chunk_fields("seq-d", "0", "2", b"AAAA", vec![])),
    )
    .await;
    let (_, v) = post_chunk(
        &app,
        "/api/files/chunk",
        Some(&t1),
        mp_body(&chunk_fields("seq-d", "0x1", "2", b"B", vec![])),
    )
    .await;
    assert_eq!(v["data"]["received"], 0, "\"0x1\" → head digit \"0\"");
    assert_eq!(v["data"]["offset"], 1, "truncate oleh index 0 hasil parse");
    let (_, v) = post_chunk(
        &app,
        "/api/files/chunk",
        Some(&t1),
        mp_body(&chunk_fields("seq-e", "-1", "3", b"N", vec![])),
    )
    .await;
    assert_eq!(v["data"]["received"], -1);
    assert_eq!(v["data"]["offset"], 1);

    // ── Finalisasi ke folder (form) & "null" → root ────────────────────
    let (st, v) = post_chunk(
        &app,
        "/api/files/chunk",
        Some(&t1),
        mp_body(&chunk_fields(
            "seq-f",
            "0",
            "1",
            b"FOLD",
            vec![
                Field::Text("fileName", "infolder.txt".into()),
                Field::Text("folderId", fold.clone()),
            ],
        )),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["file"]["folderId"], fold);
    let rel = v["data"]["file"]["filePath"].as_str().unwrap().to_string();
    assert!(
        std::fs::read(fx.upload_dir().join(&rel)).is_ok(),
        "byte final ada di disk: {rel}"
    );

    let (st, v) = post_chunk(
        &app,
        "/api/files/chunk",
        Some(&t1),
        mp_body(&chunk_fields(
            "seq-g",
            "0",
            "1",
            b"ROOT",
            vec![
                Field::Text("fileName", "rooted.txt".into()),
                Field::Text("folderId", "null".into()),
            ],
        )),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert!(
        v["data"]["file"]["folderId"].is_null(),
        "\"null\" difilter ke root"
    );

    // ── Fallback nama: filename field chunk; lalu literal "upload" ─────
    let (st, v) = post_chunk(
        &app,
        "/api/files/chunk",
        Some(&t1),
        mp_body(&[
            Field::Text("fileId", "seq-h".into()),
            Field::Text("chunkIndex", "0".into()),
            Field::Text("totalChunks", "1".into()),
            Field::Chunk {
                filename: Some("fromfield.bin".into()),
                ctype: Some("text/plain".into()),
                bytes: b"H".to_vec(),
            },
        ]),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["file"]["name"], "fromfield.bin");
    assert_eq!(v["data"]["file"]["mimeType"], "text/plain");

    let (st, v) = post_chunk(
        &app,
        "/api/files/chunk",
        Some(&t1),
        mp_body(&[
            Field::Text("fileId", "seq-i".into()),
            Field::Text("chunkIndex", "0".into()),
            Field::Text("totalChunks", "1".into()),
            Field::Chunk {
                filename: None,
                ctype: None,
                bytes: b"I".to_vec(),
            },
        ]),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["file"]["name"], "upload", "fallback nama literal");
    assert_eq!(
        v["data"]["file"]["mimeType"], "application/octet-stream",
        "fallback mime"
    );

    // ── Nama baris = leaf mentah dari fileName berpath ─────────────────
    let (st, v) = post_chunk(
        &app,
        "/api/files/chunk",
        Some(&t1),
        mp_body(&chunk_fields(
            "seq-k",
            "0",
            "1",
            b"K",
            vec![Field::Text("fileName", "sub/dir/leafname.txt".into())],
        )),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["file"]["name"], "leafname.txt");

    fx.cleanup().await;
}

#[tokio::test]
async fn chunk_dir_as_file_fails_500() {
    let fx = TestFixture::new("chunkfile").await.unwrap();
    fx.seed_user(
        "ch9",
        "chunk9@ravaa.local",
        "secret123",
        "user",
        5_368_709_120,
    )
    .await
    .unwrap();
    let app = fx.app();
    let t1 = fx
        .login(&app, "chunk9@ravaa.local", "secret123")
        .await
        .unwrap();

    // .chunks adalah FILE biasa → buka <fileId>.part di dalamnya gagal.
    std::fs::write(fx.upload_dir().join(".chunks"), b"bukan-direktori").unwrap();
    let (st, v) = post_chunk(
        &app,
        "/api/files/chunk",
        Some(&t1),
        mp_body(&chunk_fields("seq-z", "0", "1", b"Z", vec![])),
    )
    .await;
    assert_eq!(st, StatusCode::INTERNAL_SERVER_ERROR, "{v}");
    assert_eq!(v["success"], false);

    fx.cleanup().await;
}

/// Protokol baru: chunk ditulis di offset byte (fileSize+chunkOffset)
/// sehingga boleh tiba tidak berurutan; finalisasi saat ukuran
/// .part mencapai fileSize (chunk terakhir dikirim paling akhir —
/// kontrak frontend). Isi akhir harus identik byte-per-byte.
#[tokio::test]
async fn chunk_parallel_offset_out_of_order() {
    let fx = TestFixture::new("chunkpar").await.unwrap();
    fx.seed_user("chp", "par@ravaa.local", "secret123", "user", 5_368_709_120)
        .await
        .unwrap();
    let app = fx.app();
    let t1 = fx
        .login(&app, "par@ravaa.local", "secret123")
        .await
        .unwrap();

    // 11 MiB berpola → 6 chunk @2MiB (terakhir 1MiB).
    let content: Vec<u8> = (0..11 * 1024 * 1024).map(|i| (i % 251) as u8).collect();
    let total = 6usize;
    // Chunk tengah dikirim tidak berurutan (2,0,4,1,3) — persis
    // ketidakteraturan yang ditoleransi protokol offset.
    for idx in [2usize, 0, 4, 1, 3] {
        let start = idx * 2 * 1024 * 1024;
        let end = ((idx + 1) * 2 * 1024 * 1024).min(content.len());
        let (st, v) = post_chunk(
            &app,
            "/api/files/chunk",
            Some(&t1),
            mp_body(&chunk_fields(
                "par-a",
                &idx.to_string(),
                &total.to_string(),
                &content[start..end],
                vec![
                    Field::Text("fileName", "par.bin".into()),
                    Field::Text("fileSize", content.len().to_string()),
                    Field::Text("chunkOffset", start.to_string()),
                ],
            )),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{v}");
        assert!(
            v["data"].get("file").is_none(),
            "belum final sebelum chunk terakhir: {v}"
        );
    }
    // Chunk terakhir paling akhir (kontrak frontend paralel).
    let last = total - 1;
    let start = last * 2 * 1024 * 1024;
    let (st, v) = post_chunk(
        &app,
        "/api/files/chunk",
        Some(&t1),
        mp_body(&chunk_fields(
            "par-a",
            &last.to_string(),
            &total.to_string(),
            &content[start..],
            vec![
                Field::Text("fileName", "par.bin".into()),
                Field::Text("fileSize", content.len().to_string()),
                Field::Text("chunkOffset", start.to_string()),
            ],
        )),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["file"]["name"], "par.bin");
    assert_eq!(v["data"]["file"]["fileSize"], content.len().to_string());
    let rel = v["data"]["file"]["filePath"].as_str().unwrap().to_string();
    assert_eq!(
        std::fs::read(fx.upload_dir().join(&rel)).unwrap(),
        content,
        "isi final identik byte-per-byte"
    );

    fx.cleanup().await;
}
