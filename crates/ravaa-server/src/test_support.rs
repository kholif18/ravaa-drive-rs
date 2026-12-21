//! Fixture test bersama untuk integration test (`crates/ravaa-server/tests/`).
//!
//! Sebelum modul ini, tiap suite test menduplikasi `test_config` +
//! pembuatan file DB sementara di `std::env::temp_dir()` (plus cleanup
//! `remove_file` manual). [`TestFixture`] memusatkan pola itu:
//! - database SQLite **in-memory** unik per fixture (shared-cache: semua
//!   koneksi pool berbagi satu database) — tanpa file, tanpa cleanup
//!   `-wal`/`-shm`, dan test paralel tetap terisolasi;
//! - direktori upload sementara unik;
//! - pabrik [`Config`] dan router (`build_app`);
//! - helper seed user + login cookie;
//! - [`TestFixture::reset`] — kosongkan semua tabel aplikasi dalam satu
//!   transaksi (semantik rollback antar-fase dalam satu test; tabel
//!   `_sqlx_migrations` dipertahankan).
//!
//! Integrasi test tetap bisa memakai pola lama (`db::connect` dengan path
//! `:memory:`), fixture ini dipakai suite baru dan yang dimigrasi.

use anyhow::{bail, Context};
use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
    Router,
};
use serde_json::Value;
use sqlx::Row;
use std::path::{Path, PathBuf};
#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
use std::sync::Arc;
use tower::ServiceExt;

use crate::config::Config;
#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
use crate::state::AppState;

/// Fixture satu test: pool in-memory + direktori upload temp.
pub struct TestFixture {
    pool: sqlx::SqlitePool,
    /// Nama database in-memory (identitas shared-cache).
    db_name: String,
    /// Akar temp fixture; `uploads/` ada di dalamnya.
    root: PathBuf,
}

impl TestFixture {
    /// Buat fixture baru dengan label telusur (dipakai pada nama DB/folder).
    #[cfg(feature = "sqlite")]
    pub async fn new(label: &str) -> anyhow::Result<Self> {
        let label: String = label
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' {
                    c
                } else {
                    '-'
                }
            })
            .take(32)
            .collect();
        let unique = crate::util::new_id();
        let db_name = format!("ravaa-test-{label}-{}-{unique}", std::process::id());
        let pool = crate::db::sqlite::connect_in_memory_named(&db_name)
            .await
            .context("fixture: buka db in-memory")?;
        let root = std::env::temp_dir().join(format!("ravaa-test-{label}-{unique}"));
        tokio::fs::create_dir_all(root.join("uploads"))
            .await
            .context("fixture: buat dir uploads")?;
        Ok(Self {
            pool,
            db_name,
            root,
        })
    }

    /// Pool database fixture (clone handle Arc — murah).
    pub fn pool(&self) -> sqlx::SqlitePool {
        self.pool.clone()
    }

    /// Nama database in-memory fixture.
    pub fn db_name(&self) -> &str {
        &self.db_name
    }

    /// Akar temp fixture (upload_dir = `<akar>/uploads`).
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Direktori upload fixture.
    pub fn upload_dir(&self) -> PathBuf {
        self.root.join("uploads")
    }

    /// Konfigurasi test standar (selaras pola `test_config` lama).
    pub fn config(&self) -> Config {
        Config {
            database_url: format!("file:{}?mode=memory&cache=shared", self.db_name),
            database_path: PathBuf::from(&self.db_name),
            upload_dir: self.upload_dir(),
            max_body_size: 64 * 1024 * 1024,
            ..Config::default()
        }
    }

    /// Router lengkap (`build_app`) di atas pool fixture.
    /// Hanya build SQLite: pada feature `postgres` DbPool adalah PgPool
    /// sedangkan fixture ini berbasis SQLite (suite pengguna fixture
    /// semuanya `cfg(not(feature = "postgres"))`).
    #[cfg(all(feature = "sqlite", not(feature = "postgres")))]
    pub fn app(&self) -> Router {
        crate::build_app(AppState::new(Arc::new(self.config()), self.pool.clone()))
    }

    /// Bersihkan direktori temp + tutup pool. Opsional di akhir test
    /// (sisa folder temp dibersihkan manual bila perlu).
    pub async fn cleanup(&self) {
        let _ = tokio::fs::remove_dir_all(&self.root).await;
        self.pool.close().await;
    }

    /// Kosongkan semua tabel aplikasi (kecuali `_sqlx_migrations`) dalam
    /// satu transaksi pada SATU koneksi dengan FK nonaktif sementara —
    /// urutan tabel tak relevan. Hanya aman antar-fase sekuensial (tak ada
    /// request bersamaan yang berjalan).
    #[cfg(feature = "sqlite")]
    pub async fn reset(&self) -> anyhow::Result<()> {
        let mut conn = self
            .pool
            .acquire()
            .await
            .context("fixture reset: ambil koneksi")?;
        sqlx::query("PRAGMA foreign_keys = OFF")
            .execute(&mut *conn)
            .await
            .context("fixture reset: fk off")?;
        let result = async {
            let tables: Vec<String> = sqlx::query(
                "SELECT name FROM sqlite_master WHERE type = 'table' \
                 AND name NOT LIKE 'sqlite_%' AND name <> '_sqlx_migrations' ORDER BY name",
            )
            .fetch_all(&mut *conn)
            .await?
            .iter()
            .map(|r| r.get::<String, _>("name"))
            .collect();
            use sqlx::Connection as _;
            let mut tx = conn.begin().await?;
            for t in &tables {
                let quoted = format!("\"{}\"", t.replace('"', "\"\""));
                sqlx::query(&format!("DELETE FROM {quoted}"))
                    .execute(&mut *tx)
                    .await?;
            }
            tx.commit().await
        }
        .await;
        sqlx::query("PRAGMA foreign_keys = ON")
            .execute(&mut *conn)
            .await
            .context("fixture reset: fk on")?;
        result.context("fixture reset: truncate")
    }

    /// Sisipkan user dengan password plaintext (bcrypt cost 12, sama
    /// dengan handler login/admin).
    #[cfg(feature = "sqlite")]
    pub async fn seed_user(
        &self,
        id: &str,
        email: &str,
        password: &str,
        role: &str,
        storage_limit: i64,
    ) -> anyhow::Result<()> {
        let hash = bcrypt::hash(password, 12).context("fixture: bcrypt hash")?;
        let now = crate::db::prisma_now();
        sqlx::query(
            "INSERT INTO User (id, email, password, fullName, role, storageLimit, storageUsed, isActive, createdAt, updatedAt) \
             VALUES (?, ?, ?, ?, ?, ?, 0, 1, ?, ?)",
        )
        .bind(id)
        .bind(email)
        .bind(&hash)
        .bind(id)
        .bind(role)
        .bind(storage_limit)
        .bind(&now)
        .bind(&now)
        .execute(&self.pool)
        .await
        .context("fixture: seed user")?;
        Ok(())
    }

    /// Login lewat rute sungguhan; kembalikan isi cookie `token`.
    pub async fn login(&self, app: &Router, email: &str, password: &str) -> anyhow::Result<String> {
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/auth/login")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        serde_json::to_vec(&serde_json::json!({
                            "email": email, "password": password
                        }))
                        .context("fixture login: serialisasi body")?,
                    ))
                    .context("fixture login: bangun request")?,
            )
            .await
            .context("fixture login: panggil router")?;
        if res.status() != StatusCode::OK {
            let bytes = to_bytes(res.into_body(), usize::MAX)
                .await
                .unwrap_or_default();
            bail!(
                "fixture login {email} gagal: {}",
                String::from_utf8_lossy(&bytes)
            );
        }
        res.headers()
            .get_all(header::SET_COOKIE)
            .iter()
            .find(|v| v.to_str().unwrap_or("").starts_with("token="))
            .and_then(|v| {
                v.to_str().ok().map(|s| {
                    s.trim_start_matches("token=")
                        .split(';')
                        .next()
                        .unwrap_or(s)
                        .to_string()
                })
            })
            .context("fixture login: cookie token tak ada")
    }
}

