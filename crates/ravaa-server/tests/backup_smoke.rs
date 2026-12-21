#![cfg(not(feature = "postgres"))]
//! Integration test Fase 3: subcommand `backup` — snapshot SQLite konsisten
//! (`VACUUM INTO`, setara online backup API script lama), salin uploads,
//! retensi N terbaru, jalur "uploads tak ada" dan "DB tak ada".

use ravaa_server::backup;
use std::path::{Path, PathBuf};

fn temp_root(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("ravaa-backup-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    root
}

/// DB sumber berisi satu baris — tanpa migrasi, skema bebas.
async fn make_db(path: &Path) {
    let pool = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            sqlx::sqlite::SqliteConnectOptions::new()
                .filename(path)
                .create_if_missing(true),
        )
        .await
        .unwrap();
    sqlx::query("CREATE TABLE Note (id TEXT PRIMARY KEY, body TEXT)")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO Note (id, body) VALUES ('n1', 'halo backup')")
        .execute(&pool)
        .await
        .unwrap();
    pool.close().await;
}

#[tokio::test]
async fn backup_flow() {
    let root = temp_root("flow");
    let db = root.join("db/ravaa.db");
    std::fs::create_dir_all(db.parent().unwrap()).unwrap();
    make_db(&db).await;

    let uploads = root.join("uploads");
    std::fs::create_dir_all(uploads.join("u1")).unwrap();
    std::fs::write(uploads.join("u1/doc.txt"), "isi file").unwrap();

    let backups = root.join("backups");

    // 1. Snapshot ada, berisi baris yang sama, uploads ikut tersalin.
    let dest = backup::backup(&db, &uploads, &backups, 7).await.unwrap();
    assert!(dest.starts_with(&backups));
    let snapshot = dest.join("ravaa.db");
    assert!(snapshot.is_file(), "snapshot DB harus ada");
    let pool = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            sqlx::sqlite::SqliteConnectOptions::new()
                .filename(&snapshot)
                .read_only(true),
        )
        .await
        .unwrap();
    let row: (String,) = sqlx::query_as("SELECT body FROM Note WHERE id = 'n1'")
        .fetch_one(&pool)
        .await
        .unwrap();
    pool.close().await;
    assert_eq!(row.0, "halo backup");
    assert_eq!(
        std::fs::read_to_string(dest.join("uploads/u1/doc.txt")).unwrap(),
        "isi file"
    );

    // 2. Retensi: 3 backup lama palsu + satu run (keep=3) → sisa 3 terbaru
    //    dan yang terbuang yang paling tua. (Stamp bisa sama dengan run 1
    //    bila detiknya sama — jalur target-dihapus-dulu, tetap aman.)
    for name in [
        "backup-2020-01-01T00-00-00",
        "backup-2021-01-01T00-00-00",
        "backup-2022-01-01T00-00-00",
    ] {
        std::fs::create_dir_all(backups.join(name)).unwrap();
    }
    backup::backup(&db, &uploads, &backups, 3).await.unwrap();
    let names: Vec<String> = std::fs::read_dir(&backups)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("backup-"))
        .collect();
    assert_eq!(names.len(), 3, "keep=3 → sisa 3: {names:?}");
    assert!(
        !names.iter().any(|n| n == "backup-2020-01-01T00-00-00"),
        "backup terlama harus terbuang: {names:?}"
    );
    assert!(
        names.iter().any(|n| n == "backup-2022-01-01T00-00-00"),
        "backup lama terbaru tetap ada: {names:?}"
    );

    // 3. Uploads tak ada (instalasi baru) → tetap jalan, tanpa folder uploads.
    let root2 = temp_root("noupload");
    let db2 = root2.join("db/ravaa.db");
    std::fs::create_dir_all(db2.parent().unwrap()).unwrap();
    make_db(&db2).await;
    let dest2 = backup::backup(&db2, &root2.join("tak-ada"), &root2.join("backups"), 7)
        .await
        .unwrap();
    assert!(dest2.join("ravaa.db").is_file());
    assert!(!dest2.join("uploads").exists());

    // 4. DB tak ada → error jelas, file nyasar tak dibuat.
    let missing = root2.join("hilang.db");
    let err = backup::backup(&missing, &root2.join("tak-ada"), &root2.join("backups"), 7)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("Database not found"), "{err:#}");
    assert!(!missing.exists());

    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&root2);
}

