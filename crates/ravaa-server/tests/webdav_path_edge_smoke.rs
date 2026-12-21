#![cfg(not(feature = "postgres"))]
//! Coverage `webdav/path.rs` — resolusi path yang belum teruji
//! `webdav_smoke`:
//! - `resolve`: root kosong, folder, file, file-di-tengah-path → NotFound,
//!   segmen hilang, folder/file trashed tak terlihat, isolasi pemilik,
//!   segmen kosong ganda (`//`) diabaikan;
//! - `resolve_parent`: path kosong, leaf di root, parent folder valid,
//!   parent hilang & parent berupa file → `RowNotFound` (→ 409 di HTTP);
//! - `list_children`: urutan folder-lalu-file, field ukuran/mime,
//!   trashed & milik orang lain tersembunyi;
//! - `list_recursive`: kedalaman penuh (path berantai), batas
//!   `max_depth` (1 = hanya anak langsung, 0 = kosong);
//! - HTTP: PROPFIND `Depth: infinity` memuat keturunan dalam, PROPFIND
//!   menembus file di tengah path → 404.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use base64::Engine;
use ravaa_server::state::AppState;
use ravaa_server::test_support::TestFixture;
use ravaa_server::webdav::path::{self, PathTarget};
use std::sync::Arc;
use tower::ServiceExt;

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
    sqlx::query("INSERT INTO File (id, name, folderId, ownerId, filePath, storageLocation, mimeType, fileSize, isStarred, isTrashed, createdAt, updatedAt) VALUES (?, ?, ?, 'wd1', ?, NULL, 'text/plain', 5, 0, ?, ?, ?)")
        .bind(id).bind(name).bind(folder).bind(rel).bind(trashed).bind(&now).bind(&now)
        .execute(&fx.pool()).await.expect("seed file");
}

