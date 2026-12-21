//! State aplikasi: config, pool DB, dan penyimpanan lockout login (in-memory).

use crate::auth::LoginAttempts;
use crate::config::Config;
use std::sync::Arc;

// When both features are enabled, prefer postgres (explicit user choice)
// Otherwise use the only enabled backend
#[cfg(all(feature = "postgres", not(feature = "sqlite")))]
pub type DbPool = sqlx::PgPool;

#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
pub type DbPool = sqlx::SqlitePool;

#[cfg(all(feature = "sqlite", feature = "postgres"))]
pub type DbPool = sqlx::PgPool; // prefer postgres when both enabled

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<Config>,
    pub db: DbPool,
    pub login_attempts: Arc<LoginAttempts>,
    /// Backend penyimpanan byte file (lokal/S3) — dibangun dari
    /// `config.storage_backend`; lihat `files::storage_backend`.
    pub storage: Arc<dyn crate::files::storage_backend::StorageBackend>,
}

impl AppState {
    pub fn new(config: Arc<Config>, db: DbPool) -> Self {
        let storage = crate::files::storage_backend::build_backend(config.as_ref());
        Self {
            config,
            db,
            login_attempts: Arc::new(LoginAttempts::new()),
            storage,
        }
    }
}
