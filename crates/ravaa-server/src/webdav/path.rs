//! Resolusi path WebDAV → file/folder ID di database.
//!
//! Path WebDAV (`/webdav/Documents/report.pdf`) dipetakan ke baris
//! `Folder`/`File` di SQLite berdasarkan nama + parent + owner.

use sqlx::Row;

#[cfg(feature = "postgres")]
use crate::files::serialize::pg_dt_str;
use crate::state::AppState;

/// Hasil resolusi path WebDAV.
pub enum PathTarget {
    /// Root user (`/webdav/` atau `/webdav`).
    Root,
    /// Folder ditemukan.
    Folder { id: String, name: String },
    /// File ditemukan.
    File {
        id: String,
        name: String,
        mime_type: String,
        file_size: i64,
        file_path: String,
        storage_location: Option<String>,
    },
    /// Tidak ditemukan.
    NotFound,
}

/// Info resource untuk daftar PROPFIND.
pub struct ResourceInfo {
    pub id: String,
    pub name: String,
    pub is_folder: bool,
    pub file_size: Option<i64>,
    pub mime_type: Option<String>,
    pub updated_at: String,
}

/// `updatedAt` → String ISO: SQLite menyimpan TEXT, PostgreSQL TIMESTAMPTZ.
#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
fn row_dt(r: &sqlx::sqlite::SqliteRow, col: &str) -> String {
    r.get::<String, _>(col)
}

#[cfg(feature = "postgres")]
fn row_dt(r: &sqlx::postgres::PgRow, col: &str) -> String {
    pg_dt_str(r.get::<chrono::DateTime<chrono::Utc>, _>(col))
}

/// Resolusi path lengkap: `Documents/report.pdf` → File atau Folder.
///
/// - Path kosong → `Root`
/// - Tiap segmen dicek folder dulu, lalu file
/// - File di tengah path (bukan segmen terakhir) → `NotFound`
pub async fn resolve(
    state: &AppState,
    user_id: &str,
    path: &str,
) -> Result<PathTarget, sqlx::Error> {
    let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();

    if segments.is_empty() {
        return Ok(PathTarget::Root);
    }

    let mut parent_id: Option<String> = None;

    for (i, segment) in segments.iter().enumerate() {
        let is_last = i == segments.len() - 1;

        // 1. Coba folder
        let folder = sqlx::query(if cfg!(feature = "postgres") {
            "SELECT \"id\", \"name\" FROM \"Folder\" \
             WHERE \"name\" = $1 AND \"parentId\" IS NOT DISTINCT FROM $2 AND \"ownerId\" = $3 AND \"isTrashed\" = false LIMIT 1"
        } else {
            "SELECT id, name FROM Folder \
             WHERE name = ? AND parentId IS ? AND ownerId = ? AND isTrashed = 0 LIMIT 1"
        })
        .bind(segment)
        .bind(parent_id.as_deref())
        .bind(user_id)
        .fetch_optional(&state.db)
        .await?;

        if let Some(f) = folder {
            if is_last {
                return Ok(PathTarget::Folder {
                    id: f.get("id"),
                    name: f.get("name"),
                });
            }
            parent_id = Some(f.get("id"));
            continue;
        }

        // 2. Coba file
        let file = sqlx::query(if cfg!(feature = "postgres") {
            "SELECT \"id\", \"name\", \"mimeType\", \"fileSize\", \"filePath\", \"storageLocation\" \
             FROM \"File\" \
             WHERE \"name\" = $1 AND \"folderId\" IS NOT DISTINCT FROM $2 AND \"ownerId\" = $3 AND \"isTrashed\" = false LIMIT 1"
        } else {
            "SELECT id, name, mimeType, fileSize, filePath, storageLocation \
             FROM File \
             WHERE name = ? AND folderId IS ? AND ownerId = ? AND isTrashed = 0 LIMIT 1"
        })
        .bind(segment)
        .bind(parent_id.as_deref())
        .bind(user_id)
        .fetch_optional(&state.db)
        .await?;

        if let Some(f) = file {
            if is_last {
                return Ok(PathTarget::File {
                    id: f.get("id"),
                    name: f.get("name"),
                    mime_type: f.get("mimeType"),
                    file_size: f.get("fileSize"),
                    file_path: f.get("filePath"),
                    storage_location: f.get("storageLocation"),
                });
            }
            // File di tengah path → tidak bisa dilanjutkan
            return Ok(PathTarget::NotFound);
        }

        // 3. Tidak ditemukan
        return Ok(PathTarget::NotFound);
    }

    Ok(PathTarget::Root)
}

