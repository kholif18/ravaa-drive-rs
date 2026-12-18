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
