//! Izin folder/file untuk sesi pengguna — mirror persis `lib/share.ts`
//! dan `lib/folder-share.ts` lama.
//!
//! Kecocokan perilaku yang dipertahankan (jangan "diperbaiki"):
//! - rantai parent walk **tidak** memeriksa `revokedAt`/`expiresAt`/`maxViews`
//!   (memang begitu kode lama — hanya `validateLinkAccess` yang menegakkannya);
//! - permission `"comment"` diperlakukan sebagai `"view"`;
//! - pemilik langsung menang ("owner") berapa pun isi baris Share;
//! - walk ancestor berhenti pada kedalaman 100 (pengaman siklus).

use sqlx::Row;

use crate::state::AppState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Permission {
    Owner,
    Edit,
    View,
}

impl Permission {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Owner => "owner",
            Self::Edit => "edit",
            Self::View => "view",
        }
    }
}

const MAX_DEPTH: i32 = 100;

/// `getFolderPermission(userId, folderId)` — `None` = tanpa akses.
/// `folderId = None` (root) selalu `"owner"` (My Drive selalu milik sendiri).
pub async fn folder_permission(
    state: &AppState,
    user_id: &str,
    folder_id: Option<&str>,
) -> Result<Option<Permission>, sqlx::Error> {
    let Some(folder_id) = folder_id else {
        return Ok(Some(Permission::Owner));
    };

    let mut row = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"id\", \"ownerId\", \"parentId\" FROM \"Folder\" WHERE \"id\" = $1"
    } else {
        "SELECT id, ownerId, parentId FROM Folder WHERE id = ?"
    })
    .bind(folder_id)
    .fetch_optional(&state.db)
    .await?;

    let mut best: Option<Permission> = None;
    let mut depth = 0;
    while let Some(r) = row {
        if depth > MAX_DEPTH {
            break;
        }
        let owner: String = r.get("ownerId");
        if owner == user_id {
            return Ok(Some(Permission::Owner));
        }

        // Paling banyak satu baris (unique constraint) — tanpa filter revoked/expiry.
        let share_perm: Option<String> = sqlx::query(if cfg!(feature = "postgres") {
            "SELECT \"permission\" FROM \"Share\" \
             WHERE \"shareableType\" = 'folder' AND \"shareableId\" = $1 AND \"sharedWithId\" = $2 \
               AND \"recipientRemovedAt\" IS NULL \
             LIMIT 1"
        } else {
            "SELECT permission FROM Share \
             WHERE shareableType = 'folder' AND shareableId = ? AND sharedWithId = ? \
               AND recipientRemovedAt IS NULL \
             LIMIT 1"
        })
        .bind(r.get::<String, _>("id"))
        .bind(user_id)
        .fetch_optional(&state.db)
        .await?
        .map(|s| s.get::<String, _>("permission"));

        if let Some(p) = share_perm {
            if p == "edit" {
                // Ancestor terdekat yang edit menang seketika.
                return Ok(Some(Permission::Edit));
            }
            best = Some(Permission::View); // "comment" → view
        }

        let parent: Option<String> = r.get("parentId");
        depth += 1;
        row = match parent {
            Some(p) => {
                sqlx::query(if cfg!(feature = "postgres") {
                    "SELECT \"id\", \"ownerId\", \"parentId\" FROM \"Folder\" WHERE \"id\" = $1"
                } else {
                    "SELECT id, ownerId, parentId FROM Folder WHERE id = ?"
                })
                .bind(p)
                .fetch_optional(&state.db)
                .await?
            }
            None => None,
        };
    }
    Ok(best)
}

