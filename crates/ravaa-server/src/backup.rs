//! Subcommand `ravaa-drive backup` — mirror `scripts/backup.ts` lama:
//! snapshot SQLite konsisten (VACUUM INTO — setara *online backup API*
//! better-sqlite3: aman walau server sedang menulis), salin `uploads/`,
//! lalu buang backup lama sehingga tersisa N terbaru (`BACKUP_KEEP`).
//!
//! Pemakaian (env sama dengan script lama):
//! ```text
//! ravaa-drive backup
//!   DATABASE_URL  (default `file:./data/ravaa.db`)
//!   UPLOAD_DIR    (default `./data/uploads`)
//!   BACKUP_DIR    (default `./data/backups`)
//!   BACKUP_KEEP   (default 7, minimum 1)
//! ```
//! Output & format folder (`backup-<ISO UTC tanpa : dan .>`) identik dengan
//! script lama supaya retensi lama tetap terbaca.

use anyhow::{bail, Context};
use std::path::{Path, PathBuf};

/// Baca env (mirror `loadEnv()` + `main()` script lama) lalu jalankan backup.
pub async fn run() -> anyhow::Result<PathBuf> {
    dotenvy::dotenv().ok();

    let raw_db =
        std::env::var("DATABASE_URL").unwrap_or_else(|_| "file:./data/ravaa.db".to_string());
    let db_rel = raw_db.strip_prefix("file:").unwrap_or(&raw_db);
    if db_rel.is_empty() {
        bail!("DATABASE_URL is empty");
    }
    let db_path = PathBuf::from(db_rel);
    let upload_dir =
        PathBuf::from(std::env::var("UPLOAD_DIR").unwrap_or_else(|_| "./data/uploads".to_string()));
    let backup_root =
        PathBuf::from(std::env::var("BACKUP_DIR").unwrap_or_else(|_| "./data/backups".to_string()));
    let keep: usize = std::env::var("BACKUP_KEEP")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(7)
        .max(1);

    // DATABASE_URL PostgreSQL → jalur `pg_dump` (bukan file SQLite).
    if raw_db.starts_with("postgres://") || raw_db.starts_with("postgresql://") {
        return backup_postgres(&raw_db, &upload_dir, &backup_root, keep).await;
    }

    backup(&db_path, &upload_dir, &backup_root, keep).await
}

/// Satu siklus backup. Mengembalikan folder hasil (`<root>/backup-<stamp>`).
pub async fn backup(
    db_path: &Path,
    upload_dir: &Path,
    backup_root: &Path,
    keep: usize,
) -> anyhow::Result<PathBuf> {
    // Stamp ala `new Date().toISOString().replace(/[:.]/g,"-").slice(0,19)`
    // → `YYYY-MM-DDTHH-MM-SS` (UTC).
    let stamp = chrono::Utc::now().format("%Y-%m-%dT%H-%M-%S");
    let dest = backup_root.join(format!("backup-{stamp}"));

    println!("Database   : {}", db_path.display());
    println!("Uploads    : {}", upload_dir.display());
    println!("Destination: {}", dest.display());

    if !db_path.is_file() {
        bail!("Database not found: {}", db_path.display());
    }
    tokio::fs::create_dir_all(&dest)
        .await
        .with_context(|| format!("gagal membuat {}", dest.display()))?;

    // 1. Snapshot konsisten. VACUUM INTO menyalin seluruh isi (termasuk
    //    konten WAL) ke file baru tanpa menyentuh sumber — setara online
    //    backup API. Koneksi dibuka tanpa migrasi: skema ikut apa adanya.
    let db_name = db_path
        .file_name()
        .and_then(|s| s.to_str())
        .context("nama file database tak valid")?;
    let snapshot = dest.join(db_name);
    // Script lama menimpa bila stamp bentrok (run detik sama) — begitu juga
    // di sini: VACUUM INTO menolak target yang sudah ada, jadi hapus dulu.
    let _ = tokio::fs::remove_file(&snapshot).await;

    let pool = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            sqlx::sqlite::SqliteConnectOptions::new()
                .filename(db_path)
                .create_if_missing(false)
                .busy_timeout(std::time::Duration::from_secs(5)),
        )
        .await
        .with_context(|| format!("gagal membuka {}", db_path.display()))?;
    let snapshot_str = snapshot
        .to_str()
        .context("path snapshot tak valid (non-UTF-8)")?;
    sqlx::query("VACUUM INTO ?")
        .bind(snapshot_str)
        .execute(&pool)
        .await
        .context("VACUUM INTO gagal")?;
    drop(pool);
    println!("✓ database snapshot");

    // 2. Salin uploads (boleh belum ada pada instalasi baru → lewati).
    if upload_dir.is_dir() {
        copy_dir(upload_dir, &dest.join("uploads")).await?;
        println!("✓ uploads copied");
    } else {
        println!("⚠ uploads dir not found — skipping");
    }

    // 3. Retensi — sisakan N backup terbaru (urut nama = urut waktu).
    prune_old_backups(backup_root, keep).await?;

    println!(
        "\nBackup selesai: {} (keeping {keep} latest)",
        dest.display()
    );
    Ok(dest)
}

