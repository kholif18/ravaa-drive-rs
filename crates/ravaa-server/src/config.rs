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

/// Backend penyimpanan byte file (`STORAGE_BACKEND`):
/// `Local` = filesystem seperti semula (default, semua lokasi storage
/// terdaftar adalah direktori disk); `S3` = lokasi default diarahkan ke
/// bucket S3-compatible (butuh build `--features s3`), lokasi kustom
/// terdaftar tetap disk lokal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StorageBackendKind {
    #[default]
    Local,
    S3,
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
    /// Override flag `Secure` cookie sesi dari env `COOKIE_SECURE`
    /// (`true`/`false`); `None` = perilaku default (header
    /// `x-forwarded-proto`, lalu mode production). Untuk akses HTTP LAN
    /// polos di production set `COOKIE_SECURE=false` — tanpa itu browser
    /// tak mengirim cookie sesi sama sekali. Lewat tunnel HTTPS
    /// biarkan kosong (otomatis Secure dari forwarded proto).
    pub cookie_secure_override: Option<bool>,
    /// Batas body request (mirip `proxyClientMaxBodySize: 10gb` Next lama).
    pub max_body_size: usize,
    /// Database pool max connections
    pub db_max_connections: u32,
    /// Backend byte file — lihat [`StorageBackendKind`].
    pub storage_backend: StorageBackendKind,
    /// Bucket S3 (wajib bila `storage_backend == S3`).
    pub s3_bucket: Option<String>,
    /// Region S3 (default `us-east-1`; MinIO mengabaikannya).
    pub s3_region: String,
    /// Endpoint S3 kustom (MinIO/self-hosted); `None` = AWS default.
    pub s3_endpoint: Option<String>,
    /// Kredensial statis S3 eksplisit; `None` = rantai bawaan SDK
    /// (env AWS_ACCESS_KEY_ID/AWS_SECRET_ACCESS_KEY, shared config, …).
    pub s3_access_key_id: Option<String>,
    pub s3_secret_access_key: Option<String>,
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
            cookie_secure_override: None,
            storage_backend: StorageBackendKind::Local,
            s3_bucket: None,
            s3_region: "us-east-1".to_string(),
            s3_endpoint: None,
            s3_access_key_id: None,
            s3_secret_access_key: None,
        }
    }
}

fn env_or(key: &str, default: &str) -> String {
    std::env::var(key).unwrap_or_else(|_| default.to_string())
}