/// `canViewFile(userId, fileId)`.
pub async fn can_view_file(
    state: &AppState,
    user_id: &str,
    file_id: &str,
) -> Result<bool, sqlx::Error> {
    let row = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"ownerId\", \"folderId\" FROM \"File\" WHERE \"id\" = $1"
    } else {
        "SELECT ownerId, folderId FROM File WHERE id = ?"
    })
    .bind(file_id)
    .fetch_optional(&state.db)
    .await?;
    let Some(row) = row else {
        return Ok(false);
    };
    let owner_id: String = row.get("ownerId");
    if owner_id == user_id {
        return Ok(true);
    }
    if direct_file_share(state, file_id, user_id).await?.is_some() {
        return Ok(true);
    }
    // File di root (folderId NULL): JANGAN lewat folder_permission(None)
    // yang selalu "owner" — itu membuat file root siapa pun terbaca
    // pengguna terautentikasi lain (ditemukan saat audit production-readiness;
    // deviasi sadar dari mirror lama khusus jalur ini). Pemilik & share
    // langsung sudah lolos di atas.
    let folder: Option<String> = row.get("folderId");
    match folder {
        Some(fid) => Ok(folder_permission(state, user_id, Some(&fid))
            .await?
            .is_some()),
        None => Ok(false),
    }
}

/// `canEditFile(userId, fileId)`.
pub async fn can_edit_file(
    state: &AppState,
    user_id: &str,
    file_id: &str,
) -> Result<bool, sqlx::Error> {
    let row = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"ownerId\", \"folderId\" FROM \"File\" WHERE \"id\" = $1"
    } else {
        "SELECT ownerId, folderId FROM File WHERE id = ?"
    })
    .bind(file_id)
    .fetch_optional(&state.db)
    .await?;
    let Some(row) = row else {
        return Ok(false);
    };
    let owner_id: String = row.get("ownerId");
    if owner_id == user_id {
        return Ok(true);
    }
    if let Some(p) = direct_file_share(state, file_id, user_id).await? {
        if p == "edit" {
            return Ok(true);
        }
        // Share file view-only → jatuh ke cek folder (kemungkinan tetap null).
    }
    // Sama seperti can_view_file: root tak punya izin folder (folder_permission
    // (None) selalu Owner ≠ Edit sehingga hasil akhir sama, tetapi eksplisit).
    let folder: Option<String> = row.get("folderId");
    match folder {
        Some(fid) => {
            Ok(folder_permission(state, user_id, Some(&fid)).await? == Some(Permission::Edit))
        }
        None => Ok(false),
    }
}

/// Baris Share file langsung (tanpa filter revoked/expiry — ikut kode lama).
async fn direct_file_share(
    state: &AppState,
    file_id: &str,
    user_id: &str,
) -> Result<Option<String>, sqlx::Error> {
    Ok(sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"permission\" FROM \"Share\" WHERE \"shareableType\" = 'file' AND \"shareableId\" = $1 AND \"sharedWithId\" = $2 AND \"recipientRemovedAt\" IS NULL LIMIT 1"
    } else {
        "SELECT permission FROM Share WHERE shareableType = 'file' AND shareableId = ? AND sharedWithId = ? AND recipientRemovedAt IS NULL LIMIT 1"
    })
    .bind(file_id)
    .bind(user_id)
    .fetch_optional(&state.db)
    .await?
    .map(|r| r.get::<String, _>( "permission" )))
}

/// `isFolderOrAncestorShared(folderId, userId)` — CTE rekursif identik SQL lama.
pub async fn folder_or_ancestor_shared(
    state: &AppState,
    folder_id: &str,
    user_id: &str,
) -> Result<bool, sqlx::Error> {
    let row = sqlx::query(if cfg!(feature = "postgres") {
        "WITH RECURSIVE ancestors AS ( \
           SELECT \"id\", \"parentId\" FROM \"Folder\" WHERE \"id\" = $1 \
           UNION ALL \
           SELECT f.\"id\", f.\"parentId\" FROM \"Folder\" f \
           INNER JOIN ancestors a ON f.\"id\" = a.\"parentId\" \
         ) \
         SELECT COUNT(*) AS count FROM \"Share\" \
         WHERE \"shareableType\" = 'folder' \
           AND \"shareableId\" IN (SELECT \"id\" FROM ancestors) \
           AND \"sharedWithId\" = $2 \
           AND \"recipientRemovedAt\" IS NULL \
         LIMIT 1"
    } else {
        "WITH RECURSIVE ancestors AS ( \
           SELECT id, parentId FROM Folder WHERE id = ? \
           UNION ALL \
           SELECT f.id, f.parentId FROM Folder f \
           INNER JOIN ancestors a ON f.id = a.parentId \
         ) \
         SELECT COUNT(*) AS count FROM \"Share\" \
         WHERE \"shareableType\" = 'folder' \
           AND \"shareableId\" IN (SELECT \"id\" FROM ancestors) \
           AND \"sharedWithId\" = $2 \
           AND \"recipientRemovedAt\" IS NULL \
         LIMIT 1"
    })
    .bind(folder_id)
    .bind(user_id)
    .fetch_one(&state.db)
    .await?;
    Ok(row.get::<i64, _>("count") > 0)
}

