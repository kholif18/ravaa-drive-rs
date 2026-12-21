#![cfg(not(feature = "postgres"))]
//! Coverage lanjutan `admin/tokens.rs` — cabang di luar `admin_smoke`:
//! body JSON rusak (500), `userId` truthy non-string (500), koersi
//! `String(name)` (angka/array) + potong UTF-16 100, `scopes`
//! (default / angka / array join / string kosong falsy), `expiresAt`
//! (epoch number, float, tanggal-saja, ISO datetime, invalid → 500,
//! object/bool → 500, angka 0 falsy → null), list dengan
//! lastUsedAt/expiresAt/revokedAt terkonversi + tanpa `tokenHash`,
//! revoke (termasuk revoke ulang tetap 200).

use axum::{
    body::Body,
    http::{header, Request, StatusCode},
};
use ravaa_server::test_support::{read_json, send_json, TestFixture};
use serde_json::json;
use tower::ServiceExt;

async fn send_raw(
    app: &axum::Router,
    method: &str,
    uri: &str,
    cookie: &str,
    raw: &[u8],
) -> (StatusCode, serde_json::Value) {
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method(method)
                .uri(uri)
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::COOKIE, format!("token={cookie}"))
                .body(Body::from(raw.to_vec()))
                .unwrap(),
        )
        .await
        .unwrap();
    let st = res.status();
    (st, read_json(res).await)
}