/// Nilai env opsional: tidak diset / string kosong → `None`.
fn env_opt(key: &str) -> Option<String> {
    std::env::var(key).ok().filter(|s| !s.trim().is_empty())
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
        if is_production && matches!(cors_origins, CorsOrigins::Any) {
            tracing::warn!(
                "ALLOWED_CORS_ORIGINS=* di production — API menerima panggilan lintas origin \
                 mana pun; set origin eksplisit (mis. https://drive.example.com) di .env"
            );
        }

        let cookie_secure_override = match env_opt("COOKIE_SECURE") {
            None => None,
            Some(s) => match s.trim().to_ascii_lowercase().as_str() {
                "true" | "1" | "yes" => Some(true),
                "false" | "0" | "no" => Some(false),
                other => bail!("COOKIE_SECURE must be true/false, got '{other}'"),
            },
        };

        let max_body_size = env_or("MAX_BODY_SIZE", "107374182400") // 100 GiB (safety valve per-request; batas nyata = kuota user + disk)
            .parse()
            .context("MAX_BODY_SIZE must be a number (bytes)")?;

        let db_max_connections = env_or("DB_MAX_CONNECTIONS", "10")
            .parse()
            .context("DB_MAX_CONNECTIONS must be a number")?;

        // Backend penyimpanan byte: gagal cepat di startup bila salah
        // konfigurasi (fitur `s3` tidak ter-build / bucket kosong),
        // bukan error per-request di tengah jalan.
        let storage_backend_raw = env_or("STORAGE_BACKEND", "local");
        let storage_backend = match storage_backend_raw.trim().to_ascii_lowercase().as_str() {
            "local" => StorageBackendKind::Local,
            "s3" => {
                #[cfg(feature = "s3")]
                {
                    StorageBackendKind::S3
                }
                #[cfg(not(feature = "s3"))]
                {
                    bail!(
                        "STORAGE_BACKEND=s3 but this binary was built without the `s3` feature \
                         (rebuild with --features s3)"
                    )
                }
            }
            other => bail!("STORAGE_BACKEND must be 'local' or 's3', got '{other}'"),
        };
        let s3_bucket = env_opt("S3_BUCKET");
        if storage_backend == StorageBackendKind::S3 && s3_bucket.is_none() {
            bail!("S3_BUCKET must be set when STORAGE_BACKEND=s3");
        }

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
            cookie_secure_override,
            max_body_size,
            db_max_connections,
            storage_backend,
            s3_bucket,
            s3_region: env_or("S3_REGION", "us-east-1"),
            s3_endpoint: env_opt("S3_ENDPOINT"),
            s3_access_key_id: env_opt("S3_ACCESS_KEY_ID"),
            s3_secret_access_key: env_opt("S3_SECRET_ACCESS_KEY"),
        })
    }

    /// Flag `Secure` pada cookie — mirror `isSecureRequest` (lib/cookie.ts):
    /// x-forwarded-proto https → true; http → false; tanpa header → production.
    pub fn cookie_secure(&self, forwarded_proto: Option<&str>) -> bool {
        if let Some(v) = self.cookie_secure_override {
            return v;
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    const KEYS: &[&str] = &[
        "JWT_SECRET",
        "APP_ENV",
        "DATABASE_URL",
        "PORT",
        "TRASH_RETENTION_DAYS",
        "MAX_LOGIN_ATTEMPTS",
        "LOGIN_LOCKOUT_MINUTES",
        "ALLOWED_CORS_ORIGINS",
        "MAX_BODY_SIZE",
        "DB_MAX_CONNECTIONS",
        "STORAGE_BACKEND",
        "S3_BUCKET",
        "S3_REGION",
        "S3_ENDPOINT",
        "S3_ACCESS_KEY_ID",
        "S3_SECRET_ACCESS_KEY",
        "UPLOAD_DIR",
        "STATIC_DIR",
    ];

    /// Simpan env lama, terapkan `pairs` (None = hapus), kembalikan
    /// penanda restore. Env yang sudah ter-set menang atas `.env`
    /// (dotenvy tidak menimpa), jadi hasil deterministik di mesin dev.
    fn apply_env(pairs: &[(&str, Option<&str>)]) -> Vec<(&'static str, Option<String>)> {
        let mut saved: Vec<(&'static str, Option<String>)> =
            KEYS.iter().map(|k| (*k, std::env::var(k).ok())).collect();
        saved.dedup_by(|a, b| a.0 == b.0);
        for (k, v) in pairs {
            match v {
                Some(val) => std::env::set_var(k, val),
                None => std::env::remove_var(k),
            }
        }
        saved
    }

    fn restore_env(saved: Vec<(&'static str, Option<String>)>) {
        for (k, v) in saved {
            match v {
                Some(val) => std::env::set_var(k, val),
                None => std::env::remove_var(k),
            }
        }
    }

    fn base_env() -> Vec<(&'static str, Option<&'static str>)> {
        // Nilai eksplisit (bukan hapus) agar deterministik terhadap
        // `.env` dev yang dimuat dotenvy di dalam from_env — dotenvy
        // tidak menimpa variabel yang sudah ter-set (termasuk kosong).
        vec![
            ("JWT_SECRET", Some("01234567890123456789012345678901")),
            ("APP_ENV", Some("development")),
            ("DATABASE_URL", Some("file:./test-config.db")),
            ("PORT", Some("2713")),
            ("TRASH_RETENTION_DAYS", Some("30")),
            ("MAX_LOGIN_ATTEMPTS", Some("5")),
            ("LOGIN_LOCKOUT_MINUTES", Some("15")),
            ("ALLOWED_CORS_ORIGINS", Some("*")),
            ("MAX_BODY_SIZE", Some("107374182400")),
            ("DB_MAX_CONNECTIONS", Some("10")),
            ("STORAGE_BACKEND", Some("local")),
            ("S3_BUCKET", Some("")),
            ("S3_REGION", Some("us-east-1")),
            ("S3_ENDPOINT", Some("")),
            ("S3_ACCESS_KEY_ID", Some("")),
            ("S3_SECRET_ACCESS_KEY", Some("")),
        ]
    }

    #[test]
    fn from_env_parsing_and_validation() {
        let saved = apply_env(&base_env());
        let cfg = Config::from_env().expect("from_env dasar");
        assert_eq!(cfg.port, 2713);
        assert_eq!(cfg.trash_retention_days, 30);
        assert_eq!(cfg.max_login_attempts, 5);
        assert_eq!(cfg.login_lockout_minutes, 15);
        assert_eq!(cfg.max_body_size, 107_374_182_400);
        assert_eq!(cfg.db_max_connections, 10);
        assert!(!cfg.is_production);
        assert_eq!(cfg.storage_backend, StorageBackendKind::Local);
        assert_eq!(cfg.s3_region, "us-east-1");
        assert!(cfg.s3_bucket.is_none());
        assert!(matches!(cfg.cors_origins, CorsOrigins::Any));
        assert!(cfg.database_path.ends_with("test-config.db"));
        restore_env(saved);

        // CORS list + nilai numerik eksplisit + sqlite: prefix + path absolut.
        let mut pairs = base_env();
        pairs.push((
            "ALLOWED_CORS_ORIGINS",
            Some("https://a.example, https://b.example"),
        ));
        pairs.push(("MAX_BODY_SIZE", Some("2048")));
        pairs.push(("DATABASE_URL", Some("sqlite:/abs/path.db")));
        pairs.push(("PORT", Some("9999")));
        let saved = apply_env(&pairs);
        let cfg = Config::from_env().expect("from_env cors");
        assert_eq!(cfg.port, 9999);
        assert_eq!(cfg.max_body_size, 2048);
        assert_eq!(cfg.database_path, PathBuf::from("/abs/path.db"));
        match &cfg.cors_origins {
            CorsOrigins::List(v) => assert_eq!(
                v,
                &vec![
                    "https://a.example".to_string(),
                    "https://b.example".to_string()
                ]
            ),
            CorsOrigins::Any => panic!("harusnya List"),
        }
        restore_env(saved);

        // CORS string kosong → Any
        let mut pairs = base_env();
        pairs.push(("ALLOWED_CORS_ORIGINS", Some("")));
        let saved = apply_env(&pairs);
        let cfg = Config::from_env().expect("from_env cors kosong");
        assert!(matches!(cfg.cors_origins, CorsOrigins::Any));
        restore_env(saved);

        // ── Validasi (masih satu test: manipulasi env global tidak
        // boleh balapan dengan test paralel lain) ──
        // Production tanpa JWT_SECRET → gagal (string kosong: dotenvy
        // di from_env tidak akan mengisinya dari `.env`).
        let mut pairs = base_env();
        pairs.push(("APP_ENV", Some("production")));
        pairs.push(("JWT_SECRET", Some("")));
        let saved = apply_env(&pairs);
        let err = Config::from_env().expect_err("production tanpa secret harus gagal");
        assert!(
            format!("{err}").contains("JWT_SECRET must be set in production"),
            "{err}"
        );
        restore_env(saved);

        // Production dengan secret pendek → gagal
        let mut pairs = base_env();
        pairs.push(("APP_ENV", Some("production")));
        pairs.push(("JWT_SECRET", Some("pendek")));
        let saved = apply_env(&pairs);
        let err = Config::from_env().expect_err("secret pendek harus gagal");
        assert!(format!("{err}").contains("at least 32 characters"), "{err}");
        restore_env(saved);

        // Angka tidak valid
        for (key, needle) in [
            (
                "TRASH_RETENTION_DAYS",
                "TRASH_RETENTION_DAYS must be a number",
            ),
            ("MAX_LOGIN_ATTEMPTS", "must be a number"),
            ("LOGIN_LOCKOUT_MINUTES", "must be a number"),
            ("MAX_BODY_SIZE", "must be a number"),
            ("DB_MAX_CONNECTIONS", "must be a number"),
            ("PORT", "PORT must be a number"),
        ] {
            let leak: &'static str = Box::leak(key.to_string().into_boxed_str());
            let mut pairs = base_env();
            pairs.push((leak, Some("bukan-angka")));
            let saved = apply_env(&pairs);
            let err = Config::from_env().expect_err("angka invalid harus gagal");
            assert!(format!("{err}").contains(needle), "{key}: {err}");
            restore_env(saved);
        }

        // STORAGE_BACKEND tak dikenal
        let mut pairs = base_env();
        pairs.push(("STORAGE_BACKEND", Some("banana")));
        let saved = apply_env(&pairs);
        let err = Config::from_env().expect_err("backend tak dikenal harus gagal");
        assert!(
            format!("{err}").contains("must be 'local' or 's3'"),
            "{err}"
        );
        restore_env(saved);

        // STORAGE_BACKEND=s3: pesan tergantung feature build
        let mut pairs = base_env();
        pairs.push(("STORAGE_BACKEND", Some(" S3 ")));
        let saved = apply_env(&pairs);
        let err = Config::from_env().expect_err("s3 tanpa bucket/fitur harus gagal");
        let msg = format!("{err}");
        #[cfg(feature = "s3")]
        assert!(msg.contains("S3_BUCKET must be set"), "{msg}");
        #[cfg(not(feature = "s3"))]
        assert!(msg.contains("built without the `s3` feature"), "{msg}");
        restore_env(saved);

        // COOKIE_SECURE override: production + LAN HTTP polos.
        let mut pairs = base_env();
        pairs.push(("APP_ENV", Some("production")));
        pairs.push(("COOKIE_SECURE", Some("false")));
        let saved = apply_env(&pairs);
        let cfg = Config::from_env().expect("from_env cookie_secure=false");
        assert_eq!(cfg.cookie_secure_override, Some(false));
        assert!(
            !cfg.cookie_secure(None),
            "override false menang atas production"
        );
        assert!(
            !cfg.cookie_secure(Some("https")),
            "override false menang atas forwarded"
        );
        restore_env(saved);

        let mut pairs = base_env();
        pairs.push(("APP_ENV", Some("production")));
        pairs.push(("COOKIE_SECURE", Some("true")));
        let saved = apply_env(&pairs);
        let cfg = Config::from_env().expect("from_env cookie_secure=true");
        assert_eq!(cfg.cookie_secure_override, Some(true));
        assert!(
            cfg.cookie_secure(Some("http")),
            "override true menang atas forwarded http"
        );
        restore_env(saved);

        let mut pairs = base_env();
        pairs.push(("COOKIE_SECURE", Some("banana")));
        let saved = apply_env(&pairs);
        let err = Config::from_env().expect_err("COOKIE_SECURE invalid harus gagal");
        assert!(
            format!("{err}").contains("COOKIE_SECURE must be true/false"),
            "{err}"
        );
        restore_env(saved);
    }

    #[test]
    fn cookie_secure_and_backend_flags() {
        let mut cfg = Config::default();
        assert!(!cfg.cookie_secure(Some("http")));
        assert!(cfg.cookie_secure(Some("https")));
        assert!(cfg.cookie_secure(Some("https, http")), "elemen pertama");
        assert!(!cfg.cookie_secure(Some("HTTPSx")), "bukan https persis");
        assert!(!cfg.cookie_secure(None), "dev tanpa header → tidak secure");
        cfg.is_production = true;
        assert!(cfg.cookie_secure(None), "production tanpa header → secure");
        assert!(
            !cfg.cookie_secure(Some("http")),
            "header http menang atas production"
        );
        cfg.cookie_secure_override = Some(false);
        assert!(!cfg.cookie_secure(None), "override false (LAN HTTP polos)");
        assert!(!cfg.cookie_secure(Some("https")), "override false menang");
        cfg.cookie_secure_override = Some(true);
        assert!(cfg.cookie_secure(Some("http")), "override true menang");

        #[cfg(feature = "postgres")]
        {
            assert!(cfg.is_postgres());
            assert!(cfg.is_sqlite(), "feature postgres menyertakan sqlite");
        }
        #[cfg(all(feature = "sqlite", not(feature = "postgres")))]
        {
            assert!(!cfg.is_postgres());
            assert!(cfg.is_sqlite());
        }
    }
}
