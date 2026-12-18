//! Database backend abstraction — supports SQLite and PostgreSQL.
//!
//! The `DatabaseBackend` trait provides a unified interface for both databases.
//! This allows the application to switch between backends at compile time
//! (via Cargo features) and at runtime (via config).

use anyhow::{Context, Result};
use sqlx::{Executor, sqlite::SqlitePool, postgres::PgPool};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

/// Boxed future for async trait methods
type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Trait for database backends — allows swapping SQLite <-> PostgreSQL
#[async_trait::async_trait]
pub trait DatabaseBackend: Send + Sync + 'static {
    /// Pool type for this backend
    type Pool: Clone + Send + Sync + 'static;

    /// Connect to the database and run migrations
    async fn connect(config: &BackendConfig) -> Result<Self::Pool>
    where
        Self: Sized;

    /// Get the underlying pool for sqlx queries
    fn pool(&self) -> &Self::Pool;

    /// Execute a raw SQL statement (for migrations, admin commands)
    async fn execute(&self, sql: &str) -> Result<u64>;

    /// Check if the database is healthy
    async fn health_check(&self) -> Result<()>;

    /// Get database backend name (for logging/debugging)
    fn backend_name(&self) -> &'static str;
}

/// Configuration for database connection
#[derive(Debug, Clone)]
pub struct BackendConfig {
    /// Database URL (sqlite:..., file:..., postgresql://...)
    pub url: String,
    /// Maximum connections in pool
    pub max_connections: u32,
    /// Whether to run migrations on connect
    pub run_migrations: bool,
}

/// Type-erased database pool for use in AppState
#[derive(Clone)]
pub enum DatabasePool {
    #[cfg(feature = "sqlite")]
    Sqlite(sqlx::SqlitePool),
    #[cfg(feature = "postgres")]
    Postgres(sqlx::PgPool),
    #[cfg(not(any(feature = "sqlite", feature = "postgres")))]
    #[doc(hidden)]
    None,
}

impl DatabasePool {
    /// Execute a raw SQL statement
    pub async fn execute(&self, sql: &str) -> Result<u64> {
        match self {
            #[cfg(feature = "sqlite")]
            DatabasePool::Sqlite(pool) => {
                let result = sqlx::query(sql).execute(pool).await?;
                Ok(result.rows_affected())
            }
            #[cfg(feature = "postgres")]
            DatabasePool::Postgres(pool) => {
                let result = sqlx::query(sql).execute(pool).await?;
                Ok(result.rows_affected())
            }
            #[cfg(not(any(feature = "sqlite", feature = "postgres")))]
            DatabasePool::None => {
                anyhow::bail!("no database backend enabled");
            }
        }
    }

    /// Check database health
    pub async fn health_check(&self) -> Result<()> {
        match self {
            #[cfg(feature = "sqlite")]
            DatabasePool::Sqlite(pool) => {
                sqlx::query("SELECT 1").execute(pool).await?;
                Ok(())
            }
            #[cfg(feature = "postgres")]
            DatabasePool::Postgres(pool) => {
                sqlx::query("SELECT 1").execute(pool).await?;
                Ok(())
            }
            #[cfg(not(any(feature = "sqlite", feature = "postgres")))]
            DatabasePool::None => {
                anyhow::bail!("no database backend enabled");
            }
        }
    }

