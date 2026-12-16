//! Konfigurasi dari environment — nama variatif kompatibel dengan setup
//! Docker/systemd lama (JWT_SECRET, DATABASE_URL, UPLOAD_DIR, PORT, dst).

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
    /// Path file SQLite (didukung: `file:./data/ravaa.db`, `/abs/path.db`, `./x.db`).
    pub database_path: PathBuf,
    pub upload_dir: PathBuf,
    /// Direktori hasil build frontend (SPA statis).
    pub static_dir: PathBuf,
    pub port: u16,
    pub is_production: bool,
    /// Public URL (share links, dll.) — dipakai Fase 2.
    #[allow(dead_code)]
    pub app_url: Option<String>,
    /// Retensi trash dalam hari — dipakai Fase 1 berikutnya (lazy purge).
    #[allow(dead_code)]
    pub trash_retention_days: i64,
    pub max_login_attempts: u32,
    pub login_lockout_minutes: i64,
    pub cors_origins: CorsOrigins,
    /// Batas body request (mirip `proxyClientMaxBodySize: 10gb` Next lama).
    pub max_body_size: usize,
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

        let raw_db = env_or("DATABASE_URL", "file:./data/ravaa.db");
        let database_path = PathBuf::from(raw_db.strip_prefix("file:").unwrap_or(&raw_db));
        if raw_db.strip_prefix("file:").unwrap_or(&raw_db).is_empty() {
            bail!("DATABASE_URL is empty");
        }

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

        let max_body_size = env_or("MAX_BODY_SIZE", "10737418240") // 10 GiB
            .parse()
            .context("MAX_BODY_SIZE must be a number (bytes)")?;

        Ok(Self {
            jwt_secret,
            database_path,
            upload_dir: PathBuf::from(env_or("UPLOAD_DIR", "./data/uploads")),
            static_dir: PathBuf::from(env_or("STATIC_DIR", "./frontend/dist")),
            port: env_or("PORT", "2713")
                .parse()
                .context("PORT must be a number")?,
            is_production,
            app_url: std::env::var("APP_URL").ok().filter(|s| !s.is_empty()),
            trash_retention_days,
            max_login_attempts,
            login_lockout_minutes,
            cors_origins,
            max_body_size,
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
}
