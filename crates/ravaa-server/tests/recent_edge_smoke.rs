#![cfg(not(feature = "postgres"))]
//! Coverage `files/routes/recent.rs` — parsing `limit` ala JS `Number()`
//! (bukan `parseInt`): hex `0x`, biner `0b`, oktal `0o` (valid, kosong,
//! dan sisa alfanumerik → NaN → 50), tanda `+/-` sebelum radix,
//! `Infinity`/`-Infinity`, eksponen, pecahan terpotong, spasi, string
//! kosong — plus urutan `updatedAt` DESC dan isolasi pemilik/trashed.

use axum::http::StatusCode;
use ravaa_server::test_support::{send_json, TestFixture};
use serde_json::json;

async fn seed_file(fx: &TestFixture, id: &str, owner: &str, updated: &str, trashed: bool) {
    sqlx::query(
        "INSERT INTO File (id, name, folderId, ownerId, filePath, storageLocation, mimeType, fileSize, isStarred, isTrashed, createdAt, updatedAt) \
         VALUES (?, ?, NULL, ?, 'x.bin', NULL, 'application/octet-stream', 1, 0, ?, ?, ?)",
    )
    .bind(id)
    .bind(format!("{id}.txt"))
    .bind(owner)
    .bind(trashed)
    .bind(updated)
    .bind(updated)
    .execute(&fx.pool())
    .await
    .expect("seed file");
}

#[tokio::test]
async fn recent_js_number_limit_parsing() {
    let fx = TestFixture::new("recent").await.unwrap();
    fx.seed_user(
        "rc1",
        "recent-owner@ravaa.local",
        "secret123",
        "user",
        5_368_709_120,
    )
    .await
    .unwrap();
    fx.seed_user(
        "rc2",
        "recent-other@ravaa.local",
        "secret123",
        "user",
        5_368_709_120,
    )
    .await
    .unwrap();
    let app = fx.app();
    let t1 = fx
        .login(&app, "recent-owner@ravaa.local", "secret123")
        .await
        .unwrap();

    // f1..f4 milik rc1 (updatedAt naik), f5 trashed (paling baru — harus
    // tersembunyi), milik rc2 satu file paling baru (tak boleh bocor).
    for (id, day) in [("rc-f1", 1), ("rc-f2", 2), ("rc-f3", 3), ("rc-f4", 4)] {
        seed_file(
            &fx,
            id,
            "rc1",
            &format!("2026-01-0{day}T10:00:00.000+00:00"),
            false,
        )
        .await;
    }
    seed_file(&fx, "rc-f5", "rc1", "2026-01-05T10:00:00.000+00:00", true).await;
    seed_file(
        &fx,
        "rc-other",
        "rc2",
        "2026-01-06T10:00:00.000+00:00",
        false,
    )
    .await;

    let all = ["rc-f4", "rc-f3", "rc-f2", "rc-f1"];
    let ids_of = |v: &serde_json::Value| -> Vec<String> {
        v["data"]["files"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["id"].as_str().unwrap().to_string())
            .collect()
    };

    // Tanpa limit → default 50, urut updatedAt DESC, hanya milik sesi.
    let (st, v) = send_json(&app, "GET", "/api/files/recent", Some(&t1), json!({})).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(ids_of(&v), all, "desc + isolasi owner/trash");

    // (param URL, jumlah hasil) — semua dibaca dari id awal di urutan desc.
    let cases: &[(&str, usize)] = &[
        ("2", 2),
        ("0x2", 2),
        ("%2B0x2", 2), // "+0x2" (plus di-encode; '+' mentah = spasi)
        ("-0x2", 1),   // -2 → clamp(1) = 1
        ("0b10", 2),
        ("0o10", 4),     // 8 → semua
        ("0x", 4),       // NaN → 50
        ("0x2g", 4),     // sisa alfanumerik → NaN → 50
        ("0b", 4),       // NaN 50
        ("0b12", 4),     // digit biner "1" + sisa '2' alnum → NaN 50
        ("0o", 4),       // NaN 50
        ("0o18", 4),     // oktal "1" + sisa '8' alnum → NaN 50
        ("Infinity", 4), // clamp 200
        ("-Infinity", 1),
        ("1e2", 4), // 100
        ("2.9", 2), // pecahan terpotong engine
        ("%20%203%20", 3),
        ("", 4), // Number("")=0 → falsy → 50
        ("0", 4),
        ("abc", 4), // NaN → 50
        ("-5", 1),  // clamp minimum 1
        ("999", 4), // clamp maksimum 200, data hanya 4
        (".5", 1),  // 0.5 → clamp 1
    ];
    for (param, expect_len) in cases {
        let uri = format!("/api/files/recent?limit={param}");
        let (st, v) = send_json(&app, "GET", &uri, Some(&t1), json!({})).await;
        assert_eq!(st, StatusCode::OK, "limit={param}: {v}");
        assert_eq!(ids_of(&v), all[..*expect_len].to_vec(), "limit={param}");
    }

    fx.cleanup().await;
}