    /// Get backend name
    pub fn backend_name(&self) -> &'static str {
        match self {
            #[cfg(feature = "sqlite")]
            DatabasePool::Sqlite(_) => "sqlite",
            #[cfg(feature = "postgres")]
            DatabasePool::Postgres(_) => "postgres",
            #[cfg(not(any(feature = "sqlite", feature = "postgres")))]
            DatabasePool::None => "none",
        }
    }

    /// Get a reference to the inner pool for type-specific operations
    pub fn as_any(&self) -> &dyn std::any::Any {
        match self {
            #[cfg(feature = "sqlite")]
            DatabasePool::Sqlite(pool) => pool,
            #[cfg(feature = "postgres")]
            DatabasePool::Postgres(pool) => pool,
            #[cfg(not(any(feature = "sqlite", feature = "postgres")))]
            DatabasePool::None => panic!("no database backend enabled"),
        }
    }

    /// Downcast to SqlitePool (only available with sqlite feature)
    #[cfg(feature = "sqlite")]
    pub fn as_sqlite(&self) -> Option<&sqlx::SqlitePool> {
        match self {
            DatabasePool::Sqlite(pool) => Some(pool),
            _ => None,
        }
    }

    /// Downcast to PgPool (only available with postgres feature)
    #[cfg(feature = "postgres")]
    pub fn as_postgres(&self) -> Option<&sqlx::PgPool> {
        match self {
            DatabasePool::Postgres(pool) => Some(pool),
            _ => None,
        }
    }
}

/// Implement sqlx::Executor for &DatabasePool to allow direct query execution
impl<'c> Executor<'c> for &'c DatabasePool {
    type Database = sqlx::Any;

    fn fetch_all<'e, 'q: 'e, E: sqlx::IntoArguments<'q, Self::Database>>(
        self,
        query: sqlx::query::Query<'q, Self::Database, E>,
    ) -> impl Future<Output = Result<Vec<sqlx::AnyRow>, sqlx::Error>> + 'e
    where
        'c: 'e,
    {
        match self {
            #[cfg(feature = "sqlite")]
            DatabasePool::Sqlite(pool) => {
                let query = query.into_inner();
                let sql = query.sql();
                let args = query.take_arguments().unwrap();
                let fut = async move {
                    let mut conn = pool.acquire().await?;
                    let row = sqlx::query_with(sql, args).fetch_all(&mut *conn).await?;
                    Ok(row.into_iter().map(|r| r.into()).collect())
                };
                Box::pin(fut)
            }
            #[cfg(feature = "postgres")]
            DatabasePool::Postgres(pool) => {
                let query = query.into_inner();
                let sql = query.sql();
                let args = query.take_arguments().unwrap();
                let fut = async move {
                    let mut conn = pool.acquire().await?;
                    let row = sqlx::query_with(sql, args).fetch_all(&mut *conn).await?;
                    Ok(row.into_iter().map(|r| r.into()).collect())
                };
                Box::pin(fut)
            }
            #[cfg(not(any(feature = "sqlite", feature = "postgres")))]
            DatabasePool::None => {
                let fut = async { Err(sqlx::Error::Configuration("no database backend enabled".into())) };
                Box::pin(fut)
            }
        }
    }

    fn fetch_optional<'e, 'q: 'e, E: sqlx::IntoArguments<'q, Self::Database>>(
        self,
        query: sqlx::query::Query<'q, Self::Database, E>,
    ) -> impl Future<Output = Result<Option<sqlx::AnyRow>, sqlx::Error>> + 'e
    where
        'c: 'e,
    {
        match self {
            #[cfg(feature = "sqlite")]
            DatabasePool::Sqlite(pool) => {
                let query = query.into_inner();
                let sql = query.sql();
                let args = query.take_arguments().unwrap();
                let fut = async move {
                    let mut conn = pool.acquire().await?;
                    let row = sqlx::query_with(sql, args).fetch_optional(&mut *conn).await?;
                    Ok(row.map(|r| r.into()))
                };
                Box::pin(fut)
            }
            #[cfg(feature = "postgres")]
            DatabasePool::Postgres(pool) => {
                let query = query.into_inner();
                let sql = query.sql();
                let args = query.take_arguments().unwrap();
                let fut = async move {
                    let mut conn = pool.acquire().await?;
                    let row = sqlx::query_with(sql, args).fetch_optional(&mut *conn).await?;
                    Ok(row.map(|r| r.into()))
                };
                Box::pin(fut)
            }
            #[cfg(not(any(feature = "sqlite", feature = "postgres")))]
            DatabasePool::None => {
                let fut = async { Err(sqlx::Error::Configuration("no database backend enabled".into())) };
                Box::pin(fut)
            }
        }
    }

    fn fetch_one<'e, 'q: 'e, E: sqlx::IntoArguments<'q, Self::Database>>(
        self,
        query: sqlx::query::Query<'q, Self::Database, E>,
    ) -> impl Future<Output = Result<sqlx::AnyRow, sqlx::Error>> + 'e
    where
        'c: 'e,
    {
        match self {
            #[cfg(feature = "sqlite")]
            DatabasePool::Sqlite(pool) => {
                let query = query.into_inner();
                let sql = query.sql();
                let args = query.take_arguments().unwrap();
                let fut = async move {
                    let mut conn = pool.acquire().await?;
                    let row = sqlx::query_with(sql, args).fetch_one(&mut *conn).await?;
                    Ok(row.into())
                };
                Box::pin(fut)
            }
            #[cfg(feature = "postgres")]
            DatabasePool::Postgres(pool) => {
                let query = query.into_inner();
                let sql = query.sql();
                let args = query.take_arguments().unwrap();
                let fut = async move {
                    let mut conn = pool.acquire().await?;
                    let row = sqlx::query_with(sql, args).fetch_one(&mut *conn).await?;
                    Ok(row.into())
                };
                Box::pin(fut)
            }
            #[cfg(not(any(feature = "sqlite", feature = "postgres")))]
            DatabasePool::None => {
                let fut = async { Err(sqlx::Error::Configuration("no database backend enabled".into())) };
                Box::pin(fut)
            }
        }
    }

    fn execute<'e, 'q: 'e, E: sqlx::IntoArguments<'q, Self::Database>>(
        self,
        query: sqlx::query::Query<'q, Self::Database, E>,
    ) -> impl Future<Output = Result<sqlx::ExecutorResult, sqlx::Error>> + 'e
    where
        'c: 'e,
    {
        match self {
            #[cfg(feature = "sqlite")]
            DatabasePool::Sqlite(pool) => {
                let query = query.into_inner();
                let sql = query.sql();
                let args = query.take_arguments().unwrap();
                let fut = async move {
                    let mut conn = pool.acquire().await?;
                    let result = sqlx::query_with(sql, args).execute(&mut *conn).await?;
                    Ok(result.into())
                };
                Box::pin(fut)
            }
            #[cfg(feature = "postgres")]
            DatabasePool::Postgres(pool) => {
                let query = query.into_inner();
                let sql = query.sql();
                let args = query.take_arguments().unwrap();
                let fut = async move {
                    let mut conn = pool.acquire().await?;
                    let result = sqlx::query_with(sql, args).execute(&mut *conn).await?;
                    Ok(result.into())
                };
                Box::pin(fut)
            }
            #[cfg(not(any(feature = "sqlite", feature = "postgres")))]
            DatabasePool::None => {
                let fut = async { Err(sqlx::Error::Configuration("no database backend enabled".into())) };
                Box::pin(fut)
            }
        }
    }
}