/// Backup PostgreSQL: `pg_dump` (plain SQL) + salin uploads + retensi.
/// Format folder sama dengan jalur SQLite (`backup-<stamp>`) supaya retensi
/// lama tetap terbaca.
async fn backup_postgres(
    database_url: &str,
    upload_dir: &Path,
    backup_root: &Path,
    keep: usize,
) -> anyhow::Result<PathBuf> {
    let stamp = chrono::Utc::now().format("%Y-%m-%dT%H-%M-%S");
    let dest = backup_root.join(format!("backup-{stamp}"));

    println!("Database   : postgresql (pg_dump)");
    println!("Uploads    : {}", upload_dir.display());
    println!("Destination: {}", dest.display());

    tokio::fs::create_dir_all(&dest)
        .await
        .with_context(|| format!("gagal membuat {}", dest.display()))?;

    let snapshot = dest.join("ravaa.sql");
    let out = tokio::process::Command::new("pg_dump")
        .arg("--no-owner")
        .arg("--no-privileges")
        .arg("-f")
        .arg(&snapshot)
        .arg(database_url)
        .output()
        .await
        .context("gagal menjalankan pg_dump (apakah terpasang?)")?;
    if !out.status.success() {
        bail!(
            "pg_dump gagal: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    println!("✓ database snapshot (pg_dump)");

    if upload_dir.is_dir() {
        copy_dir(upload_dir, &dest.join("uploads")).await?;
        println!("✓ uploads copied");
    } else {
        println!("⚠ uploads dir not found — skipping");
    }

    prune_old_backups(backup_root, keep).await?;

    println!(
        "\nBackup selesai: {} (keeping {keep} latest)",
        dest.display()
    );
    Ok(dest)
}

/// Retensi: sisakan N backup terbaru (urut nama = urut waktu).
async fn prune_old_backups(backup_root: &Path, keep: usize) -> anyhow::Result<()> {
    let mut backups: Vec<String> = Vec::new();
    let mut entries = tokio::fs::read_dir(backup_root)
        .await
        .with_context(|| format!("gagal membaca {}", backup_root.display()))?;
    while let Some(entry) = entries.next_entry().await? {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("backup-") {
            backups.push(name);
        }
    }
    backups.sort();
    let stale = backups.len().saturating_sub(keep);
    for old in backups.into_iter().take(stale) {
        tokio::fs::remove_dir_all(backup_root.join(&old))
            .await
            .with_context(|| format!("gagal membuang {old}"))?;
        println!("  pruned old backup: {old}");
    }
    Ok(())
}

/// Salin direktori rekursif (mirror `fs.cp(..., { recursive: true })`).
async fn copy_dir(src: &Path, dst: &Path) -> anyhow::Result<()> {
    tokio::fs::create_dir_all(dst).await?;
    let mut entries = tokio::fs::read_dir(src).await?;
    while let Some(entry) = entries.next_entry().await? {
        let to = dst.join(entry.file_name());
        if entry.file_type().await?.is_dir() {
            Box::pin(copy_dir(&entry.path(), &to)).await?;
        } else {
            tokio::fs::copy(entry.path(), &to)
                .await
                .with_context(|| format!("gagal menyalin {}", entry.path().display()))?;
        }
    }
    Ok(())
}