#[tokio::test]
async fn admin_tokens_coercion_and_expiry_edges() {
    let fx = TestFixture::new("tokedge").await.unwrap();
    fx.seed_user(
        "at-adm",
        "tok-admin@ravaa.local",
        "secret123",
        "admin",
        5_368_709_120,
    )
    .await
    .unwrap();
    fx.seed_user(
        "at-u1",
        "tok-user@ravaa.local",
        "secret123",
        "user",
        5_368_709_120,
    )
    .await
    .unwrap();
    let app = fx.app();
    let tadm = fx
        .login(&app, "tok-admin@ravaa.local", "secret123")
        .await
        .unwrap();

    let create = |body: serde_json::Value| {
        let app = app.clone();
        let t = tadm.clone();
        async move { send_json(&app, "POST", "/api/admin/tokens", Some(&t), body).await }
    };

    // Body JSON rusak → 500 (bukan 400).
    let (st, v) = send_raw(&app, "POST", "/api/admin/tokens", &tadm, b"{oops").await;
    assert_eq!(st, StatusCode::INTERNAL_SERVER_ERROR, "{v}");
    assert_eq!(v["error"], "Internal server error");

    // userId truthy tapi bukan string → as_str None → 500.
    let (st, v) = create(json!({"name": "x", "userId": 123})).await;
    assert_eq!(st, StatusCode::INTERNAL_SERVER_ERROR, "{v}");

    // Field wajib: kosong/hilang/falsy → 400 pesan persis.
    for body in [
        json!({}),
        json!({"name": "", "userId": "at-u1"}),
        json!({"name": "x", "userId": ""}),
        json!({"name": "x", "userId": null}),
    ] {
        let (st, v) = create(body.clone()).await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "{body}: {v}");
        assert_eq!(v["error"], "name and userId required");
    }
    // User tak ada → 404 (sudah ada di admin_smoke; kunci ulang cepat).
    let (st, v) = create(json!({"name": "x", "userId": "ghost"})).await;
    assert_eq!(st, StatusCode::NOT_FOUND, "{v}");
    assert_eq!(v["error"], "User not found");

    // Koersi name: angka → "123"; array → join koma; panjang → potong 100.
    let (st, v) = create(json!({"name": 123, "userId": "at-u1"})).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["apiToken"]["name"], "123");
    assert!(v["data"]["token"].as_str().unwrap().starts_with("ravaa_"));
    assert_eq!(
        v["data"]["token"].as_str().unwrap().len(),
        49,
        "ravaa_ + 43 char"
    );
    assert_eq!(
        v["data"]["apiToken"]["prefix"].as_str().unwrap(),
        &v["data"]["token"].as_str().unwrap()[..12]
    );
    assert!(
        v["data"]["apiToken"].get("user").is_none(),
        "create tanpa include user"
    );
    assert!(v["data"]["apiToken"].get("tokenHash").is_none());
    let first_id = v["data"]["apiToken"]["id"].as_str().unwrap().to_string();

    let (st, v) = create(json!({"name": ["satu", "dua"], "userId": "at-u1"})).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(
        v["data"]["apiToken"]["name"], "satu,dua",
        "String(array) join koma"
    );

    let long_name = "p".repeat(150);
    let (st, v) = create(json!({"name": long_name, "userId": "at-u1"})).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(
        v["data"]["apiToken"]["name"]
            .as_str()
            .unwrap()
            .chars()
            .count(),
        100,
        "slice(0,100)"
    );

    // Scopes: default, angka, array, string kosong (falsy → default).
    let scopes_of = |v: &serde_json::Value| {
        v["data"]["apiToken"]["scopes"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let (_, v) = create(json!({"name": "s1", "userId": "at-u1"})).await;
    assert_eq!(scopes_of(&v), "drive,notes,tasks,photos");
    let (_, v) = create(json!({"name": "s2", "userId": "at-u1", "scopes": 123})).await;
    assert_eq!(scopes_of(&v), "123");
    let (_, v) =
        create(json!({"name": "s3", "userId": "at-u1", "scopes": ["drive", "notes"]})).await;
    assert_eq!(scopes_of(&v), "drive,notes");
    let (_, v) = create(json!({"name": "s4", "userId": "at-u1", "scopes": ""})).await;
    assert_eq!(
        scopes_of(&v),
        "drive,notes,tasks,photos",
        "kosong falsy → default"
    );

    // expiresAt: epoch number int & float, tanggal saja, ISO datetime.
    let exp_of = |v: &serde_json::Value| v["data"]["apiToken"]["expiresAt"].clone();
    let (st, v) =
        create(json!({"name": "e1", "userId": "at-u1", "expiresAt": 1893456000000i64})).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(exp_of(&v), json!("2030-01-01T00:00:00.000Z"));
    let (_, v) =
        create(json!({"name": "e2", "userId": "at-u1", "expiresAt": 1893456000000.5})).await;
    assert_eq!(
        exp_of(&v),
        json!("2030-01-01T00:00:00.000Z"),
        "float ms terpotong spt new Date"
    );
    let (_, v) = create(json!({"name": "e3", "userId": "at-u1", "expiresAt": "2030-06-15"})).await;
    assert_eq!(
        exp_of(&v),
        json!("2030-06-15T00:00:00.000Z"),
        "tanggal saja = UTC midnight"
    );
    let (_, v) =
        create(json!({"name": "e4", "userId": "at-u1", "expiresAt": "2030-06-15T10:30:00Z"})).await;
    assert_eq!(exp_of(&v), json!("2030-06-15T10:30:00.000Z"));
    // Invalid / object / bool → 500; 0 falsy → null.
    for bad in [json!("bukan-tanggal"), json!({}), json!(true)] {
        let (st, v) = create(json!({"name": "bad", "userId": "at-u1", "expiresAt": bad})).await;
        assert_eq!(st, StatusCode::INTERNAL_SERVER_ERROR, "{v}");
    }
    let (st, v) = create(json!({"name": "e5", "userId": "at-u1", "expiresAt": 0})).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert!(exp_of(&v).is_null(), "0 falsy → tanpa expiry");

    // List: lastUsedAt terisi manual → terkonversi; tokenHash tak pernah ada.
    sqlx::query("UPDATE ApiToken SET lastUsedAt = '2026-01-02T03:04:05.000+00:00' WHERE id = ?")
        .bind(&first_id)
        .execute(&fx.pool())
        .await
        .unwrap();
    let (st, v) = send_json(&app, "GET", "/api/admin/tokens", Some(&tadm), json!({})).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let tokens = v["data"]["tokens"].as_array().unwrap();
    assert!(tokens.len() >= 8, "semua token terdaftar: {}", tokens.len());
    for t in tokens {
        assert!(
            t.get("tokenHash").is_none(),
            "tokenHash tak boleh bocor: {t}"
        );
        assert_eq!(t["user"]["email"], "tok-user@ravaa.local");
    }
    let first = tokens
        .iter()
        .find(|t| t["id"] == first_id)
        .expect("token pertama di list");
    assert_eq!(first["lastUsedAt"], "2026-01-02T03:04:05.000Z");
    assert!(first["expiresAt"].is_null());

    // Revoke: sukses → revokedAt terisi di list; revoke ulang tetap 200.
    let (st, v) = send_json(
        &app,
        "DELETE",
        &format!("/api/admin/tokens/{first_id}"),
        Some(&tadm),
        json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v, json!({"success": true}));
    let (st, v) = send_json(
        &app,
        "DELETE",
        &format!("/api/admin/tokens/{first_id}"),
        Some(&tadm),
        json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "revoke ulang tetap sukses: {v}");
    let (_, v) = send_json(&app, "GET", "/api/admin/tokens", Some(&tadm), json!({})).await;
    let first = v["data"]["tokens"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == first_id)
        .unwrap()
        .clone();
    assert!(
        first["revokedAt"].as_str().unwrap().ends_with('Z'),
        "revokedAt terkonversi: {first}"
    );

    fx.cleanup().await;
}