async fn propfind(app: &axum::Router, uri: &str, depth: &str) -> (StatusCode, String) {
    let cred = base64::engine::general_purpose::STANDARD.encode("wd1@ravaa.local:secret123");
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PROPFIND")
                .uri(uri)
                .header(header::AUTHORIZATION, format!("Basic {cred}"))
                .header("Depth", depth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let st = res.status();
    let bytes = to_bytes(res.into_body(), usize::MAX).await.unwrap();
    (st, String::from_utf8_lossy(&bytes).into_owned())
}

#[tokio::test]
async fn webdav_path_resolution_edges() {
    let fx = TestFixture::new("wdpath").await.unwrap();
    fx.seed_user("wd1", "wd1@ravaa.local", "secret123", "user", 5_368_709_120)
        .await
        .unwrap();
    fx.seed_user("wd2", "wd2@ravaa.local", "secret123", "user", 5_368_709_120)
        .await
        .unwrap();
    let state = AppState::new(Arc::new(fx.config()), fx.pool());
    let app = fx.app();

    seed_folder(&fx, "wd-f1", "Docs", None, "wd1", false).await;
    seed_folder(&fx, "wd-sub", "2024", Some("wd-f1"), "wd1", false).await;
    seed_folder(&fx, "wd-trashf", "SampahF", None, "wd1", true).await;
    seed_folder(&fx, "wd-otherf", "MilikLain", None, "wd2", false).await;

    let up = fx.upload_dir().join("wd1");
    std::fs::create_dir_all(&up).unwrap();
    std::fs::write(up.join("a.txt"), b"AAAAA").unwrap();
    std::fs::write(up.join("root.txt"), b"ROOT!").unwrap();
    std::fs::write(up.join("f1.txt"), b"F1F1F").unwrap();

    seed_file(&fx, "wd-a", "a.txt", Some("wd-sub"), "wd1/a.txt", false).await;
    seed_file(&fx, "wd-root", "root.txt", None, "wd1/root.txt", false).await;
    seed_file(
        &fx,
        "wd-f1file",
        "f1.txt",
        Some("wd-f1"),
        "wd1/f1.txt",
        false,
    )
    .await;
    seed_file(&fx, "wd-tfile", "t.txt", Some("wd-f1"), "wd1/a.txt", true).await;

    // ── resolve ────────────────────────────────────────────────────────
    assert!(matches!(
        path::resolve(&state, "wd1", "").await.unwrap(),
        PathTarget::Root
    ));
    assert!(matches!(
        path::resolve(&state, "wd1", "/").await.unwrap(),
        PathTarget::Root
    ));
    match path::resolve(&state, "wd1", "Docs").await.unwrap() {
        PathTarget::Folder { id, name } => {
            assert_eq!((id.as_str(), name.as_str()), ("wd-f1", "Docs"))
        }
        _ => panic!("Docs harus Folder"),
    }
    match path::resolve(&state, "wd1", "Docs/2024/a.txt")
        .await
        .unwrap()
    {
        PathTarget::File {
            id,
            mime_type,
            file_size,
            file_path,
            ..
        } => {
            assert_eq!(id, "wd-a");
            assert_eq!(mime_type, "text/plain");
            assert_eq!(file_size, 5);
            assert_eq!(file_path, "wd1/a.txt");
        }
        _ => panic!("a.txt harus File"),
    }
    assert!(
        matches!(
            path::resolve(&state, "wd1", "Docs/2024/a.txt/child")
                .await
                .unwrap(),
            PathTarget::NotFound
        ),
        "file di tengah path"
    );
    assert!(matches!(
        path::resolve(&state, "wd1", "Docs/f1.txt/child")
            .await
            .unwrap(),
        PathTarget::NotFound
    ));
    assert!(matches!(
        path::resolve(&state, "wd1", "Docs/missing.txt")
            .await
            .unwrap(),
        PathTarget::NotFound
    ));
    assert!(matches!(
        path::resolve(&state, "wd1", "missing").await.unwrap(),
        PathTarget::NotFound
    ));
    assert!(
        matches!(
            path::resolve(&state, "wd1", "SampahF").await.unwrap(),
            PathTarget::NotFound
        ),
        "folder trashed tak terlihat"
    );
    assert!(
        matches!(
            path::resolve(&state, "wd1", "Docs/t.txt").await.unwrap(),
            PathTarget::NotFound
        ),
        "file trashed tak terlihat"
    );
    assert!(
        matches!(
            path::resolve(&state, "wd2", "Docs").await.unwrap(),
            PathTarget::NotFound
        ),
        "isolasi pemilik"
    );
    assert!(
        matches!(
            path::resolve(&state, "wd1", "Docs//2024//a.txt")
                .await
                .unwrap(),
            PathTarget::File { .. }
        ),
        "segmen kosong diabaikan"
    );

    // ── resolve_parent ─────────────────────────────────────────────────
    assert_eq!(
        path::resolve_parent(&state, "wd1", "").await.unwrap(),
        (None, String::new())
    );
    assert_eq!(
        path::resolve_parent(&state, "wd1", "leaf.txt")
            .await
            .unwrap(),
        (None, "leaf.txt".into())
    );
    assert_eq!(
        path::resolve_parent(&state, "wd1", "Docs/leaf.txt")
            .await
            .unwrap(),
        (Some("wd-f1".into()), "leaf.txt".into())
    );
    assert_eq!(
        path::resolve_parent(&state, "wd1", "Docs/2024/leaf.txt")
            .await
            .unwrap(),
        (Some("wd-sub".into()), "leaf.txt".into())
    );
    let e = path::resolve_parent(&state, "wd1", "missing/leaf.txt")
        .await
        .unwrap_err();
    assert!(
        matches!(e, sqlx::Error::RowNotFound),
        "parent hilang → RowNotFound: {e:?}"
    );
    let e = path::resolve_parent(&state, "wd1", "Docs/f1.txt/leaf.txt")
        .await
        .unwrap_err();
    assert!(
        matches!(e, sqlx::Error::RowNotFound),
        "parent berupa file → RowNotFound"
    );

    // ── list_children ──────────────────────────────────────────────────
    let kids = path::list_children(&state, "wd1", None).await.unwrap();
    let names: Vec<&str> = kids.iter().map(|k| k.name.as_str()).collect();
    assert!(
        names.contains(&"Docs") && names.contains(&"root.txt"),
        "{names:?}"
    );
    assert!(!names.contains(&"SampahF"), "trashed tersembunyi");
    assert!(
        !names.contains(&"MilikLain"),
        "milik orang lain tersembunyi"
    );
    let docs = kids.iter().find(|k| k.name == "Docs").unwrap();
    assert!(docs.is_folder && docs.file_size.is_none() && docs.mime_type.is_none());
    let root_file = kids.iter().find(|k| k.name == "root.txt").unwrap();
    assert!(
        !root_file.is_folder
            && root_file.file_size == Some(5)
            && root_file.mime_type.as_deref() == Some("text/plain")
    );
    // Folder dulu, baru file.
    assert!(
        kids.iter().position(|k| k.is_folder).unwrap()
            < kids.iter().position(|k| !k.is_folder).unwrap()
    );
    let kids2 = path::list_children(&state, "wd2", None).await.unwrap();
    assert!(kids2.iter().any(|k| k.name == "MilikLain") && !kids2.iter().any(|k| k.name == "Docs"));

    // ── list_recursive ─────────────────────────────────────────────────
    let all = path::list_recursive(&state, "wd1", None, "", 0, 10)
        .await
        .unwrap();
    let paths: Vec<&str> = all.iter().map(|(p, _)| p.as_str()).collect();
    for expect in [
        "Docs",
        "Docs/2024",
        "Docs/2024/a.txt",
        "Docs/f1.txt",
        "root.txt",
    ] {
        assert!(paths.contains(&expect), "{expect} ada di {paths:?}");
    }
    let shallow = path::list_recursive(&state, "wd1", None, "", 0, 1)
        .await
        .unwrap();
    let spaths: Vec<&str> = shallow.iter().map(|(p, _)| p.as_str()).collect();
    assert!(
        spaths.contains(&"Docs") && spaths.contains(&"root.txt"),
        "anak langsung ada: {spaths:?}"
    );
    assert!(
        !spaths.iter().any(|p| p.contains("2024")),
        "max_depth=1 tanpa cucu: {spaths:?}"
    );
    assert!(
        path::list_recursive(&state, "wd1", None, "", 0, 0)
            .await
            .unwrap()
            .is_empty(),
        "max_depth=0 kosong"
    );

    // ── HTTP PROPFIND ──────────────────────────────────────────────────
    let (st, body) = propfind(&app, "/webdav/", "infinity").await;
    assert_eq!(st, StatusCode::MULTI_STATUS, "{body}");
    assert!(
        body.contains("Docs/2024/a.txt"),
        "infinity memuat cucu: {body}"
    );
    assert!(body.contains("Docs/f1.txt"), "{body}");
    let (st, _) = propfind(&app, "/webdav/Docs/2024/a.txt/child", "0").await;
    assert_eq!(st, StatusCode::NOT_FOUND, "menembus file → 404");
    let (st, body) = propfind(&app, "/webdav/Docs", "1").await;
    assert_eq!(st, StatusCode::MULTI_STATUS, "{body}");
    assert!(body.contains("2024"), "{body}");

    fx.cleanup().await;
}
