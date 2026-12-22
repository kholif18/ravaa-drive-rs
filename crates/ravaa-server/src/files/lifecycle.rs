//! Siklus hidup file/folder — mirror `lib/versions.ts`, `lib/folders.ts`,
//! dan `lib/trash.ts`.
//!
//! Quirk yang dipertahankan:
//! - `prune_old_versions` menghapus **baris dulu, baru bytes**, di dalam
//!   transaksi yang sama dengan insert versi (rollback = bytes hilang);
//! - `cleanTrash` menghapus bytes file dengan lokasi **default** (kolom
//!   `storageLocation` memang tidak di-select di kode lama);
//! - `cleanTrash` menghapus baris folder **tanpa** menyusuri keturunan —
//!   anak/jatuh (SET NULL) mengikuti skema FK persis Prisma.

use sqlx::{Executor, Row, Transaction};

use crate::state::AppState;

pub const MAX_FILE_VERSIONS: i64 = 10;

#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
/// `pruneOldVersions(fileId)` — SQLite implementation (only when postgres not enabled).
pub async fn prune_old_versions(
    state: &AppState,
    conn: &mut Transaction<'_, sqlx::Sqlite>,
    file_id: &str,
) -> Result<u64, sqlx::Error> {
    let rows = conn
        .fetch_all(
            sqlx::query(
                "SELECT id, filePath, storageLocation FROM FileVersion \
                 WHERE fileId = ? ORDER BY createdAt ASC",
            )
            .bind(file_id),
        )
        .await?;

    let len = rows.len() as i64;
    if len <= MAX_FILE_VERSIONS {
        return Ok(0);
    }
    let to_remove = &rows[..(len - MAX_FILE_VERSIONS) as usize];
    let mut removed = 0u64;
    for r in to_remove {
        let id: String = r.try_get(0).ok().unwrap_or_default();
        let path: String = r.try_get(1).ok().unwrap_or_default();
        let loc: Option<String> = r.try_get(2).ok().flatten();
        conn.execute(sqlx::query("DELETE FROM FileVersion WHERE id = ?").bind(&id))
            .await?;
        crate::files::storage::delete_file_bytes(state, &path, loc.as_deref()).await;
        removed += 1;
    }
    Ok(removed)
}

#[cfg(feature = "postgres")]
/// `pruneOldVersions(fileId)` — PostgreSQL implementation (used when postgres enabled, even with sqlite).
pub async fn prune_old_versions(
    state: &AppState,
    conn: &mut Transaction<'_, sqlx::Postgres>,
    file_id: &str,
) -> Result<u64, sqlx::Error> {
    let rows = conn
        .fetch_all(
            sqlx::query(
                "SELECT \"id\", \"filePath\", \"storageLocation\" FROM \"FileVersion\" \
                 WHERE \"fileId\" = $1 ORDER BY \"createdAt\" ASC",
            )
            .bind(file_id),
        )
        .await?;

    let len = rows.len() as i64;
    if len <= MAX_FILE_VERSIONS {
        return Ok(0);
    }
    let to_remove = &rows[..(len - MAX_FILE_VERSIONS) as usize];
    let mut removed = 0u64;
    for r in to_remove {
        let id: String = r.try_get(0).ok().unwrap_or_default();
        let path: String = r.try_get(1).ok().unwrap_or_default();
        let loc: Option<String> = r.try_get(2).ok().flatten();
        conn.execute(sqlx::query("DELETE FROM \"FileVersion\" WHERE \"id\" = $1").bind(&id))
            .await?;
        crate::files::storage::delete_file_bytes(state, &path, loc.as_deref()).await;
        removed += 1;
    }
    Ok(removed)
}

/// `deleteFileAndVersions(fileId, filePath, locationId = null)` — hapus bytes
/// semua versi (dengan lokasi masing-masing) + bytes aktif. Tabel tidak
/// disentuh (FK cascade menanganinya).
pub async fn delete_file_and_versions(
    state: &AppState,
    file_id: &str,
    file_path: &str,
    location_id: Option<&str>,
) {
    if let Ok(rows) = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"filePath\", \"storageLocation\" FROM \"FileVersion\" WHERE \"fileId\" = $1"
    } else {
        "SELECT filePath, storageLocation FROM FileVersion WHERE fileId = ?"
    })
    .bind(file_id)
    .fetch_all(&state.db)
    .await
    {
        for r in rows {
            let path: String = r.get("filePath");
            let loc: Option<String> = r.get("storageLocation");
            crate::files::storage::delete_file_bytes(state, &path, loc.as_deref()).await;
        }
    }
    crate::files::storage::delete_file_bytes(state, file_path, location_id).await;
}

