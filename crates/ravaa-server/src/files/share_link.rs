//! Share link — mirror persis `lib/share-link.ts` + `lib/share-token.ts`.
//!
//! Quirk yang dipertahankan secara sadar (jangan "diperbaiki"):
//! - dua string "not found" berbeda: `"Share not found"` (validateLinkAccess)
//!   vs `"Share link not found"` (resolveFolderToken);
//! - `resolveFolderToken` TIDAK menolak link ber-password (blok kosong di lama);
//! - `resolveFolderToken` tidak memeriksa `visibility`/`sharedWithId` dan
//!   tidak menambah `viewCount`;
//! - penambahan `viewCount` setelah semua cek (race di batas maxViews).

use sqlx::Row;

#[cfg(feature = "postgres")]
use crate::files::serialize::pg_dt_str;
use crate::state::AppState;

const MAX_DEPTH: i32 = 100;

/// `generateShareToken()` — 32 byte acak → base64url tanpa padding (43 char).
pub fn generate_share_token() -> String {
    use base64::Engine;
    let mut bytes = [0u8; 32];
    rand::RngCore::fill_bytes(&mut rand::rng(), &mut bytes);
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

/// `hashLinkPassword(p)` — bcrypt cost **10** (bukan 12 — ikut kode lama).
pub fn hash_link_password(password: &str) -> String {
    bcrypt::hash(password, 10).expect("bcrypt hash")
}

/// Hasil `validateLinkAccess`.
#[derive(Debug)]
pub struct LinkAccess {
    pub share: ShareRow,
}

/// Baris Share yang relevan untuk keputusan akses link.
#[derive(Debug, Clone)]
pub struct ShareRow {
    pub id: String,
    pub shareable_type: String,
    pub shareable_id: String,
    pub permission: String,
    pub allow_download: bool,
    pub password_hash: Option<String>,
    pub view_count: i64,
}

/// Kegagalan akses link: (status HTTP, pesan).
pub type LinkError = (axum::http::StatusCode, String);

fn err(status: axum::http::StatusCode, msg: &str) -> LinkError {
    (status, msg.to_string())
}

/// Baca kolom datetime nullable → `Option<String>` ISO-8601 (format Prisma).
/// SQLite menyimpan TEXT; PostgreSQL TIMESTAMPTZ di-decode sebagai `DateTime`.
#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
fn get_dt_opt(r: &sqlx::sqlite::SqliteRow, col: &str) -> Option<String> {
    r.get::<Option<String>, _>(col)
}

#[cfg(feature = "postgres")]
fn get_dt_opt(r: &sqlx::postgres::PgRow, col: &str) -> Option<String> {
    r.get::<Option<chrono::DateTime<chrono::Utc>>, _>(col)
        .map(pg_dt_str)
}

/// `validateLinkAccess(token, password?, increment = true)`.
///
/// Urutan cek identik kode lama — lihat tabel di spesifikasi.
pub async fn validate_link_access(
    state: &AppState,
    token: Option<&str>,
    password: Option<&str>,
    increment: bool,
) -> Result<LinkAccess, LinkError> {
    use axum::http::StatusCode;

    let Some(token) = token.filter(|t| !t.is_empty()) else {
        return Err(err(StatusCode::BAD_REQUEST, "Invalid share link"));
    };

    let row = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"id\", \"shareableType\", \"shareableId\", \"visibility\", \"sharedWithId\", \"permission\", \
                \"passwordHash\", \"maxViews\", \"viewCount\", \"allowDownload\", \"revokedAt\", \"expiresAt\" \
         FROM \"Share\" WHERE \"shareToken\" = $1"
    } else {
        "SELECT id, shareableType, shareableId, visibility, sharedWithId, permission, \
                passwordHash, maxViews, viewCount, allowDownload, revokedAt, expiresAt \
         FROM Share WHERE shareToken = ?"
    })
    .bind(token)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| {
        tracing::error!("share lookup: {e}");
        err(StatusCode::INTERNAL_SERVER_ERROR, "Internal server error")
    })?;

    let Some(r) = row else {
        return Err(err(StatusCode::NOT_FOUND, "Share not found"));
    };

    let visibility: String = r.get("visibility");
    let shared_with: Option<String> = r.get("sharedWithId");
    if visibility != "LINK" && shared_with.is_some() {
        return Err(err(StatusCode::NOT_FOUND, "Share not found"));
    }
    if r.get::<Option<String>, _>("revokedAt").is_some() {
        return Err(err(StatusCode::GONE, "Share link revoked"));
    }
    if let Some(exp) = r.get::<Option<String>, _>("expiresAt") {
        if let Some(exp_dt) = crate::db::parse_dt(&exp) {
            if exp_dt < chrono::Utc::now() {
                return Err(err(StatusCode::GONE, "Share link expired"));
            }
        }
    }
    let max_views: Option<i64> = r.get::<Option<i64>, _>("maxViews");
    let view_count: i64 = r.get("viewCount");
    if let Some(max) = max_views {
        if view_count >= max {
            return Err(err(StatusCode::GONE, "Share link limit reached"));
        }
    }

    // DIPERBAIKI (bug versi lama): target yang sudah di-trash tak boleh
    // terlihat/diakses lewat link — berlaku untuk semua pemakai fungsi ini
    // (raw/download/thumb). File/folder hilang juga dianggap tak ada.
    let shareable_type: String = r.get("shareableType");
    let shareable_id: String = r.get("shareableId");
    let target_trashed = match shareable_type.as_str() {
        "file" => match sqlx::query(if cfg!(feature = "postgres") {
            "SELECT \"isTrashed\" FROM \"File\" WHERE \"id\" = $1"
        } else {
            "SELECT isTrashed FROM File WHERE id = ?"
        })
        .bind(&shareable_id)
        .fetch_optional(&state.db)
        .await
        {
            Ok(Some(fr)) => fr.get::<bool, _>("isTrashed"),
            Ok(None) => true,
            Err(e) => {
                tracing::error!("file lookup: {e}");
                return Err(err(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Internal server error",
                ));
            }
        },
        "folder" => {
            match crate::files::permission::collect_trashed_ancestors(state, &shareable_id).await {
                Ok(v) => !v.is_empty(),
                Err(e) => {
                    tracing::error!("trashed-ancestor walk: {e}");
                    return Err(err(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "Internal server error",
                    ));
                }
            }
        }
        _ => false,
    };
    if target_trashed {
        return Err(err(StatusCode::NOT_FOUND, "Share not found"));
    }

    let password_hash: Option<String> = r.get("passwordHash");
    if let Some(hash) = &password_hash {
        let Some(pw) = password else {
            return Err(err(StatusCode::UNAUTHORIZED, "Password required"));
        };
        if !bcrypt::verify(pw, hash).unwrap_or(false) {
            return Err(err(StatusCode::FORBIDDEN, "Invalid password"));
        }
    }

    if increment {
        // Error ditelan — kode lama pakai try/catch.
        let _ = sqlx::query(if cfg!(feature = "postgres") {
            "UPDATE \"Share\" SET \"viewCount\" = \"viewCount\" + 1 WHERE \"id\" = $1"
        } else {
            "UPDATE Share SET viewCount = viewCount + 1 WHERE id = ?"
        })
        .bind(r.get::<String, _>("id"))
        .execute(&state.db)
        .await;
    }

    Ok(LinkAccess {
        share: ShareRow {
            id: r.get("id"),
            shareable_type: r.get("shareableType"),
            shareable_id: r.get("shareableId"),
            permission: r.get("permission"),
            allow_download: r.get("allowDownload"),
            password_hash,
            view_count: if increment {
                view_count + 1
            } else {
                view_count
            },
        },
    })
}

