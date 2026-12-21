//! Migration tool: SQLite → PostgreSQL data migration.
//!
//! Usage: `ravaa-drive migrate-to-postgres --sqlite-path <path> --postgres-url <url>`
//!
//! This tool copies all data from a SQLite database to a PostgreSQL database,
//! preserving IDs, timestamps, and relationships.
//!
//! Only compiled with the `postgres` feature.

#[cfg(feature = "postgres")]
use anyhow::{Context, Result};
#[cfg(feature = "postgres")]
use chrono::TimeZone;
#[cfg(feature = "postgres")]
use clap::Parser;
#[cfg(feature = "postgres")]
use sqlx::{postgres::PgPool, Row, SqlitePool};
#[cfg(feature = "postgres")]
use std::path::Path;
#[cfg(feature = "postgres")]
use tracing::{info, warn};

#[cfg(feature = "postgres")]
#[derive(Debug, Parser)]
#[command(
    name = "migrate-to-postgres",
    about = "Migrate SQLite data to PostgreSQL"
)]
struct MigrateArgs {
    /// Path to SQLite database file
    #[arg(long, env = "MIGRATE_SQLITE_PATH")]
    sqlite_path: String,

    /// PostgreSQL connection URL
    #[arg(long, env = "MIGRATE_POSTGRES_URL")]
    postgres_url: String,

    /// Skip tables (comma-separated)
    #[arg(long, default_value = "")]
    skip_tables: String,

    /// Batch size for inserts
    #[arg(long, default_value = "100")]
    batch_size: usize,
}

#[cfg(feature = "postgres")]
const MIGRATION_ORDER: &[&str] = &[
    "User",
    "Calendar",
    "CalendarConnection",
    "CalendarEvent",
    "Contact",
    "VaultKey",
    "VaultFile",
    "VaultShare",
    "Group",
    "GroupMember",
    "Folder",
    "File",
    "FileContentIndex",
    "FileVersion",
    "Share",
    "Notebook",
    "Note",
    "NoteVersion",
    "Comment",
    "Tag",
    "TodoList",
    "Todo",
    "FileComment",
    "FileTag",
    "UserPlugin",
    "Activity",
    "ApiToken",
    "AppSettings",
    "StorageLocation",
];

#[cfg(feature = "postgres")]
pub async fn run_migrate() -> Result<()> {
    let all_args: Vec<String> = std::env::args().collect();
    // Skip binary name and subcommand
    let args = MigrateArgs::try_parse_from(
        std::iter::once("migrate-to-postgres".to_string()).chain(all_args.into_iter().skip(2)),
    )?;

    info!("Starting SQLite → PostgreSQL migration");
    info!("SQLite: {}", args.sqlite_path);
    info!("PostgreSQL: {}", mask_password(&args.postgres_url));
    info!("Batch size: {}", args.batch_size);

    let skip_tables: std::collections::HashSet<String> = args
        .skip_tables
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();

    // Connect to SQLite
    let sqlite_url = if args.sqlite_path.starts_with("file:") {
        args.sqlite_path.clone()
    } else {
        format!("file:{}", args.sqlite_path)
    };
    let sqlite_pool = SqlitePool::connect(&sqlite_url)
        .await
        .context("Failed to connect to SQLite")?;

    // Connect to PostgreSQL
    let pg_pool = PgPool::connect(&args.postgres_url)
        .await
        .context("Failed to connect to PostgreSQL")?;

    // Run migrations on PostgreSQL first (create tables)
    info!("Running PostgreSQL migrations...");
    // Kandidat path sama dengan `db::postgres` — jalankan dari root workspace
    // (`./migrations_postgres`) ATAU dari crates/ravaa-server.
    const MIGRATION_PATHS: &[&str] = &[
        "./migrations_postgres",
        "../crates/ravaa-server/migrations_postgres",
        "crates/ravaa-server/migrations_postgres",
    ];
    let mut migrated = false;
    let mut last_err = None;
    for path in MIGRATION_PATHS {
        if !Path::new(path).exists() {
            continue;
        }
        match sqlx::migrate::Migrator::new(Path::new(path)).await {
            Ok(migrator) => {
                migrator
                    .run(&pg_pool)
                    .await
                    .context("Failed to run PostgreSQL migrations")?;
                migrated = true;
                break;
            }
            Err(e) => last_err = Some(e),
        }
    }
    if !migrated {
        return Err(anyhow::anyhow!(
            "migrations_postgres tidak ditemukan: {last_err:?}"
        ));
    }

    // Migrate each table in order
    for table in MIGRATION_ORDER {
        if skip_tables.contains(*table) {
            info!("Skipping table: {}", table);
            continue;
        }

        migrate_table(&sqlite_pool, &pg_pool, table, args.batch_size).await?;
    }

    info!("Migration completed successfully!");
    Ok(())
}