/// Cakupan `backup::run()` (parsing env + dispatch PostgreSQL) dan retensi
/// tepi yang belum teruji `backup_flow`:
/// - run() SQLite dari env → dest di BACKUP_DIR, snapshot berisi baris;
/// - run() DATABASE_URL kosong setelah prefix `file:` → error jelas;
/// - run() PostgreSQL → jalur pg_dump (absen/gagal = error "pg_dump");
/// - prune: direktori non-`backup-` awet; nama `backup-*` berupa FILE
///   membuat prune gagal dengan konteks "gagal membuang";
/// - snapshot dari DB WAL dengan baris yang belum ter-checkpoint ikut
///   terbawa (VACUUM INTO melihat isi WAL).
///
/// `run()` membaca env proses — test ini satu-satunya di binary ini yang
/// menyentuh env, dan env dibersihkan di akhir.
#[tokio::test]
async fn backup_run_env_and_prune_edges() {
    let root = temp_root("runenv");
    let db = root.join("db/ravaa.db");
    std::fs::create_dir_all(db.parent().unwrap()).unwrap();
    make_db(&db).await;
    let uploads = root.join("uploads");
    std::fs::create_dir_all(&uploads).unwrap();
    std::fs::write(uploads.join("a.txt"), "isi").unwrap();
    let backups = root.join("backups");

    // 1. run() via env (SQLite).
    std::env::set_var("DATABASE_URL", format!("file:{}", db.display()));
    std::env::set_var("UPLOAD_DIR", uploads.display().to_string());
    std::env::set_var("BACKUP_DIR", backups.display().to_string());
    std::env::set_var("BACKUP_KEEP", "2");
    let dest = backup::run().await.expect("run() sqlite");
    assert!(dest.starts_with(&backups), "dest di BACKUP_DIR: {dest:?}");
    assert!(dest.join("ravaa.db").is_file());
    assert!(dest.join("uploads/a.txt").is_file());

    // 2. DATABASE_URL = "file:" (kosong setelah prefix) → error.
    std::env::set_var("DATABASE_URL", "file:");
    let err = backup::run().await.unwrap_err();
    assert!(err.to_string().contains("DATABASE_URL is empty"), "{err:#}");

    // 3. PostgreSQL → pg_dump: absen di PATH atau gagal konek — keduanya
    //    error berkonteks pg_dump (folder dest sudah terbuat).
    std::env::set_var("DATABASE_URL", "postgresql://u:p@127.0.0.1:1/db");
    let err = backup::run().await.unwrap_err();
    assert!(err.to_string().contains("pg_dump"), "{err:#}");

    // Bersihkan env agar tak bocor ke test lain dalam proses yang sama.
    for k in ["DATABASE_URL", "UPLOAD_DIR", "BACKUP_DIR", "BACKUP_KEEP"] {
        std::env::remove_var(k);
    }

    // 4. Prune: folder non-backup awet; file bernama backup-* (bukan dir)
    //    membuat remove_dir_all gagal → error konteks. Nama "backup-0000"
    //    terurut paling tua sehingga giliran terbuangnya pertama.
    std::fs::create_dir_all(backups.join("jangan-sentuh")).unwrap();
    std::fs::write(backups.join("backup-0000-stray"), "bukan direktori").unwrap();
    let err = backup::backup(&db, &uploads, &backups, 1)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("gagal membuang"), "{err:#}");
    assert!(backups.join("jangan-sentuh").exists(), "non-backup awet");

    // 5. WAL belum checkpoint: pool sumber tetap terbuka saat backup —
    //    VACUUM INTO harus melihat baris yang hanya ada di -wal.
    let root2 = temp_root("wal");
    let db2 = root2.join("db/ravaa.db");
    std::fs::create_dir_all(db2.parent().unwrap()).unwrap();
    let pool = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            sqlx::sqlite::SqliteConnectOptions::new()
                .filename(&db2)
                .create_if_missing(true)
                .journal_mode(sqlx::sqlite::SqliteJournalMode::Wal),
        )
        .await
        .unwrap();
    sqlx::query("CREATE TABLE Note (id TEXT PRIMARY KEY, body TEXT)")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO Note (id, body) VALUES ('w1', 'dari wal')")
        .execute(&pool)
        .await
        .unwrap();
    // Sengaja TIDAK menutup pool / checkpoint sebelum backup.
    let dest2 = backup::backup(&db2, &root2.join("tak-ada"), &root2.join("backups"), 7)
        .await
        .unwrap();
    pool.close().await;
    let snap = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            sqlx::sqlite::SqliteConnectOptions::new()
                .filename(dest2.join("ravaa.db"))
                .read_only(true),
        )
        .await
        .unwrap();
    let row: (String,) = sqlx::query_as("SELECT body FROM Note WHERE id = 'w1'")
        .fetch_one(&snap)
        .await
        .unwrap();
    snap.close().await;
    assert_eq!(row.0, "dari wal", "baris WAL ikut snapshot");

    // 6. Symlink rusak di uploads → salin gagal dengan konteks.
    #[cfg(unix)]
    {
        let root3 = temp_root("badlink");
        let db3 = root3.join("ravaa.db");
        make_db(&db3).await;
        let up3 = root3.join("uploads");
        std::fs::create_dir_all(&up3).unwrap();
        std::os::unix::fs::symlink("/tidak/ada/di-mana-mana", up3.join("putus")).unwrap();
        let err = backup::backup(&db3, &up3, &root3.join("backups"), 7)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("gagal menyalin"), "{err:#}");
        let _ = std::fs::remove_dir_all(&root3);
    }

    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&root2);
}
