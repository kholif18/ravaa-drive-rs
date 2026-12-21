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