#[cfg(feature = "postgres")]
async fn migrate_table(
    sqlite_pool: &SqlitePool,
    pg_pool: &PgPool,
    table: &str,
    batch_size: usize,
) -> Result<()> {
    info!("Migrating table: {}", table);

    // Get column names from SQLite
    let columns = get_columns(sqlite_pool, table).await?;
    if columns.is_empty() {
        warn!("Table {} has no columns, skipping", table);
        return Ok(());
    }

    // Count rows
    let count: i64 = sqlx::query(&format!("SELECT COUNT(*) FROM \"{}\"", table))
        .fetch_one(sqlite_pool)
        .await?
        .get(0);

    if count == 0 {
        info!("  {} rows: 0 (empty)", table);
        return Ok(());
    }

    info!("  {} rows: {}", table, count);

    // Tipe kolom target (information_schema) — menentukan cara bind nilai.
    let pg_types = get_pg_column_types(pg_pool, table).await?;

    // Build insert query - quote column names to preserve case for PostgreSQL
    let column_list = columns
        .iter()
        .map(|c| format!("\"{}\"", c))
        .collect::<Vec<_>>()
        .join(", ");
    let placeholders = columns
        .iter()
        .enumerate()
        .map(|(i, _)| format!("${}", i + 1))
        .collect::<Vec<_>>()
        .join(", ");

    let insert_sql = format!(
        r#"INSERT INTO "{}" ({}) VALUES ({}) ON CONFLICT DO NOTHING"#,
        table, column_list, placeholders
    );

    // Migrate in batches
    let mut offset = 0;
    let mut migrated = 0;

    loop {
        let rows = sqlx::query(&format!(
            r#"SELECT {} FROM "{}" LIMIT {} OFFSET {}"#,
            column_list, table, batch_size, offset
        ))
        .fetch_all(sqlite_pool)
        .await?;

        if rows.is_empty() {
            break;
        }

        let mut tx = pg_pool.begin().await?;

        for (row_idx, row) in rows.iter().enumerate() {
            let mut query = sqlx::query(&insert_sql);
            for col in columns.iter() {
                query = bind_value_from_sqlite_row(query, row, col, &pg_types)?;
            }
            if let Err(e) = query.execute(&mut *tx).await {
                eprintln!(
                    "ERROR: table={} row={} columns={:?}",
                    table, row_idx, columns
                );
                eprintln!("INSERT SQL: {}", insert_sql);
                return Err(e.into());
            }
        }

        tx.commit().await?;

        migrated += rows.len();
        offset += batch_size;

        if migrated % 1000 == 0 {
            info!("  {} migrated: {} / {}", table, migrated, count);
        }
    }

    info!("  {} completed: {} rows", table, migrated);
    Ok(())
}

#[cfg(feature = "postgres")]
async fn get_columns(pool: &SqlitePool, table: &str) -> Result<Vec<String>> {
    let rows = sqlx::query(&format!("PRAGMA table_info(\"{}\")", table))
        .fetch_all(pool)
        .await?;

    let mut columns = Vec::new();
    for row in rows {
        let name: String = row.get("name");
        columns.push(name);
    }
    Ok(columns)
}

/// Ambil tipe kolom target dari `information_schema` PostgreSQL.
///
/// Tipe (bukan nama kolom) yang menentukan cara bind — daftar hard-coded
/// nama kolom rapuh (tabel baru selalu menambah kolom boolean/datetime
/// yang terlewat, contoh bug: `Calendar.isVisible`).
#[cfg(feature = "postgres")]
async fn get_pg_column_types(
    pool: &PgPool,
    table: &str,
) -> Result<std::collections::HashMap<String, String>> {
    let rows = sqlx::query(
        r#"SELECT column_name, data_type FROM information_schema.columns
           WHERE table_schema = 'public' AND table_name = $1"#,
    )
    .bind(table)
    .fetch_all(pool)
    .await?;

    Ok(rows
        .into_iter()
        .map(|r| {
            let name: String = r.get("column_name");
            let ty: String = r.get("data_type");
            (name, ty)
        })
        .collect())
}

