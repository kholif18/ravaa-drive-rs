//! ravaa-drive — binary server: konfigurasi, DB, lalu sajikan `build_app`.

use ravaa_server::{build_app, config::Config, db, state::AppState};
use std::sync::Arc;

/// Allocator hemat RAM (pola OxiCloud — pasang MIMALLOC_PURGE_DELAY=0 di
/// environment proses untuk RSS idle minimum; lihat .env.example).
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // Subcommand `backup` — snapshot DB + salin uploads + retensi N terbaru
    // (mirror `scripts/backup.ts` lama). Tanpa server, tanpa config penuh.
    if std::env::args().nth(1).as_deref() == Some("backup") {
        if let Err(err) = ravaa_server::backup::run().await {
            eprintln!("Backup gagal: {err:#}");
            std::process::exit(1);
        }
        return Ok(());
    }

    // Subcommand `migrate-to-postgres` — migrate SQLite data to PostgreSQL
    if std::env::args().nth(1).as_deref() == Some("migrate-to-postgres") {
        if let Err(err) = ravaa_server::migrate::run_migrate().await {
            eprintln!("Migrasi gagal: {err:#}");
            std::process::exit(1);
        }
        return Ok(());
    }

    // Subcommand `create-admin` / `create-user` — bootstrap akun pertama
    // tanpa endpoint register publik (sengaja tak ada rute HTTP untuk ini).
    // Pakai: ravaa-drive create-admin <email> <password> [nama] [--role=admin|user]
    // Email yang sudah ada → password & role diperbarui (reset darurat).
    if matches!(
        std::env::args().nth(1).as_deref(),
        Some("create-admin" | "create-user")
    ) {
        if let Err(err) = run_create_user().await {
            eprintln!("Gagal membuat pengguna: {err:#}");
            std::process::exit(1);
        }
        return Ok(());
    }

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,tower_http=info".into()),
        )
        .init();

    let config = Arc::new(Config::from_env()?);

    // Prefer postgres when both features are enabled (explicit user choice)
    #[cfg(all(feature = "postgres", feature = "sqlite"))]
    let pool = db::postgres::connect(&config.database_url, config.db_max_connections).await?;

    #[cfg(all(feature = "sqlite", not(feature = "postgres")))]
    let pool = db::sqlite::connect(&config.database_path).await?;

    #[cfg(all(feature = "postgres", not(feature = "sqlite")))]
    let pool = db::postgres::connect(&config.database_url, config.db_max_connections).await?;

    // Migrations are now run inside the connect functions

    let state = AppState::new(config.clone(), pool);

    // Pulihkan state lockout login dari restart sebelumnya (best-effort:
    // gagal memuat tidak boleh menghalangi server menyala).
    if let Err(e) = ravaa_server::auth::load_lockouts(&state).await {
        tracing::warn!(error = %e, "gagal memuat state lockout login dari AppSettings");
    }

    let app = build_app(state);

    let addr = format!("0.0.0.0:{}", config.port);
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    tracing::info!(
        %addr,
        db_url = %config.database_url,
        uploads = %config.upload_dir.display(),
        "ravaa-drive siap menerima koneksi"
    );

    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}

