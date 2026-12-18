//! `POST /api/files/create` — file teks baru / seed template Office.
//!
//! Urutan & pesan identik route lama, termasuk quirk: **kuota dicek lewat
//! `getServerAuth()` kedua** — sesi kosong → `404 "User not found"` bahkan
//! pada jalur token share (memang perilaku lama).

use axum::{
    extract::{Query, State},
    http::HeaderMap,
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::Row;

use crate::activity::{self, ActivityEvent};
use crate::error::{ApiError, ApiResult};
use crate::files::{
    content_index, naming,
    office_templates::{self, OfficeTemplateKind},
    permission, serialize, storage,
};
use crate::state::AppState;

#[derive(Debug, Default, Deserialize)]
pub struct CreateBody {
    pub name: Option<String>,
    pub content: Option<String>,
    #[serde(rename = "folderId")]
    pub folder_id: Option<String>,
    pub template: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct TokenQuery {
    pub token: Option<String>,
}

#[utoipa::path(
    post,
    path = "/api/files/create",
    tag = "files",
    security(("ravaa_session" = [])),
    request_body = Value,
    responses(
        (status = 200, description = "Berhasil", body = Value),
        (status = 400, description = "Permintaan tidak valid", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
        (status = 409, description = "Konflik (nama sudah dipakai)", body = Value),
    )
)]
pub async fn create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<TokenQuery>,
    Json(body): Json<CreateBody>,
) -> ApiResult<Json<Value>> {
    // 1. validasi template
    let template = match body.template.as_deref() {
        None => None,
        Some(t) => Some(
            OfficeTemplateKind::parse(t)
                .ok_or_else(|| ApiError::bad_request("Invalid template kind"))?,
        ),
    };

    // 2. nama wajib
    let name = body.name.unwrap_or_default();
    if name.is_empty() {
        return Err(ApiError::bad_request("File name is required"));
    }
    let content = body.content.unwrap_or_default();
    let folder_id = body.folder_id.filter(|f| !f.is_empty());
    let token = q.token.as_deref().filter(|t| !t.is_empty());

    // 3. izin: token share ATAU sesi
    let owner_id: String;
    if let Some(token) = token {
        let access = crate::files::share_link::resolve_folder_token(
            &state,
            Some(token),
            folder_id.as_deref(),
            true,
        )
        .await
        .map_err(|(s, m)| super::api_error_from(s, m))?;
        owner_id = access.owner_user_id;
    } else {
        let user = crate::auth::user_from_headers(&state, &headers)
            .await
            .ok_or_else(|| ApiError::unauthorized("Unauthorized"))?;
        if let Some(pid) = &folder_id {
            let perm = permission::folder_permission(&state, &user.id, Some(pid))
                .await
                .map_err(ApiError::Sqlx)?;
            match perm {
                None => return Err(ApiError::not_found("Folder not found")),
                Some(permission::Permission::View) => {
                    return Err(ApiError::forbidden(
                        "You don't have permission to create files in this folder",
                    ));
                }
                Some(_) => {}
            }
            // owner = folder.ownerId ?? user.id
            owner_id = sqlx::query(if cfg!(feature = "postgres") {
                "SELECT \"ownerId\" FROM \"Folder\" WHERE \"id\" = $1"
            } else {
                "SELECT ownerId FROM Folder WHERE id = ?"
            })
            .bind(pid)
            .fetch_optional(&state.db)
            .await
            .map_err(ApiError::Sqlx)?
            .map(|r| r.get::<String, _>("ownerId"))
            .unwrap_or_else(|| user.id.clone());
        } else {
            owner_id = user.id.clone();
        }
    }

    // 4. kuota — getServerAuth() KEDUA; null → 404 (quirk terdokumentasi).
    let quota_user = crate::auth::user_from_headers(&state, &headers)
        .await
        .ok_or_else(|| ApiError::not_found("User not found"))?;

    // 5. nama final: paksa ekstensi template, lalu dedup "name (1).ext"
    let final_base = match template {
        Some(kind) => {
            naming::force_template_extension(&name, office_templates::template(kind).extension)
        }
        None => name.clone(),
    };
    let final_name =
        naming::generate_unique_file_name(&state, &final_base, folder_id.as_deref(), &owner_id)
            .await
            .map_err(ApiError::Sqlx)?;

    // 6. bytes: template → decode OOXML base64; selain itu konten utf-8
    let (bytes, mime) = match template {
        Some(kind) => {
            let info = office_templates::template(kind);
            let decoded = base64::Engine::decode(
                &base64::engine::general_purpose::STANDARD,
                info.content_b64.trim(),
            )
            .map_err(|e| ApiError::internal(format!("template decode: {e}")))?;
            (decoded, info.mime_type.to_string())
        }
        None => (content.into_bytes(), "text/plain".to_string()),
    };

    // 7. tulis bytes (lokasi default, path relatif root)
    let rel_path =
        storage::generate_stored_path(&state, &owner_id, folder_id.as_deref(), &final_name, None)
            .await
            .map_err(ApiError::internal)?;
    let full = storage::resolve_full_path(&state, None, &rel_path)
        .await
        .map_err(ApiError::internal)?;
    storage::write_file_atomic(&full, &bytes)
        .await
        .map_err(ApiError::internal)?;

    // 8. baris File (storageLocation & contentHash tidak diisi — ikut lama)
    let id = crate::util::new_id();
    // Waktu: String ISO (`prisma_now`) untuk kedua backend — SQL PG memakai
    // cast `$n::timestamptz` sehingga bind text diterima.
    let now = crate::db::prisma_now();
    sqlx::query(if cfg!(feature = "postgres") {
        "INSERT INTO \"File\" (\"id\", \"name\", \"folderId\", \"ownerId\", \"filePath\", \"mimeType\", \"fileSize\", \
         \"isStarred\", \"isTrashed\", \"contentHash\", \"createdAt\", \"updatedAt\") \
         VALUES ($1, $2, $3, $4, $5, $6, $7, false, false, NULL, $8::timestamptz, $9::timestamptz)"
    } else {
        "INSERT INTO File (id, name, folderId, ownerId, filePath, mimeType, fileSize, \
         isStarred, isTrashed, contentHash, createdAt, updatedAt) \
         VALUES (?, ?, ?, ?, ?, ?, ?, 0, 0, NULL, ?, ?)"
    })
    .bind(&id)
    .bind(&final_name)
    .bind(folder_id.as_deref())
    .bind(&owner_id)
    .bind(&rel_path)
    .bind(&mime)
    .bind(bytes.len() as i64)
    .bind(now.as_str())
    .bind(now.as_str())
    .execute(&state.db)
    .await
    .map_err(|e| {
        // gagal insert → bersihkan bytes agar tidak jadi orphan
        let state_c = state.clone();
        let rel_c = rel_path.clone();
        tokio::spawn(async move {
            storage::delete_file_bytes(&state_c, &rel_c, None).await;
        });
        ApiError::Sqlx(e)
    })?;

    // 9. side effect: indeks konten + activity (hanya bila ada sesi)
    let row = super::item::fetch_file_row_raw(&state, &id)
        .await?
        .ok_or_else(|| ApiError::internal("row hilang setelah insert"))?;
    let fp: String = row.get("filePath");
    let nm: String = row.get("name");
    let mt: String = row.get("mimeType");
    let sz: i64 = row.get("fileSize");
    let _ = content_index::index_file_content(
        &state,
        &content_index::FileIndexInput {
            id: &id,
            file_path: &fp,
            name: &nm,
            mime_type: &mt,
            file_size: sz,
        },
    )
    .await;

    // logActivity selalu tercapai di sini: sesi kosong pada jalur token sudah
    // 404 "User not found" di langkah 4 (perilaku lama).
    activity::log(
        &state,
        ActivityEvent {
            user_id: quota_user.id.clone(),
            action: "create".into(),
            target_type: "file".into(),
            target_id: Some(id.clone()),
            target_name: Some(final_name.clone()),
            details: None,
        },
    );

    Ok(Json(json!({
        "success": true,
        "data": { "file": serialize::file_json(&row) }
    })))
}