/// `deleteFolderTree(rootIds)` — hapus seluruh pohon: indeks, bytes+versi,
/// Share (file & folder di dalam pohon), baris File, baris Folder.
/// Tanpa transaksi — urutan & kegagalan parsial sama seperti kode lama.
pub async fn delete_folder_tree(state: &AppState, root_ids: &[String]) -> Result<(), sqlx::Error> {
    if root_ids.is_empty() {
        return Ok(());
    }
    let tree = crate::files::permission::collect_folder_tree(state, root_ids).await?;
    let tree_json = serde_json::to_string(&tree).unwrap_or_else(|_| "[]".into());

    let file_rows = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"id\", \"filePath\", \"storageLocation\" FROM \"File\" \
         WHERE \"folderId\" IN (SELECT json_array_elements_text($1::json))"
    } else {
        "SELECT id, filePath, storageLocation FROM File \
         WHERE folderId IN (SELECT value FROM json_each(?))"
    })
    .bind(&tree_json)
    .fetch_all(&state.db)
    .await?;

    let mut file_ids: Vec<String> = Vec::with_capacity(file_rows.len());
    for r in &file_rows {
        file_ids.push(r.get::<String, _>("id"));
    }
    crate::files::content_index::remove_file_content_index_many(state, &file_ids).await;

    for r in &file_rows {
        let id: String = r.get("id");
        let path: String = r.get("filePath");
        let loc: Option<String> = r.get("storageLocation");
        delete_file_and_versions(state, &id, &path, loc.as_deref()).await;
    }

    // Share: semua baris yang menunjuk file/folder di dalam pohon.
    let file_json = serde_json::to_string(&file_ids).unwrap_or_else(|_| "[]".into());
    sqlx::query(if cfg!(feature = "postgres") {
        "DELETE FROM \"Share\" WHERE \
           (\"shareableType\" = 'file' AND \"shareableId\" IN (SELECT json_array_elements_text($1::json))) OR \
           (\"shareableType\" = 'folder' AND \"shareableId\" IN (SELECT json_array_elements_text($2::json)))"
    } else {
        "DELETE FROM Share WHERE \
           (shareableType = 'file' AND shareableId IN (SELECT value FROM json_each(?))) OR \
           (shareableType = 'folder' AND shareableId IN (SELECT value FROM json_each(?)))"
    })
    .bind(&file_json)
    .bind(&tree_json)
    .execute(&state.db)
    .await?;

    sqlx::query(if cfg!(feature = "postgres") {
        "DELETE FROM \"File\" WHERE \"folderId\" IN (SELECT json_array_elements_text($1::json))"
    } else {
        "DELETE FROM File WHERE folderId IN (SELECT value FROM json_each(?))"
    })
    .bind(&tree_json)
    .execute(&state.db)
    .await?;
    sqlx::query(if cfg!(feature = "postgres") {
        "DELETE FROM \"Folder\" WHERE \"id\" IN (SELECT json_array_elements_text($1::json))"
    } else {
        "DELETE FROM Folder WHERE id IN (SELECT value FROM json_each(?))"
    })
    .bind(&tree_json)
    .execute(&state.db)
    .await?;
    Ok(())
}

/// `cleanTrash(retentionDays = 30)` — hapus permanen item trashed yang
/// `updatedAt` lebih lama dari cutoff. Mengembalikan jumlah baris terhapus.
pub async fn clean_trash(state: &AppState, retention_days: i64) -> Result<u64, sqlx::Error> {
    let cutoff_ms = chrono::Utc::now().timestamp_millis() - retention_days * 86_400_000;
    // Kode lama pakai Date cutoff → bandingkan string ISO lewat parse; agar
    // setara untuk format campur, kita parse per baris di Rust.
    let cutoff =
        chrono::DateTime::from_timestamp_millis(cutoff_ms).unwrap_or_else(chrono::Utc::now);

    let mut deleted = 0u64;

    let files = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"id\", \"filePath\", \"updatedAt\" FROM \"File\" WHERE \"isTrashed\" = true"
    } else {
        "SELECT id, filePath, updatedAt FROM File WHERE isTrashed = 1"
    })
    .fetch_all(&state.db)
    .await?;
    for f in files {
        let Some(dt) = row_updated_at(&f) else {
            continue;
        };
        if dt >= cutoff {
            continue;
        }
        let id: String = f.get("id");
        let path: String = f.get("filePath");
        // Urutan persis lama: indeks → bytes (tanpa storageLocation!) → baris.
        crate::files::content_index::remove_file_content_index(state, &id).await;
        delete_file_and_versions(state, &id, &path, None).await;
        match sqlx::query(if cfg!(feature = "postgres") {
            "DELETE FROM \"File\" WHERE \"id\" = $1"
        } else {
            "DELETE FROM File WHERE id = ?"
        })
        .bind(&id)
        .execute(&state.db)
        .await
        {
            Ok(_) => deleted += 1,
            Err(e) => tracing::warn!("[trash] failed to delete {id}: {e}"),
        }
    }

    let folders = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"id\", \"updatedAt\" FROM \"Folder\" WHERE \"isTrashed\" = true"
    } else {
        "SELECT id, updatedAt FROM Folder WHERE isTrashed = 1"
    })
    .fetch_all(&state.db)
    .await?;
    for fo in folders {
        let Some(dt) = row_updated_at(&fo) else {
            continue;
        };
        if dt >= cutoff {
            continue;
        }
        let id: String = fo.get("id");
        // Tanpa penyusuran keturunan — ikut kode lama.
        match sqlx::query(if cfg!(feature = "postgres") {
            "DELETE FROM \"Folder\" WHERE \"id\" = $1"
        } else {
            "DELETE FROM Folder WHERE id = ?"
        })
        .bind(&id)
        .execute(&state.db)
        .await
        {
            Ok(_) => deleted += 1,
            Err(e) => tracing::warn!("[trash] failed to delete folder {id}: {e}"),
        }
    }
    Ok(deleted)
}

