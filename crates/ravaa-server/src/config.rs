//! Konfigurasi dari environment — nama variatif kompatibel dengan setup
//! Docker/systemd lama (JWT_SECRET, DATABASE_URL, UPLOAD_DIR, PORT, dst).
//!
//! DATABASE_URL mendukung:
//! - SQLite: `file:./data/ravaa.db`, `sqlite:./data/ravaa.db`, `/abs/path.db`
//! - PostgreSQL: `postgresql://user:pass@host:5432/dbname`

use anyhow::{bail, Context};
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub enum CorsOrigins {
    Any,
    List(Vec<String>),
}

#[derive(Debug, Clone)]
pub struct Config {
    /// Secret JWT HS256 (sama dengan `lib/secret.ts` lama → sesi lama tetap valid).
    pub jwt_secret: Vec<u8>,
    /// Database URL (SQLite atau PostgreSQL).
    /// SQLite: `file:./data/ravaa.db` atau `sqlite:./data/ravaa.db`
    /// PostgreSQL: `postgresql://user:pass@host:5432/dbname`
    pub database_url: String,
    /// Resolved SQLite path — hanya dibaca build SQLite.
    #[cfg_attr(feature = "postgres", allow(dead_code))]
    pub database_path: PathBuf,
    pub upload_dir: PathBuf,
    /// Direktori hasil build frontend (SPA statis).
    pub static_dir: PathBuf,
    pub port: u16,
    pub is_production: bool,
    /// Retensi trash dalam hari — dipakai lazy purge (`/api/files/trash`).
    pub trash_retention_days: i64,
    pub max_login_attempts: u32,
    pub login_lockout_minutes: i64,
    pub cors_origins: CorsOrigins,
    /// Batas body request (mirip `proxyClientMaxBodySize: 10gb` Next lama).
    pub max_body_size: usize,
    /// Database pool max connections
    pub db_max_connections: u32,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            jwt_secret: b"test-secret-test-secret-test-secret".to_vec(),
            database_url: "file:./test.db".to_string(),
            database_path: PathBuf::from("./test.db"),
            upload_dir: PathBuf::from("./test-uploads"),
            static_dir: PathBuf::from("./test-dist"),
            port: 0,
            is_production: false,
            trash_retention_days: 30,
            max_login_attempts: 5,
            login_lockout_minutes: 15,
            cors_origins: CorsOrigins::Any,
            max_body_size: 1024,
            db_max_connections: 4,
        }
    }
}

fn env_or(key: &str, default: &str) -> String {
    std::env::var(key).unwrap_or_else(|_| default.to_string())
}

impl Config {
    pub fn from_env() -> anyhow::Result<Self> {
        dotenvy::dotenv().ok();

        let is_production = env_or("APP_ENV", "development") == "production";

        // Kompatibel dengan lib/secret.ts: production wajib & >=32 char,
        // development memakai fallback yang sama (dev session lama tetap valid).
        let jwt_secret = match std::env::var("JWT_SECRET") {
            Ok(s) if !s.is_empty() => {
                if is_production && s.len() < 32 {
                    bail!(
                        "JWT_SECRET must be at least 32 characters in production \
                         (use: openssl rand -hex 32)"
                    );
                }
                if s.len() < 32 {
                    tracing::warn!("JWT_SECRET is weak (<32 chars). Use: openssl rand -hex 32");
                }
                s.into_bytes()
            }
            _ if is_production => {
                bail!("JWT_SECRET must be set in production (see .env.example) — refusing to use fallback")
            }
            _ => {
                tracing::warn!("JWT_SECRET not set — using development fallback secret");
                b"ravaa-drive-secret-key".to_vec()
            }
        };

        let database_url = env_or("DATABASE_URL", "file:./data/ravaa.db");

        // Parse SQLite path for backward compatibility
        let db_ref = database_url
            .strip_prefix("file:")
            .or_else(|| database_url.strip_prefix("sqlite:"))
            .unwrap_or(&database_url);
        let database_path = PathBuf::from(db_ref);
        let database_path = if database_path.is_absolute() {
            database_path
        } else {
            std::env::current_dir()
                .context("gagal membaca current working directory")?
                .join(database_path)
        };

        let trash_retention_days = env_or("TRASH_RETENTION_DAYS", "30")
            .parse()
            .context("TRASH_RETENTION_DAYS must be a number")?;
        let max_login_attempts = env_or("MAX_LOGIN_ATTEMPTS", "5")
            .parse()
            .context("MAX_LOGIN_ATTEMPTS must be a number")?;
        let login_lockout_minutes = env_or("LOGIN_LOCKOUT_MINUTES", "15")
            .parse()
            .context("LOGIN_LOCKOUT_MINUTES must be a number")?;

        let cors_origins = match env_or("ALLOWED_CORS_ORIGINS", "*") {
            s if s.trim().is_empty() || s.trim() == "*" => CorsOrigins::Any,
            s => CorsOrigins::List(
                s.split(',')
                    .map(|x| x.trim().to_string())
                    .filter(|x| !x.is_empty())
                    .collect(),
            ),
        };

        let max_body_size = env_or("MAX_BODY_SIZE", "107374182400") // 100 GiB (safety valve per-request; batas nyata = kuota user + disk)
            .parse()
            .context("MAX_BODY_SIZE must be a number (bytes)")?;

        let db_max_connections = env_or("DB_MAX_CONNECTIONS", "10")
            .parse()
            .context("DB_MAX_CONNECTIONS must be a number")?;

        tracing::info!(database_url = %database_url, "Database configuration resolved");

        Ok(Self {
            jwt_secret,
            database_url,
            database_path,
            upload_dir: PathBuf::from(env_or("UPLOAD_DIR", "./data/uploads")),
            static_dir: PathBuf::from(env_or("STATIC_DIR", "./frontend/dist")),
            port: env_or("PORT", "2713")
                .parse()
                .context("PORT must be a number")?,
            is_production,
            trash_retention_days,
            max_login_attempts,
            login_lockout_minutes,
            cors_origins,
            max_body_size,
            db_max_connections,
        })
    }

    /// Flag `Secure` pada cookie — mirror `isSecureRequest` (lib/cookie.ts):
    /// x-forwarded-proto https → true; http → false; tanpa header → production.
    pub fn cookie_secure(&self, forwarded_proto: Option<&str>) -> bool {
        match forwarded_proto {
            Some(p) => p
                .split(',')
                .next()
                .map(|s| s.trim().eq_ignore_ascii_case("https"))
                .unwrap_or(false),
            None => self.is_production,
        }
    }

    /// Check if using PostgreSQL backend (based on feature flag)
    pub fn is_postgres(&self) -> bool {
        #[cfg(feature = "postgres")]
        return true;
        #[cfg(not(feature = "postgres"))]
        return false;
    }

    /// Check if using SQLite backend (based on feature flag)
    pub fn is_sqlite(&self) -> bool {
        #[cfg(feature = "sqlite")]
        return true;
        #[cfg(not(feature = "sqlite"))]
        return false;
    }
}