/// Hasil `resolveFolderToken`.
#[derive(Debug)]
pub struct FolderTokenAccess {
    pub owner_user_id: String,
    pub permission: String, // "view" | "edit"
}

/// `resolveFolderToken(token, folderId, requireEdit = false)`.
pub async fn resolve_folder_token(
    state: &AppState,
    token: Option<&str>,
    folder_id: Option<&str>,
    require_edit: bool,
) -> Result<FolderTokenAccess, LinkError> {
    use axum::http::StatusCode;

    let (Some(token), Some(folder_id)) = (token.filter(|t| !t.is_empty()), folder_id) else {
        return Err(err(StatusCode::BAD_REQUEST, "Invalid share link"));
    };

    let row = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"permission\", \"shareableType\", \"shareableId\", \"expiresAt\", \"revokedAt\", \
                \"maxViews\", \"viewCount\", \"passwordHash\" \
         FROM \"Share\" WHERE \"shareToken\" = $1"
    } else {
        "SELECT permission, shareableType, shareableId, expiresAt, revokedAt, \
                maxViews, viewCount, passwordHash \
         FROM Share WHERE shareToken = ?"
    })
    .bind(token)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| {
        tracing::error!("share lookup: {e}");
        err(StatusCode::INTERNAL_SERVER_ERROR, "Internal server error")
    })?;

    let Some(r) = row else {
        return Err(err(StatusCode::NOT_FOUND, "Share link not found"));
    };
    if get_dt_opt(&r, "revokedAt").is_some() {
        return Err(err(StatusCode::GONE, "Share link revoked"));
    }
    if let Some(exp) = get_dt_opt(&r, "expiresAt") {
        if let Some(exp_dt) = crate::db::parse_dt(&exp) {
            if exp_dt < chrono::Utc::now() {
                return Err(err(StatusCode::GONE, "Share link expired"));
            }
        }
    }
    let max_views: Option<i64> = r.get::<Option<i64>, _>("maxViews");
    if let Some(max) = max_views {
        if r.get::<i64, _>("viewCount") >= max {
            return Err(err(StatusCode::GONE, "Share link limit reached"));
        }
    }
    // Quirk: cek passwordHash sengaja kosong di kode lama — link ber-password
    // tetap lolos resolver ini.

    let shareable_type: String = r.get("shareableType");
    if shareable_type != "folder" {
        return Err(err(StatusCode::FORBIDDEN, "Share link is not for a folder"));
    }
    let permission: String = r.get("permission");
    if require_edit && permission != "edit" {
        return Err(err(StatusCode::FORBIDDEN, "This link is view-only"));
    }

    // DIPERBAIKI (bug versi lama): folder yang sudah di-trash (sendiri atau
    // salah satu leluhurnya) tak bisa dibuka lewat link — termasuk root
    // share yang dihapus owner.
    let hidden = crate::files::permission::folder_hidden_by_trash(state, folder_id).await;
    if hidden {
        return Err(err(StatusCode::NOT_FOUND, "Folder not found"));
    }

    let shared_root: String = r.get("shareableId");
    let descendant = is_folder_descendant(state, folder_id, &shared_root)
        .await
        .map_err(|e| {
            tracing::error!("descendant walk: {e}");
            err(StatusCode::INTERNAL_SERVER_ERROR, "Internal server error")
        })?;
    if folder_id != shared_root && !descendant {
        return Err(err(StatusCode::NOT_FOUND, "Folder not found"));
    }

    let owner: Option<String> = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"ownerId\" FROM \"Folder\" WHERE \"id\" = $1"
    } else {
        "SELECT ownerId FROM Folder WHERE id = ?"
    })
    .bind(folder_id)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| {
        tracing::error!("folder lookup: {e}");
        err(StatusCode::INTERNAL_SERVER_ERROR, "Internal server error")
    })?
    .map(|f| f.get::<String, _>("ownerId"));
    let Some(owner_user_id) = owner else {
        return Err(err(StatusCode::NOT_FOUND, "Folder not found"));
    };

    Ok(FolderTokenAccess {
        owner_user_id,
        permission,
    })
}