/// `updatedAt` baris → `DateTime<Utc>` (SQLite TEXT via parse; PG TIMESTAMPTZ
/// langsung decode).
#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
fn row_updated_at(r: &sqlx::sqlite::SqliteRow) -> Option<chrono::DateTime<chrono::Utc>> {
    r.get::<Option<String>, _>("updatedAt")
        .and_then(|s| crate::db::parse_dt(&s))
}

#[cfg(feature = "postgres")]
fn row_updated_at(r: &sqlx::postgres::PgRow) -> Option<chrono::DateTime<chrono::Utc>> {
    r.get::<Option<chrono::DateTime<chrono::Utc>>, _>("updatedAt")
}

#[cfg(all(test, not(feature = "postgres")))]
mod tests {
    use super::*;

    #[tokio::test]
    async fn prune_keeps_newest_versions() {
        let path = std::env::temp_dir().join(format!("ravaa-prune-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let pool = crate::db::sqlite::connect(&path).await.unwrap();
        let cfg = crate::config::Config {
            jwt_secret: b"test-secret-test-secret-test-secret".to_vec(),
            database_url: format!("file:{}", path.display()),
            database_path: path.clone(),
            upload_dir: std::env::temp_dir().join("ravaa-prune-uploads"),
            static_dir: std::env::temp_dir().join("ravaa-prune-dist"),
            port: 0,
            is_production: false,
            trash_retention_days: 30,
            max_login_attempts: 5,
            login_lockout_minutes: 15,
            cors_origins: crate::config::CorsOrigins::Any,
            max_body_size: 1024,
            db_max_connections: 4,
            cookie_secure_override: None,
            storage_backend: Default::default(),
            s3_bucket: None,
            s3_region: "us-east-1".to_string(),
            s3_endpoint: None,
            s3_access_key_id: None,
            s3_secret_access_key: None,
        };
        let state = AppState::new(std::sync::Arc::new(cfg), pool);
        let mut conn = state.db.begin().await.unwrap();

        sqlx::query(
            "INSERT INTO User (id, email, password, fullName, role, storageLimit, storageUsed, \
             isActive, createdAt, updatedAt) \
             VALUES ('u1','u1@t.local','x',NULL,'user',1,0,1,'2026-01-01T00:00:00.000+00:00','2026-01-01T00:00:00.000+00:00')",
        )
        .execute(&mut *conn)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO File (id, name, folderId, ownerId, filePath, mimeType, fileSize, \
             isStarred, isTrashed, createdAt, updatedAt) \
             VALUES ('f1','a.txt',NULL,'u1','u1/a.txt','text/plain',1,0,0, \
             '2026-01-01T00:00:00.000+00:00','2026-01-01T00:00:00.000+00:00')",
        )
        .execute(&mut *conn)
        .await
        .unwrap();

        for i in 0..13 {
            sqlx::query(
                "INSERT INTO FileVersion (id, fileId, filePath, fileSize, mimeType, createdAt) \
                 VALUES (?, 'f1', 'u1/v.txt', 1, 'text/plain', ?)",
            )
            .bind(format!("v{i:02}"))
            // urut createdAt naik
            .bind(format!("2026-01-{:02}T00:00:00.000+00:00", i + 1))
            .execute(&mut *conn)
            .await
            .unwrap();
        }

        let removed = prune_old_versions(&state, &mut conn, "f1").await.unwrap();
        assert_eq!(removed, 3, "13 versi → sisakan 10");
        let left: i64 = sqlx::query("SELECT COUNT(*) AS c FROM FileVersion WHERE fileId = 'f1'")
            .fetch_one(&mut *conn)
            .await
            .unwrap()
            .get("c");
        assert_eq!(left, 10);
        // yang tersisa = terbaru (v03..v12)
        let oldest: String = sqlx::query(
            "SELECT id FROM FileVersion WHERE fileId = 'f1' ORDER BY createdAt ASC LIMIT 1",
        )
        .fetch_one(&mut *conn)
        .await
        .unwrap()
        .get("id");
        assert_eq!(oldest, "v03");

        // ≤10 → no-op
        let removed = prune_old_versions(&state, &mut conn, "f1").await.unwrap();
        assert_eq!(removed, 0);

        drop(conn);
        drop(state);
        let _ = std::fs::remove_file(&path);
    }
}