#[cfg(feature = "postgres")]
fn bind_value_from_sqlite_row<'q>(
    query: sqlx::query::Query<'q, sqlx::Postgres, sqlx::postgres::PgArguments>,
    row: &sqlx::sqlite::SqliteRow,
    column: &str,
    pg_types: &std::collections::HashMap<String, String>,
) -> Result<sqlx::query::Query<'q, sqlx::Postgres, sqlx::postgres::PgArguments>> {
    // Dispatch berdasarkan tipe kolom di PostgreSQL (fallback: text).
    let pg_type = pg_types.get(column).map(String::as_str).unwrap_or("text");

    // Known ID columns (ends with Id, or is "id") - TEXT in PostgreSQL (CUID)
    fn is_id_column(col: &str) -> bool {
        col == "id" || col.ends_with("Id") || col.ends_with("id")
    }

    // Tipe `boolean` (SQLite menyimpan INTEGER 0/1)
    if pg_type == "boolean" {
        if let Ok(v) = row.try_get::<Option<i64>, _>(column) {
            let b = v.map(|n| n != 0);
            return Ok(query.bind(b));
        }
        if let Ok(v) = row.try_get::<Option<bool>, _>(column) {
            return Ok(query.bind(v));
        }
        // NULL - bind as NULL bool
        return Ok(query.bind(Option::<bool>::None));
    }

    // Tipe `timestamp with time zone` (SQLite menyimpan TEXT ISO 8601)
    if pg_type == "timestamp with time zone" {
        // Try as String first (ISO 8601 format)
        if let Ok(v) = row.try_get::<Option<String>, _>(column) {
            if let Some(s) = v {
                if !s.is_empty() {
                    // Parse various datetime formats.
                    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(&s) {
                        return Ok(query.bind(dt.with_timezone(&chrono::Utc)));
                    }
                    // Naive (Prisma SQLite menyimpan `2026-12-19T15:23:48.902344`
                    // — tanpa zona, fraksi variable 0-9 digit). `%.f` mengonsumsi
                    // titik + fraksi berapa pun panjangnya; format tanpa fraksi
                    // ditangani entri terakhir.
                    const NAIVE_FORMATS: &[&str] = &[
                        "%Y-%m-%dT%H:%M:%S%.f",
                        "%Y-%m-%d %H:%M:%S%.f",
                        "%Y-%m-%dT%H:%M:%S",
                        "%Y-%m-%d %H:%M:%S",
                    ];
                    for fmt in NAIVE_FORMATS {
                        if let Ok(dt) = chrono::NaiveDateTime::parse_from_str(&s, fmt) {
                            return Ok(query.bind(dt.and_utc()));
                        }
                    }
                }
            }
            // Empty string or NULL - bind as NULL timestamp
            return Ok(query.bind(Option::<chrono::DateTime<chrono::Utc>>::None));
        }
        // Try as i64 (Unix timestamp in milliseconds)
        if let Ok(v) = row.try_get::<Option<i64>, _>(column) {
            if let Some(ms) = v {
                if let Some(dt) = chrono::Utc.timestamp_millis_opt(ms).single() {
                    return Ok(query.bind(dt));
                }
            }
            // NULL - bind as NULL timestamp
            return Ok(query.bind(Option::<chrono::DateTime<chrono::Utc>>::None));
        }
        // Column not found or other type - bind as NULL timestamp
        return Ok(query.bind(Option::<chrono::DateTime<chrono::Utc>>::None));
    }

    // Tipe `bigint` (SQLite menyimpan INTEGER)
    if pg_type == "bigint" {
        if let Ok(v) = row.try_get::<Option<i64>, _>(column) {
            return Ok(query.bind(v));
        }
        // Try as string (in case it's stored as text)
        if let Ok(v) = row.try_get::<Option<String>, _>(column) {
            if let Some(s) = v {
                if let Ok(n) = s.parse::<i64>() {
                    return Ok(query.bind(Some(n)));
                }
            }
            return Ok(query.bind(Option::<i64>::None));
        }
        return Ok(query.bind(Option::<i64>::None));
    }

    // Tipe `bytea` (SQLite menyimpan BLOB)
    if pg_type == "bytea" {
        if let Ok(v) = row.try_get::<Option<Vec<u8>>, _>(column) {
            return Ok(query.bind(v));
        }
        return Ok(query.bind(Option::<Vec<u8>>::None));
    }

    // For ID columns (ends with Id), try String first to preserve CUID format
    if is_id_column(column) {
        if let Ok(v) = row.try_get::<Option<String>, _>(column) {
            return Ok(query.bind(v));
        }
        // NULL - bind as NULL TEXT
        return Ok(query.bind(Option::<String>::None));
    }

    // Try each type in order of likelihood
    // Use try_get to avoid panics on type mismatch
    // Try String first for text columns, then i64 for numeric

    if let Ok(v) = row.try_get::<Option<String>, _>(column) {
        return Ok(query.bind(v));
    }
    if let Ok(v) = row.try_get::<Option<i64>, _>(column) {
        return Ok(query.bind(v));
    }
    if let Ok(v) = row.try_get::<Option<bool>, _>(column) {
        return Ok(query.bind(v));
    }
    if let Ok(v) = row.try_get::<Option<f64>, _>(column) {
        return Ok(query.bind(v));
    }
    if let Ok(v) = row.try_get::<Option<Vec<u8>>, _>(column) {
        return Ok(query.bind(v));
    }

    // Fallback: try to get as string
    if let Ok(v) = row.try_get::<String, _>(column) {
        return Ok(query.bind(v));
    }

    // Last resort: NULL as TEXT
    Ok(query.bind(Option::<String>::None))
}

#[cfg(feature = "postgres")]
fn mask_password(url: &str) -> String {
    if let Some(at_pos) = url.find('@') {
        if let Some(colon_pos) = url[..at_pos].rfind(':') {
            let mut masked = String::new();
            masked.push_str(&url[..colon_pos + 1]);
            masked.push_str("****");
            masked.push_str(&url[at_pos..]);
            return masked;
        }
    }
    url.to_string()
}

/// Stub for when postgres feature is not enabled
#[cfg(not(feature = "postgres"))]
pub async fn run_migrate() -> anyhow::Result<()> {
    anyhow::bail!("Migration tool requires 'postgres' feature. Build with --features postgres");
}