/// SQLite backend implementation
#[cfg(feature = "sqlite")]
pub mod sqlite {
    use super::*;
    use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqliteSynchronous};
    use std::path::Path;
    use std::time::Duration;

    pub struct SqliteBackend {
        pool: sqlx::SqlitePool,
    }

    #[async_trait::async_trait]
    impl DatabaseBackend for SqliteBackend {
        type Pool = sqlx::SqlitePool;

        async fn connect(config: &BackendConfig) -> Result<Self::Pool>
        where
            Self: Sized,
        {
            // Parse SQLite URL (file:... or sqlite:... or absolute/relative path)
            let path_str = config
                .url
                .strip_prefix("file:")
                .or_else(|| config.url.strip_prefix("sqlite:"))
                .unwrap_or(&config.url);

            let path = Path::new(path_str);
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
                .max_connections(config.max_connections)
                .connect_with(opts)
                .await
                .with_context(|| format!("gagal membuka SQLite {}", path.display()))?;

            if config.run_migrations {
                #[cfg(feature = "sqlite")]
                {
                    let migrator = sqlx::migrate::Migrator::new(std::path::Path::new("./migrations")).await?;
                    migrator.run(&pool).await.context("gagal menjalankan migrasi database SQLite")?;
                }
                #[cfg(feature = "postgres")]
                {
                    let migrator = sqlx::migrate::Migrator::new(std::path::Path::new("./migrations_postgres")).await?;
                    migrator.run(&pool).await.context("gagal menjalankan migrasi database PostgreSQL")?;
                }
            }

            Ok(pool)
        }

        fn pool(&self) -> &Self::Pool {
            &self.pool
        }

        async fn execute(&self, sql: &str) -> Result<u64> {
            let result = sqlx::query(sql).execute(&self.pool).await?;
            Ok(result.rows_affected())
        }

        async fn health_check(&self) -> Result<()> {
            sqlx::query("SELECT 1").execute(&self.pool).await?;
            Ok(())
        }

        fn backend_name(&self) -> &'static str {
            "sqlite"
        }
    }
}

