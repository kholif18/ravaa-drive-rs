//! Database abstraction layer — supports SQLite and PostgreSQL backends.
//!
//! The backend is selected at compile time via Cargo features (`sqlite` or `postgres`).

use anyhow::Context;
use chrono::{DateTime, NaiveDateTime, TimeZone, Utc};
use std::path::Path;

#[cfg(feature = "sqlite")]
pub mod sqlite {
    use super::*;
    use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqliteSynchronous};
    use std::time::Duration;

    /// Connect to SQLite database with WAL mode and run migrations
    pub async fn connect(path: &Path) -> anyhow::Result<sqlx::SqlitePool> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                tokio::fs::create_dir_all(parent)
                    .await
                    .with_context(|| format!("gagal membuat direktori {}", parent.display()))?;
            }
        }

        let opts = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Normal)
            .foreign_keys(true)
            .busy_timeout(Duration::from_secs(5));

        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(4)
            .connect_with(opts)
            .await
            .with_context(|| format!("gagal membuka SQLite {}", path.display()))?;

        // Run migrations using Migrator directly (avoids macro issues)
        run_sqlite_migrations(&pool).await?;

        Ok(pool)
    }
}

#[cfg(feature = "sqlite")]
async fn run_sqlite_migrations(pool: &sqlx::SqlitePool) -> anyhow::Result<()> {
    // Try multiple possible locations for migrations
    let possible_paths = [
        Path::new("./migrations"),
        Path::new("../crates/ravaa-server/migrations"),
        Path::new("crates/ravaa-server/migrations"),
    ];

    let mut last_err = None;
    for path in &possible_paths {
        if path.exists() {
            match sqlx::migrate::Migrator::new(*path).await {
                Ok(migrator) => return migrator.run(pool).await.map_err(anyhow::Error::from),
                Err(e) => last_err = Some(anyhow::Error::from(e)),
            }
        }
    }

    Err(last_err.unwrap_or_else(|| anyhow::anyhow!("migrations directory not found")))
}

#[cfg(feature = "postgres")]
pub mod postgres {
    use super::*;
    use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
    use std::str::FromStr;

    /// Connect to PostgreSQL database and run migrations
    pub async fn connect(url: &str, max_connections: u32) -> anyhow::Result<sqlx::PgPool> {
        let mut opts = PgConnectOptions::from_str(url)
            .with_context(|| format!("invalid PostgreSQL URL: {}", url))?;

        opts = opts
            .statement_cache_capacity(100)
            .application_name("ravaa-drive");

        let pool = PgPoolOptions::new()
            .max_connections(max_connections)
            .connect_with(opts)
            .await
            .with_context(|| format!("gagal menghubungkan ke PostgreSQL: {}", url))?;

        // Run migrations using Migrator directly (avoids macro issues)
        run_postgres_migrations(&pool).await?;

        Ok(pool)
    }
}

#[cfg(feature = "postgres")]
async fn run_postgres_migrations(pool: &sqlx::PgPool) -> anyhow::Result<()> {
    // Try multiple possible locations for migrations_postgres
    let possible_paths = [
        Path::new("./migrations_postgres"),
        Path::new("../crates/ravaa-server/migrations_postgres"),
        Path::new("crates/ravaa-server/migrations_postgres"),
    ];

    let mut last_err = None;
    for path in &possible_paths {
        if path.exists() {
            match sqlx::migrate::Migrator::new(*path).await {
                Ok(migrator) => return migrator.run(pool).await.map_err(anyhow::Error::from),
                Err(e) => last_err = Some(anyhow::Error::from(e)),
            }
        }
    }

    Err(last_err.unwrap_or_else(|| anyhow::anyhow!("migrations_postgres directory not found")))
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

/// Backward-compatible connect function for tests.
/// Delegates to sqlite::connect when sqlite feature is enabled.
#[cfg(feature = "sqlite")]
pub async fn connect(path: &Path) -> anyhow::Result<sqlx::SqlitePool> {
    sqlite::connect(path).await
}
