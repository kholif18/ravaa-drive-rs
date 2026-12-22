#![cfg(not(feature = "postgres"))]
//! Integration test subcommand `create-admin`/`create-user` — bootstrap
//! akun pertama tanpa endpoint register:
//! - binary membuat DB + migrasi, user admin & user biasa ter-seed
//!   dengan role benar, password bcrypt terverifikasi;
//! - menjalankan ulang pada email yang sama memperbarui password
//!   (reset darurat) tanpa menggandakan baris;
//! - argumen kurang → exit non-zero;
//! - login lewat API dengan kredensial hasil subcommand berhasil.

use std::path::PathBuf;
use std::process::Command;

use axum::{
    body::Body,
    http::{header, Request, StatusCode},
};
use ravaa_server::{build_app, config::Config, db, state::AppState};
use sqlx::Row;
use std::sync::Arc;
use tower::ServiceExt;

fn run_bin(db_path: &std::path::Path, args: &[&str]) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_ravaa-drive"))
        .args(args)
        .env("DATABASE_URL", format!("file:{}", db_path.display()))
        .env("JWT_SECRET", "test-secret-test-secret-test-secret")
        .env("UPLOAD_DIR", "/tmp/ravaa-create-user-uploads")
        .output()
        .expect("jalankan binary");
    (
        out.status.success(),
        format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ),
    )
}

#[tokio::test]
async fn create_admin_and_user_subcommands() {
    let db_path: PathBuf =
        std::env::temp_dir().join(format!("ravaa-create-user-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&db_path);

    // Argumen kurang → gagal.
    let (ok, _) = run_bin(&db_path, &["create-admin", "hanya@email.local"]);
    assert!(!ok, "tanpa password harus gagal");

    // Buat admin (nama posisional) + user biasa (role default user).
    let (ok, out) = run_bin(
        &db_path,
        &["create-admin", "admin@ravaa.local", "admin123", "Admin"],
    );
    assert!(ok, "create-admin: {out}");
    assert!(out.contains("Pengguna dibuat"), "{out}");
    let (ok, out) = run_bin(
        &db_path,
        &["create-user", "test@ravaa.local", "secret123", "Test User"],
    );
    assert!(ok, "create-user: {out}");

    let pool = db::sqlite::connect(&db_path)
        .await
        .expect("buka db hasil binary");
    let rows =
        sqlx::query("SELECT email, password, fullName, role, isActive FROM User ORDER BY email")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].get::<String, _>("email"), "admin@ravaa.local");
    assert_eq!(rows[0].get::<String, _>("role"), "admin");
    assert_eq!(rows[0].get::<String, _>("fullName"), "Admin");
    assert_eq!(rows[0].get::<i64, _>("isActive"), 1);
    assert!(bcrypt::verify("admin123", &rows[0].get::<String, _>("password")).unwrap());
    assert_eq!(rows[1].get::<String, _>("email"), "test@ravaa.local");
    assert_eq!(rows[1].get::<String, _>("role"), "user");
    assert!(bcrypt::verify("secret123", &rows[1].get::<String, _>("password")).unwrap());

    // Reset password admin: baris sama diperbarui, bukan digandakan.
    let (ok, out) = run_bin(
        &db_path,
        &["create-admin", "admin@ravaa.local", "password-baru"],
    );
    assert!(ok, "reset: {out}");
    assert!(out.contains("Pengguna diperbarui"), "{out}");
    let row = sqlx::query("SELECT password FROM User WHERE email = 'admin@ravaa.local'")
        .fetch_one(&pool)
        .await
        .unwrap();
    let hash: String = row.get("password");
    assert!(
        bcrypt::verify("password-baru", &hash).unwrap(),
        "password baru berlaku"
    );
    assert!(
        !bcrypt::verify("admin123", &hash).unwrap_or(true),
        "password lama mati"
    );

    // Login lewat API dengan kredensial subcommand.
    let cfg = Config {
        database_url: format!("file:{}", db_path.display()),
        database_path: db_path.clone(),
        upload_dir: std::env::temp_dir().join("ravaa-create-user-uploads"),
        ..Config::default()
    };
    let app = build_app(AppState::new(Arc::new(cfg), pool.clone()));
    let res = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/login")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_vec(&serde_json::json!({
                        "email": "admin@ravaa.local", "password": "password-baru"
                    }))
                    .unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK, "login hasil subcommand");
    let bytes = axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(v["user"]["role"], "admin");

    pool.close().await;
    let _ = std::fs::remove_file(&db_path);
}
