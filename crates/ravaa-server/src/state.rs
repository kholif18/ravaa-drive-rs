//! State aplikasi: config, pool DB, dan penyimpanan lockout login (in-memory).

use crate::auth::LoginAttempts;
use crate::config::Config;
use std::sync::Arc;

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<Config>,
    pub db: sqlx::SqlitePool,
    pub login_attempts: Arc<LoginAttempts>,
}

impl AppState {
    pub fn new(config: Arc<Config>, db: sqlx::SqlitePool) -> Self {
        Self {
            config,
            db,
            login_attempts: Arc::new(LoginAttempts::new()),
        }
    }
}