/// Jalankan subcommand `create-admin`/`create-user` (lihat pemanggilan di
/// `main`). Backend mengikuti `DATABASE_URL` persis pola `backup`:
/// `postgres://…` → PostgreSQL (build `--features postgres`), selain itu
/// path file SQLite (prefix `file:`/`sqlite:` dibuang bila ada).
async fn run_create_user() -> anyhow::Result<()> {
    use anyhow::{bail, Context};

    let cmd = std::env::args().nth(1).unwrap_or_default();
    let mut positional: Vec<String> = Vec::new();
    let mut role: Option<String> = None;
    for arg in std::env::args().skip(2) {
        if let Some(r) = arg.strip_prefix("--role=") {
            role = Some(r.to_string());
        } else if arg == "--admin" {
            role = Some("admin".to_string());
        } else if arg.starts_with("--") {
            bail!("opsi tak dikenal: {arg}");
        } else {
            positional.push(arg);
        }
    }
    if positional.is_empty() || positional.len() > 3 {
        bail!("pakai: ravaa-drive {cmd} <email> <password> [nama] [--role=admin|user]");
    }
    let email = positional[0].trim().to_lowercase();
    let password = positional[1].clone();
    let full_name = positional.get(2).cloned();
    if !email.contains('@') || email.len() < 3 {
        bail!("email tidak valid: {email}");
    }
    if password.is_empty() {
        bail!("password kosong");
    }
    if password.len() < 8 {
        eprintln!("peringatan: password kurang dari 8 karakter");
    }
    let role = role.unwrap_or_else(|| {
        if cmd == "create-admin" {
            "admin".to_string()
        } else {
            "user".to_string()
        }
    });
    if role != "admin" && role != "user" {
        bail!("--role harus 'admin' atau 'user', dapat: '{role}'");
    }

    dotenvy::dotenv().ok();
    let raw_url =
        std::env::var("DATABASE_URL").unwrap_or_else(|_| "file:./data/ravaa.db".to_string());
    let hash = bcrypt::hash(&password, 12).context("hash password")?;
    let now = ravaa_server::db::prisma_now();
    let new_id = ravaa_server::util::new_id();
    let limit: i64 = 5_368_709_120;

    #[cfg(feature = "sqlite")]
    #[allow(clippy::too_many_arguments)]
    async fn upsert_sqlite(
        pool: &sqlx::SqlitePool,
        new_id: &str,
        email: &str,
        hash: &str,
        full_name: Option<&str>,
        role: &str,
        limit: i64,
        now: &str,
    ) -> anyhow::Result<(String, bool)> {
        use sqlx::Row;
        let existing = sqlx::query("SELECT id FROM User WHERE email = ?")
            .bind(email)
            .fetch_optional(pool)
            .await?;
        if let Some(r) = existing {
            let id: String = r.get("id");
            sqlx::query(
                "UPDATE User SET password = ?, role = ?, isActive = 1, \
                 fullName = COALESCE(?, fullName), updatedAt = ? WHERE id = ?",
            )
            .bind(hash)
            .bind(role)
            .bind(full_name)
            .bind(now)
            .bind(&id)
            .execute(pool)
            .await?;
            return Ok((id, false));
        }
        sqlx::query(
            "INSERT INTO User (id, email, password, fullName, role, storageLimit, storageUsed, isActive, createdAt, updatedAt) \
             VALUES (?, ?, ?, ?, ?, ?, 0, 1, ?, ?)",
        )
        .bind(new_id)
        .bind(email)
        .bind(hash)
        .bind(full_name)
        .bind(role)
        .bind(limit)
        .bind(now)
        .bind(now)
        .execute(pool)
        .await?;
        Ok((new_id.to_string(), true))
    }

    #[cfg(feature = "postgres")]
    #[allow(clippy::too_many_arguments)]
    async fn upsert_pg(
        pool: &sqlx::PgPool,
        new_id: &str,
        email: &str,
        hash: &str,
        full_name: Option<&str>,
        role: &str,
        limit: i64,
        now: &str,
    ) -> anyhow::Result<(String, bool)> {
        use sqlx::Row;
        let existing = sqlx::query("SELECT \"id\" FROM \"User\" WHERE \"email\" = $1")
            .bind(email)
            .fetch_optional(pool)
            .await?;
        if let Some(r) = existing {
            let id: String = r.get("id");
            sqlx::query(
                "UPDATE \"User\" SET \"password\" = $1, \"role\" = $2, \"isActive\" = true, \
                 \"fullName\" = COALESCE($3, \"fullName\"), \"updatedAt\" = $4::timestamptz WHERE \"id\" = $5",
            )
            .bind(hash)
            .bind(role)
            .bind(full_name)
            .bind(now)
            .bind(&id)
            .execute(pool)
            .await?;
            return Ok((id, false));
        }
        sqlx::query(
            "INSERT INTO \"User\" (\"id\", \"email\", \"password\", \"fullName\", \"role\", \"storageLimit\", \"storageUsed\", \"isActive\", \"createdAt\", \"updatedAt\") \
             VALUES ($1, $2, $3, $4, $5, $6, 0, true, $7::timestamptz, $8::timestamptz)",
        )
        .bind(new_id)
        .bind(email)
        .bind(hash)
        .bind(full_name)
        .bind(role)
        .bind(limit)
        .bind(now)
        .bind(now)
        .execute(pool)
        .await?;
        Ok((new_id.to_string(), true))
    }

    let (user_id, created) = {
        #[cfg(feature = "postgres")]
        {
            if raw_url.starts_with("postgres://") || raw_url.starts_with("postgresql://") {
                let pool = db::postgres::connect(&raw_url, 4).await?;
                upsert_pg(
                    &pool,
                    &new_id,
                    &email,
                    &hash,
                    full_name.as_deref(),
                    &role,
                    limit,
                    &now,
                )
                .await?
            } else {
                let rel = raw_url
                    .strip_prefix("file:")
                    .or_else(|| raw_url.strip_prefix("sqlite:"))
                    .unwrap_or(&raw_url);
                let pool = db::sqlite::connect(std::path::Path::new(rel)).await?;
                upsert_sqlite(
                    &pool,
                    &new_id,
                    &email,
                    &hash,
                    full_name.as_deref(),
                    &role,
                    limit,
                    &now,
                )
                .await?
            }
        }
        #[cfg(not(feature = "postgres"))]
        {
            if raw_url.starts_with("postgres://") || raw_url.starts_with("postgresql://") {
                bail!("DATABASE_URL PostgreSQL membutuhkan build `--features postgres`");
            }
            let rel = raw_url
                .strip_prefix("file:")
                .or_else(|| raw_url.strip_prefix("sqlite:"))
                .unwrap_or(&raw_url);
            let pool = db::sqlite::connect(std::path::Path::new(rel)).await?;
            upsert_sqlite(
                &pool,
                &new_id,
                &email,
                &hash,
                full_name.as_deref(),
                &role,
                limit,
                &now,
            )
            .await?
        }
    };

    println!(
        "Pengguna {}: {} (role={role}, id={user_id})",
        if created { "dibuat" } else { "diperbarui" },
        email
    );
    Ok(())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        use tokio::signal::unix::{signal, SignalKind};
        if let Ok(mut sig) = signal(SignalKind::terminate()) {
            sig.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {}
        _ = terminate => {}
    }
}