/// `collectFolderTree(rootIds)` — BFS seluruh keturunan, tanpa filter & dedup
/// (identik `lib/folders.ts`).
pub async fn collect_folder_tree(
    state: &AppState,
    root_ids: &[String],
) -> Result<Vec<String>, sqlx::Error> {
    let mut all: Vec<String> = root_ids.to_vec();
    let mut frontier: Vec<String> = root_ids.to_vec();
    while !frontier.is_empty() {
        let children = sqlx::query(if cfg!(feature = "postgres") {
            "SELECT \"id\" FROM \"Folder\" WHERE \"parentId\" IN (SELECT json_array_elements_text($1::json))"
        } else {
            "SELECT id FROM Folder WHERE parentId IN (SELECT value FROM json_each(?))"
        })
        .bind(serde_json::to_string(&frontier).unwrap_or_else(|_| "[]".into()))
        .fetch_all(&state.db)
        .await?;
        if children.is_empty() {
            break;
        }
        frontier = children
            .into_iter()
            .map(|r| r.get::<String, _>("id"))
            .collect();
        all.extend(frontier.iter().cloned());
    }
    Ok(all)
}

/// `collectTrashedAncestors(folderId)` — folder trashed berantai ke atas
/// (termasuk folder itu sendiri bila trashed), cap kedalaman 100.
pub async fn collect_trashed_ancestors(
    state: &AppState,
    folder_id: &str,
) -> Result<Vec<String>, sqlx::Error> {
    let mut out = Vec::new();
    let mut current = Some(folder_id.to_string());
    let mut depth = 0;
    while let Some(id) = current {
        if depth > MAX_DEPTH {
            break;
        }
        let row = sqlx::query(if cfg!(feature = "postgres") {
            "SELECT \"parentId\", \"isTrashed\" FROM \"Folder\" WHERE \"id\" = $1"
        } else {
            "SELECT parentId, isTrashed FROM Folder WHERE id = ?"
        })
        .bind(&id)
        .fetch_optional(&state.db)
        .await?;
        let Some(row) = row else { break };
        let is_trashed_col = "isTrashed";
        let parent_id_col = "parentId";
        if row.get::<bool, _>(is_trashed_col) {
            out.push(id.clone());
        }
        current = row.get::<Option<String>, _>(parent_id_col);
        depth += 1;
    }
    Ok(out)
}

/// true bila folder ATAU salah satu leluhurnya sedang di-trash — file di
/// dalamnya wajib tersembunyi dari semua jalur share (bug versi lama: file
/// yang di-trash masih terlihat lewat link share folder).
///
/// Error query dianggap `true` (konservatif: gagal = jangan tampilkan).
pub async fn folder_hidden_by_trash(state: &AppState, folder_id: &str) -> bool {
    match collect_trashed_ancestors(state, folder_id).await {
        Ok(v) => !v.is_empty(),
        Err(e) => {
            tracing::error!(error = %e, "trashed-ancestor walk");
            true
        }
    }
}

#[cfg(all(test, not(feature = "postgres")))]
mod tests {
    //! Pakai DB uji temp + baris minimal (Folder/Share/User).
    use super::*;
    use crate::db::sqlite;