/// `isFolderDescendant(folderId, ancestorId)` — naik dari folder ke akar,
/// cocokkan, cap kedalaman 100 (folder itu sendiri ikut diperiksa).
async fn is_folder_descendant(
    state: &AppState,
    folder_id: &str,
    ancestor_id: &str,
) -> Result<bool, sqlx::Error> {
    let mut current = Some(folder_id.to_string());
    let mut depth = 0;
    while let Some(id) = current {
        if depth > MAX_DEPTH {
            return Ok(false);
        }
        if id == ancestor_id {
            return Ok(true);
        }
        let row = sqlx::query(if cfg!(feature = "postgres") {
            "SELECT \"parentId\" FROM \"Folder\" WHERE \"id\" = $1"
        } else {
            "SELECT parentId FROM Folder WHERE id = ?"
        })
        .bind(&id)
        .fetch_optional(&state.db)
        .await?;
        current = row.and_then(|r| r.get::<Option<String>, _>("parentId"));
        depth += 1;
    }
    Ok(false)
}

/// `isFileAccessibleViaLink(fileId, token, password?)` — tanpa increment.
pub async fn is_file_accessible_via_link(
    state: &AppState,
    file_id: &str,
    token: Option<&str>,
    password: Option<&str>,
) -> bool {
    let access = match validate_link_access(state, token, password, false).await {
        Ok(a) => a,
        Err(_) => return false,
    };
    let share = &access.share;
    if share.shareable_type == "file" {
        return share.shareable_id == file_id;
    }
    if share.shareable_type != "folder" {
        return false;
    }
    let folder: Option<String> = match sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"folderId\" FROM \"File\" WHERE \"id\" = $1"
    } else {
        "SELECT folderId FROM File WHERE id = ?"
    })
    .bind(file_id)
    .fetch_optional(&state.db)
    .await
    {
        Ok(Some(r)) => r.get::<Option<String>, _>("folderId"),
        _ => return false,
    };
    let Some(folder_id) = folder else {
        return false;
    };
    is_folder_descendant(state, &folder_id, &share.shareable_id)
        .await
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_is_43_chars_base64url() {
        let t = generate_share_token();
        assert_eq!(t.len(), 43, "{t}");
        assert!(t
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'));
        assert!(!t.contains('='), "tanpa padding");
        assert_ne!(generate_share_token(), t, "acak");
    }

    #[test]
    fn link_password_hash_is_bcrypt_cost10() {
        let h = hash_link_password("rahasia");
        assert!(h.starts_with("$2b$10$"), "{h}");
        assert!(bcrypt::verify("rahasia", &h).unwrap());
        assert!(!bcrypt::verify("salah", &h).unwrap());
    }
}