/// Resolusi parent directory + leaf name untuk PUT/MKCOL/MOVE/COPY.
///
/// Kembalikan `(parent_folder_id, leaf_name)`.
/// - `parent_folder_id = None` → root user
/// - Leaf name kosong → path tidak valid
/// - `Err(sqlx::Error::RowNotFound)` → parent tidak ada / bukan folder
///   (pemanggil memetakan ke 409 Conflict per RFC 4918)
pub async fn resolve_parent(
    state: &AppState,
    user_id: &str,
    path: &str,
) -> Result<(Option<String>, String), sqlx::Error> {
    let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();

    if segments.is_empty() {
        return Ok((None, String::new()));
    }

    // segments dipastikan tidak kosong oleh pemeriksaan di atas.
    let Some(&leaf) = segments.last() else {
        return Ok((None, String::new()));
    };
    let leaf = leaf.to_string();

    if segments.len() == 1 {
        return Ok((None, leaf));
    }

    let parent_path = segments[..segments.len() - 1].join("/");
    let parent = resolve(state, user_id, &parent_path).await?;

    match parent {
        PathTarget::Folder { id, .. } => Ok((Some(id), leaf)),
        PathTarget::Root => Ok((None, leaf)),
        // Parent tidak ada atau bukan folder → RFC 4918 §9.x: 409 Conflict
        // ("A resource cannot be created or modified when the destination
        // collection does not exist"). Dipetakan oleh pemanggil via
        // `sqlx::Error::RowNotFound`.
        _ => Err(sqlx::Error::RowNotFound),
    }
}

/// Daftar isi folder untuk PROPFIND.
///
/// Hanya menampilkan file & folder milik `user_id` yang tidak di-trash.
pub async fn list_children(
    state: &AppState,
    user_id: &str,
    folder_id: Option<&str>,
) -> Result<Vec<ResourceInfo>, sqlx::Error> {
    let mut resources = Vec::new();

    // Folder
    let folders = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"id\", \"name\", \"updatedAt\" FROM \"Folder\" \
         WHERE \"parentId\" IS NOT DISTINCT FROM $1 AND \"ownerId\" = $2 AND \"isTrashed\" = false ORDER BY \"name\""
    } else {
        "SELECT id, name, updatedAt FROM Folder \
         WHERE parentId IS ? AND ownerId = ? AND isTrashed = 0 ORDER BY name"
    })
    .bind(folder_id)
    .bind(user_id)
    .fetch_all(&state.db)
    .await?;

    for f in folders {
        resources.push(ResourceInfo {
            id: f.get("id"),
            name: f.get("name"),
            is_folder: true,
            file_size: None,
            mime_type: None,
            updated_at: row_dt(&f, "updatedAt"),
        });
    }

    // File
    let files = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"id\", \"name\", \"mimeType\", \"fileSize\", \"updatedAt\" FROM \"File\" \
         WHERE \"folderId\" IS NOT DISTINCT FROM $1 AND \"ownerId\" = $2 AND \"isTrashed\" = false ORDER BY \"name\""
    } else {
        "SELECT id, name, mimeType, fileSize, updatedAt FROM File \
         WHERE folderId IS ? AND ownerId = ? AND isTrashed = 0 ORDER BY name"
    })
    .bind(folder_id)
    .bind(user_id)
    .fetch_all(&state.db)
    .await?;

    for f in files {
        resources.push(ResourceInfo {
            id: f.get("id"),
            name: f.get("name"),
            is_folder: false,
            file_size: Some(f.get("fileSize")),
            mime_type: Some(f.get("mimeType")),
            updated_at: row_dt(&f, "updatedAt"),
        });
    }

    Ok(resources)
}

/// Daftar semua keturunan folder (untuk PROPFIND Depth: infinity).
/// Kedalaman dibatasi `max_depth` untuk mencegah rekursi tak terbatas.
pub async fn list_recursive(
    state: &AppState,
    user_id: &str,
    folder_id: Option<&str>,
    base_path: &str,
    current_depth: i32,
    max_depth: i32,
) -> Result<Vec<(String, ResourceInfo)>, sqlx::Error> {
    if current_depth >= max_depth {
        return Ok(Vec::new());
    }

    let children = list_children(state, user_id, folder_id).await?;
    let mut result = Vec::with_capacity(children.len());

    for child in children {
        let child_path = if base_path.is_empty() {
            child.name.clone()
        } else {
            format!("{}/{}", base_path, child.name)
        };

        if child.is_folder {
            let grandchildren = Box::pin(list_recursive(
                state,
                user_id,
                Some(&child.id),
                &child_path,
                current_depth + 1,
                max_depth,
            ))
            .await?;
            result.extend(grandchildren);
        }

        result.push((child_path, child));
    }

    Ok(result)
}
