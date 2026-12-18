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
}

impl AppState {
    pub fn new(config: Arc<Config>, db: DbPool) -> Self {
        Self {
            config,
            db,
            login_attempts: Arc::new(LoginAttempts::new()),
        }
    }
}