/// PostgreSQL backend implementation
#[cfg(feature = "postgres")]
pub mod postgres {
    use super::*;
    use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
    use sqlx::ConnectOptions;
    use std::str::FromStr;

    pub struct PostgresBackend {
        pool: sqlx::PgPool,
    }

    #[async_trait::async_trait]
    impl DatabaseBackend for PostgresBackend {
        type Pool = sqlx::PgPool;

        async fn connect(config: &BackendConfig) -> Result<Self::Pool>
        where
            Self: Sized,
        {
            let mut opts = PgConnectOptions::from_str(&config.url)
                .with_context(|| format!("invalid PostgreSQL URL: {}", config.url))?;

            // Optimize for application usage
            opts = opts
                .statement_cache_capacity(100)
                .application_name("ravaa-drive");

            let pool = PgPoolOptions::new()
                .max_connections(config.max_connections)
                .connect_with(opts)
                .await
                .with_context(|| format!("gagal menghubungkan ke PostgreSQL: {}", config.url))?;

            if config.run_migrations {
                let migrator = sqlx::migrate::Migrator::new(std::path::Path::new("./migrations_postgres")).await?;
                migrator.run(&pool).await.context("gagal menjalankan migrasi database PostgreSQL")?;
            }

            Ok(pool)
        }

        fn pool(&self) -> &Self::Pool {
            &self.pool
        }

        async fn execute(&self, sql: &str) -> Result<u64> {
            let result = sqlx::query(sql).execute(&self.pool).await?;
            Ok(result.rows_affected())
        }

        async fn health_check(&self) -> Result<()> {
            sqlx::query("SELECT 1").execute(&self.pool).await?;
            Ok(())
        }

        fn backend_name(&self) -> &'static str {
            "postgres"
        }
    }
}

/// Factory function to create the appropriate backend pool based on URL
pub async fn connect_database(config: &BackendConfig) -> Result<DatabasePool> {
    let url_lower = config.url.to_lowercase();

    if url_lower.starts_with("postgresql://") || url_lower.starts_with("postgres://") {
        #[cfg(feature = "postgres")]
        {
            let pool = postgres::PostgresBackend::connect(config).await?;
            return Ok(DatabasePool::Postgres(pool));
        }
        #[cfg(not(feature = "postgres"))]
        {
            anyhow::bail!("PostgreSQL URL provided but 'postgres' feature is not enabled. Build with --features postgres");
        }
    } else {
        #[cfg(feature = "sqlite")]
        {
            let pool = sqlite::SqliteBackend::connect(config).await?;
            return Ok(DatabasePool::Sqlite(pool));
        }
        #[cfg(not(feature = "sqlite"))]
        {
            anyhow::bail!("SQLite URL provided but 'sqlite' feature is not enabled. Build with --features sqlite");
        }
    }
}
