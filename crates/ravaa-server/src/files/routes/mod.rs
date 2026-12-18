//! Rute `/api/files/*` dan `/api/folders/*` — kontrak identik route Next.js lama.

pub mod bulk;
pub mod bulk_download;
pub mod bytes;
pub mod chunk;
pub mod comments;
pub mod content;
pub mod copy;
pub mod create;
pub mod cron;
pub mod duplicates;
pub mod folder_download;
pub mod folders;
pub mod item;
pub mod list;
pub mod photos;
pub mod recent;
pub mod search;
pub mod share;
pub mod shared;
pub mod starred;
pub mod stats;
pub mod tags;
pub mod thumb;
pub mod trash;
pub mod upload;
pub mod upload_folder;
pub mod versions;

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use axum::http::HeaderMap;
use sqlx::Row;

/// Hasil `getOwnerUserId`: pemilik untuk baris baru + sesi pelapor
/// (`None` = anonim via link share — activity tidak dicatat, ikut lama).
pub struct Actor {
    pub owner_id: String,
    pub session: Option<AuthUser>,
}

/// `getOwnerUserId(request, folderId)` — token query → jalur share
/// (`resolveFolderToken` requireEdit); selain itu wajib sesi (401), dengan
/// folderId → cek izin (404 tanpa akses / 403 view-only), pemilik = folder
/// owner bila ada, else user sesi.
///
/// Pesan 403 view-only dikirim oleh caller (tiap rute punya teks berbeda:
/// upload `"You don't have permission to upload to this folder"`,
/// create `"You don't have permission to create files in this folder"`,
/// chunk `"No upload permission"`).
pub async fn resolve_actor(
    state: &AppState,
    headers: &HeaderMap,
    query_token: Option<&str>,
    folder_id: Option<&str>,
    view_forbidden_msg: &str,
) -> ApiResult<Actor> {
    if let Some(token) = query_token.filter(|t| !t.is_empty()) {
        let access =
            crate::files::share_link::resolve_folder_token(state, Some(token), folder_id, true)
                .await
                .map_err(|(status, msg)| api_error_from(status, msg))?;
        return Ok(Actor {
            owner_id: access.owner_user_id,
            session: None,
        });
    }

    let user = crate::auth::user_from_headers(state, headers)
        .await
        .ok_or_else(|| ApiError::unauthorized("Unauthorized"))?;

    if let Some(folder_id) = folder_id {
        let perm = crate::files::permission::folder_permission(state, &user.id, Some(folder_id))
            .await
            .map_err(ApiError::Sqlx)?;
        match perm {
            None => return Err(ApiError::not_found("Folder not found")),
            Some(crate::files::permission::Permission::View) => {
                return Err(ApiError::forbidden(view_forbidden_msg));
            }
            Some(_) => {}
        }
        let owner = sqlx::query(if cfg!(feature = "postgres") {
            "SELECT \"ownerId\" FROM \"Folder\" WHERE \"id\" = $1"
        } else {
            "SELECT ownerId FROM Folder WHERE id = ?"
        })
        .bind(folder_id)
        .fetch_optional(&state.db)
        .await
        .map_err(ApiError::Sqlx)?
        .map(|r| r.get::<String, _>("ownerId"));
        // `folder?.ownerId || user.id` — folder tak ada (tapi izin lolos)
        // mustahil terjadi; tetap pakai fallback user sesi.
        return Ok(Actor {
            owner_id: owner.unwrap_or_else(|| user.id.clone()),
            session: Some(user),
        });
    }

    Ok(Actor {
        owner_id: user.id.clone(),
        session: Some(user),
    })
}

/// Ubah `(status, pesan)` dari share-link menjadi `ApiError` — `ApiError`
/// sudah membungkus `{success:false, error}`.
pub fn api_error_from(status: axum::http::StatusCode, msg: String) -> ApiError {
    use axum::http::StatusCode;
    match status {
        StatusCode::BAD_REQUEST => ApiError::bad_request(msg),
        StatusCode::UNAUTHORIZED => ApiError::unauthorized(msg),
        StatusCode::FORBIDDEN => ApiError::forbidden(msg),
        StatusCode::NOT_FOUND => ApiError::not_found(msg),
        StatusCode::CONFLICT => ApiError::conflict(msg),
        StatusCode::GONE => ApiError::gone(msg),
        StatusCode::TOO_MANY_REQUESTS => ApiError::too_many_requests(msg),
        _ => ApiError::internal(msg),
    }
}
