//! Koneksi SQLite (sqlx) + migrasi.
//!
//! Skema dikunci identik dengan `prisma/schema.prisma` (migrasi 0001 dibuat
//! dari `prisma migrate diff --from-empty`) dan dibuat idempoten
//! (`IF NOT EXISTS`) sehingga bisa langsung menstempel database Prisma lama
//! tanpa menyentuh datanya.

use anyhow::Context;
use chrono::{DateTime, NaiveDateTime, TimeZone, Utc};
use std::path::Path;
use std::time::Duration;

pub async fn connect(path: &Path) -> anyhow::Result<sqlx::SqlitePool> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            tokio::fs::create_dir_all(parent)
                .await
                .with_context(|| format!("gagal membuat direktori {}", parent.display()))?;
        }
    }

    let opts = sqlx::sqlite::SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(true)
        .journal_mode(sqlx::sqlite::SqliteJournalMode::Wal)
        .synchronous(sqlx::sqlite::SqliteSynchronous::Normal)
        .foreign_keys(true)
        .busy_timeout(Duration::from_secs(5));

    let pool = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(4)
        .connect_with(opts)
        .await
        .with_context(|| format!("gagal membuka SQLite {}", path.display()))?;

    sqlx::migrate!("./migrations")
        .run(&pool)
        .await
        .context("gagal menjalankan migrasi database")?;

    Ok(pool)
}

/// Format datetime persis seperti yang ditulis Prisma ke SQLite
/// (`2026-09-20T04:43:21.532+00:00`) — kompatibel dua arah selama transisi.
pub fn prisma_now() -> String {
    Utc::now().format("%Y-%m-%dT%H:%M:%S%.3f+00:00").to_string()
}

/// Sama dengan `prisma_now` tapi dari epoch millis (untuk `new Date(x)`).
pub fn prisma_from_millis(ms: i64) -> String {
    match Utc.timestamp_millis_opt(ms).single() {
        Some(dt) => dt.format("%Y-%m-%dT%H:%M:%S%.3f+00:00").to_string(),
        None => prisma_now(),
    }
}

/// Parse datetime dari DB Prisma; format campur:
/// - ISO8601 dengan offset (`2026-09-20T04:43:21.532+00:00`) — ditulis Prisma
/// - `2026-09-20 07:03:26` — DEFAULT CURRENT_TIMESTAMP SQLite
/// - ISO tanpa offset (`2026-09-20T07:03:26.000`) — ditulis sebagian jalur lama
pub fn parse_dt(s: &str) -> Option<DateTime<Utc>> {
    if let Ok(d) = DateTime::parse_from_rfc3339(s) {
        return Some(d.with_timezone(&Utc));
    }
    let s = s.trim();
    for fmt in [
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%d %H:%M:%S",
    ] {
        if let Ok(n) = NaiveDateTime::parse_from_str(s, fmt) {
            return Some(Utc.from_utc_datetime(&n));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_mixed_formats() {
        assert!(parse_dt("2026-09-20T04:43:21.532+00:00").is_some());
        assert!(parse_dt("2026-09-20 07:03:26").is_some());
        assert!(parse_dt("2026-09-20T07:03:26.000").is_some());
        assert!(parse_dt("not-a-date").is_none());
    }

    #[test]
    fn prisma_now_is_rfc3339() {
        let s = prisma_now();
        assert!(DateTime::parse_from_rfc3339(&s).is_ok(), "{s}");
    }
}