    async fn setup() -> (AppState, String) {
        let path = std::env::temp_dir().join(format!(
            "ravaa-perm-test-{}-{}.db",
            std::process::id(),
            rand_suffix()
        ));
        let _ = std::fs::remove_file(&path);
        let pool = sqlite::connect(&path).await.expect("buka db uji");
        // FK: Folder.ownerId & Share.sharedById/sharedWithId → User
        for uid in ["u1", "u2", "u3", "owner-x"] {
            sqlx::query(
                "INSERT INTO User (id, email, password, fullName, role, storageLimit, \
                 storageUsed, isActive, createdAt, updatedAt) \
                 VALUES (?, ?, '$2b$12$invalidhashinvalidhashinvalidhashinvalidhashinvalid', \
                 NULL, 'user', 1000, 0, 1, ?, ?)",
            )
            .bind(uid)
            .bind(format!("{uid}@test.local"))
            .bind(crate::db::prisma_now())
            .bind(crate::db::prisma_now())
            .execute(&pool)
            .await
            .unwrap();
        }
        let cfg = crate::config::Config {
            jwt_secret: b"test-secret-test-secret-test-secret".to_vec(),
            database_url: format!("file:{}", path.display()),
            database_path: path.clone(),
            upload_dir: std::env::temp_dir().join("ravaa-perm-uploads"),
            static_dir: std::env::temp_dir().join("ravaa-perm-dist"),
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
        (
            AppState::new(std::sync::Arc::new(cfg), pool),
            path.to_string_lossy().into(),
        )
    }

    fn rand_suffix() -> u32 {
        use std::sync::atomic::{AtomicU32, Ordering};
        static N: AtomicU32 = AtomicU32::new(0);
        N.fetch_add(1, Ordering::Relaxed)
    }

    async fn insert_folder(state: &AppState, id: &str, owner: &str, parent: Option<&str>) {
        sqlx::query(
            "INSERT INTO Folder (id, name, parentId, ownerId, isTrashed, createdAt, updatedAt) \
             VALUES (?, 'f', ?, ?, 0, ?, ?)",
        )
        .bind(id)
        .bind(parent)
        .bind(owner)
        .bind(crate::db::prisma_now())
        .bind(crate::db::prisma_now())
        .execute(&state.db)
        .await
        .unwrap();
    }

    async fn insert_share_folder(state: &AppState, folder: &str, user: &str, perm: &str) {
        sqlx::query(
            "INSERT INTO Share (id, shareableType, shareableId, sharedById, sharedWithId, \
             visibility, permission, viewCount, allowDownload, createdAt, updatedAt) \
             VALUES (?, 'folder', ?, 'owner-x', ?, 'PRIVATE', ?, 0, 1, ?, ?)",
        )
        .bind(crate::util::new_id())
        .bind(folder)
        .bind(user)
        .bind(perm)
        .bind(crate::db::prisma_now())
        .bind(crate::db::prisma_now())
        .execute(&state.db)
        .await
        .unwrap();
    }

    async fn insert_file(state: &AppState, id: &str, owner: &str, folder: Option<&str>) {
        sqlx::query(
            "INSERT INTO File (id, name, folderId, ownerId, filePath, mimeType, fileSize, isStarred, isTrashed, createdAt, updatedAt) \
             VALUES (?, 'f.txt', ?, ?, 'x.txt', 'text/plain', 1, 0, 0, ?, ?)",
        )
        .bind(id)
        .bind(folder)
        .bind(owner)
        .bind(crate::db::prisma_now())
        .bind(crate::db::prisma_now())
        .execute(&state.db)
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn root_file_not_visible_to_other_users() {
        // Regresi audit production-readiness: file root (folderId NULL)
        // milik u1 TIDAK boleh terbaca u2 via can_view_file — dulu lolos
        // karena folder_permission(None) selalu Owner.
        let (state, path) = setup().await;
        insert_file(&state, "root-file", "u1", None).await;
        assert!(
            can_view_file(&state, "u1", "root-file").await.unwrap(),
            "pemilik"
        );
        assert!(
            !can_view_file(&state, "u2", "root-file").await.unwrap(),
            "asing di root"
        );
        assert!(!can_edit_file(&state, "u2", "root-file").await.unwrap());
        // Share file langsung tetap memberi akses view (bukan edit).
        sqlx::query(
            "INSERT INTO Share (id, shareableType, shareableId, sharedById, sharedWithId, \
             visibility, permission, viewCount, allowDownload, createdAt, updatedAt) \
             VALUES (?, 'file', 'root-file', 'u1', 'u2', 'PRIVATE', 'view', 0, 1, ?, ?)",
        )
        .bind(crate::util::new_id())
        .bind(crate::db::prisma_now())
        .bind(crate::db::prisma_now())
        .execute(&state.db)
        .await
        .unwrap();
        assert!(
            can_view_file(&state, "u2", "root-file").await.unwrap(),
            "share langsung view"
        );
        assert!(
            !can_edit_file(&state, "u2", "root-file").await.unwrap(),
            "share view bukan edit"
        );
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn root_is_always_owner() {
        let (state, path) = setup().await;
        let p = folder_permission(&state, "anyone", None).await.unwrap();
        assert_eq!(p, Some(Permission::Owner));
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn owner_beats_share_and_edit_wins_ancestor() {
        let (state, path) = setup().await;
        // rantai: root(owner=u1) ← mid ← leaf
        insert_folder(&state, "root", "u1", None).await;
        insert_folder(&state, "mid", "u1", Some("root")).await;
        insert_folder(&state, "leaf", "u1", Some("mid")).await;
        // u2 diberi view di root, edit di mid
        insert_share_folder(&state, "root", "u2", "view").await;
        insert_share_folder(&state, "mid", "u2", "edit").await;

        // pemilik selalu owner
        assert_eq!(
            folder_permission(&state, "u1", Some("leaf")).await.unwrap(),
            Some(Permission::Owner)
        );
        // u2: ancestor terdekat (mid=edit) menang
        assert_eq!(
            folder_permission(&state, "u2", Some("leaf")).await.unwrap(),
            Some(Permission::Edit)
        );
        // u3: tanpa share → null
        assert_eq!(
            folder_permission(&state, "u3", Some("leaf")).await.unwrap(),
            None
        );
        // folder tak ada → null
        assert_eq!(
            folder_permission(&state, "u2", Some("hilang"))
                .await
                .unwrap(),
            None
        );
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn comment_permission_is_view() {
        let (state, path) = setup().await;
        insert_folder(&state, "f1", "u1", None).await;
        insert_share_folder(&state, "f1", "u2", "comment").await;
        assert_eq!(
            folder_permission(&state, "u2", Some("f1")).await.unwrap(),
            Some(Permission::View)
        );
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn recursive_cte_detects_ancestor_share() {
        let (state, path) = setup().await;
        insert_folder(&state, "a", "u1", None).await;
        insert_folder(&state, "b", "u1", Some("a")).await;
        insert_folder(&state, "c", "u1", Some("b")).await;
        insert_share_folder(&state, "a", "u2", "view").await;

        assert!(folder_or_ancestor_shared(&state, "c", "u2").await.unwrap());
        assert!(!folder_or_ancestor_shared(&state, "c", "u3").await.unwrap());
        assert!(!folder_or_ancestor_shared(&state, "tak-ada", "u2")
            .await
            .unwrap());
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn tree_collection_and_trashed_ancestors() {
        let (state, path) = setup().await;
        insert_folder(&state, "a", "u1", None).await;
        insert_folder(&state, "b", "u1", Some("a")).await;
        insert_folder(&state, "c", "u1", Some("b")).await;
        insert_folder(&state, "d", "u1", Some("a")).await;

        let tree = collect_folder_tree(&state, &["a".into()]).await.unwrap();
        assert_eq!(tree.len(), 4, "a + b + c + d: {tree:?}");

        // tandai "a" trashed → collectTrashedAncestors dari "c" = [a] (b tidak)
        sqlx::query("UPDATE Folder SET isTrashed = 1 WHERE id = 'a'")
            .execute(&state.db)
            .await
            .unwrap();
        let anc = collect_trashed_ancestors(&state, "c").await.unwrap();
        assert_eq!(anc, vec!["a".to_string()]);
        let _ = std::fs::remove_file(&path);
    }
}