/// Baca body respons sebagai JSON (panik bila bukan JSON — khusus test).
pub async fn read_json(res: axum::response::Response) -> Value {
    let bytes = to_bytes(res.into_body(), usize::MAX).await.unwrap();
    let text = String::from_utf8_lossy(&bytes);
    serde_json::from_str(&text).unwrap_or_else(|_| panic!("bukan JSON: {text}"))
}

/// Kirim request JSON ke router; kembalikan (status, body JSON).
pub async fn send_json(
    app: &Router,
    method: &str,
    uri: &str,
    token: Option<&str>,
    body: Value,
) -> (StatusCode, Value) {
    let mut req = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(t) = token {
        req = req.header(header::COOKIE, format!("token={t}"));
    }
    let res = app
        .clone()
        .oneshot(
            req.body(Body::from(serde_json::to_vec(&body).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    let st = res.status();
    (st, read_json(res).await)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn fixture_isolates_and_resets() {
        let a = TestFixture::new("unit-a").await.unwrap();
        let b = TestFixture::new("unit-b").await.unwrap();
        a.seed_user("u1", "sama@ravaa.local", "secret123", "user", 100)
            .await
            .unwrap();
        b.seed_user("u1", "sama@ravaa.local", "secret123", "user", 100)
            .await
            .unwrap();

        // Reset hanya mengosongkan fixture sendiri; migrasi dipertahankan.
        a.reset().await.unwrap();
        let (pa, pb) = (a.pool(), b.pool());
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM User")
            .fetch_one(&pa)
            .await
            .unwrap();
        assert_eq!(n, 0, "reset mengosongkan User");
        let mig: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM _sqlx_migrations")
            .fetch_one(&pa)
            .await
            .unwrap();
        assert!(mig > 0, "migrasi tetap ada: {mig}");
        let nb: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM User")
            .fetch_one(&pb)
            .await
            .unwrap();
        assert_eq!(nb, 1, "fixture lain tak tersentuh");

        // Seed ulang setelah reset tetap bekerja (FK pool pulih).
        a.seed_user("u2", "baru@ravaa.local", "secret123", "admin", 100)
            .await
            .unwrap();
        a.cleanup().await;
        b.cleanup().await;
    }

    #[tokio::test]
    async fn memory_connects_are_isolated() {
        let p1 = crate::db::sqlite::connect_in_memory().await.unwrap();
        let p2 = crate::db::connect(std::path::Path::new(":memory:"))
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO User (id, email, password, role, createdAt, updatedAt) \
             VALUES ('x', 'x@ravaa.local', 'h', 'user', '2026-01-01T00:00:00.000+00:00', '2026-01-01T00:00:00.000+00:00')",
        )
        .execute(&p1)
        .await
        .unwrap();
        let n2: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM User")
            .fetch_one(&p2)
            .await
            .unwrap();
        assert_eq!(n2, 0, "pool in-memory lain tak berbagi data");
        p1.close().await;
        p2.close().await;
    }
}
