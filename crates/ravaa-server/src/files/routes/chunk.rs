//! `GET|POST /api/files/chunk` — upload potongan (resume via `.part`).
//!
//! Quirk yang dipertahankan:
//! - **tanpa kuota, tanpa activity, tanpa indeks konten, tanpa dedup nama**
//!   (rute lama memang tidak memanggil semua itu);
//! - nama baris DB = leaf **mentah** `fileName` (tanpa sanitasi), sedangkan
//!   nama di disk = `<ms>_<sanitasi>`;
//! - `parseInt(x, 10)` → `NaN` tidak pernah jadi chunk terakhir;
//! - kegagalan apa pun → **500 dengan `e.message` mentah** (bocor);
//! - `folderId` gagal di-resolve → fallback ke direktori user (ditelan);
//! - dir `.chunks` memakai `config.upload_dir` (lama: hardcoded
//!   `cwd/data/uploads/.chunks` — identik pada konfigurasi default).

use axum::{
    extract::{Multipart, Query, State},
    http::HeaderMap,
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::error::{ApiError, ApiResult};
use crate::files::{routes::resolve_actor, serialize, storage};
use crate::state::AppState;

#[derive(Debug, Default, Deserialize)]
pub struct ChunkQuery {
    pub token: Option<String>,
    #[serde(rename = "fileId")]
    pub file_id: Option<String>,
    #[serde(rename = "folderId")]
    pub folder_id: Option<String>,
}

fn chunk_dir(state: &AppState) -> std::path::PathBuf {
    state.config.upload_dir.join(".chunks")
}

async fn ensure_chunk_dir(state: &AppState) -> Result<(), ApiError> {
    let dir = chunk_dir(state);
    if tokio::fs::try_exists(&dir).await.unwrap_or(false) {
        return Ok(());
    }
    #[cfg(unix)]
    {
        tokio::fs::DirBuilder::new()
            .mode(0o700)
            .recursive(true)
            .create(&dir)
            .await
            .map_err(|e| ApiError::internal_leaky(format!("mkdir chunks: {e}")))?;
    }
    #[cfg(not(unix))]
    {
        tokio::fs::create_dir_all(&dir)
            .await
            .map_err(|e| ApiError::internal_leaky(format!("mkdir chunks: {e}")))?;
    }
    Ok(())
}

/// `parseInt(s, 10)` JS — radix 10 EKSPLISIT (route chunk lama memakai
/// `parseInt(x, 10)`): `0x10` → NaN, bukan 16.
fn parse_int10(s: &str) -> Option<i64> {
    let t = s.trim_start();
    let (neg, rest) = match t.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, t),
    };
    let rest = rest.strip_prefix('+').unwrap_or(rest);
    let head: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    if head.is_empty() {
        return None;
    }
    let n: i64 = head.parse().ok()?;
    Some(if neg { -n } else { n })
}

/// `GET /api/files/chunk?fileId=` — offset resume `.part`.
#[utoipa::path(
    get,
    path = "/api/files/chunk",
    tag = "files",
    security(("ravaa_session" = [])),
    responses(
        (status = 200, description = "Berhasil", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
    )
)]
pub async fn get(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<ChunkQuery>,
) -> ApiResult<Json<Value>> {
    let Some(file_id) = q.file_id.as_deref().filter(|s| !s.is_empty()) else {
        return Err(ApiError::bad_request("fileId required"));
    };

    // Auth: token share ATAU sesi (folderId selalu null di GET).
    resolve_actor(
        &state,
        &headers,
        q.token.as_deref(),
        None,
        "No upload permission",
    )
    .await?;

    ensure_chunk_dir(&state).await?;
    let part = chunk_dir(&state).join(format!("{file_id}.part"));
    let offset = match tokio::fs::metadata(&part).await {
        Ok(m) => m.len() as i64,
        Err(_) => 0,
    };
    Ok(Json(
        json!({ "success": true, "data": { "offset": offset } }),
    ))
}

#[derive(Debug, Default, Deserialize)]
pub struct ChunkPostQuery {
    pub token: Option<String>,
    #[serde(rename = "folderId")]
    pub folder_id: Option<String>,
}

/// `POST /api/files/chunk` — terima satu potongan; potongan terakhir →
/// rakit jadi file final + insert baris File.
#[utoipa::path(
    post,
    path = "/api/files/chunk",
    tag = "files",
    security(("ravaa_session" = [])),
    request_body = Value,
    responses(
        (status = 200, description = "Berhasil", body = Value),
        (status = 400, description = "Permintaan tidak valid", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
    )
)]
pub async fn post(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<ChunkPostQuery>,
    mut multipart: Multipart,
) -> ApiResult<Json<Value>> {
    post_inner(&state, &headers, &q, &mut multipart).await
}

async fn post_inner(
    state: &AppState,
    headers: &HeaderMap,
    q: &ChunkPostQuery,
    multipart: &mut Multipart,
) -> ApiResult<Json<Value>> {
    // 1. parse field — chunk dibaca penuh ke memori (Buffer.from(arrayBuffer)
    //    di kode lama juga menampung seluruh chunk; ukuran ~2 MB).
    let mut chunk_bytes: Option<Vec<u8>> = None;
    let mut file_id: Option<String> = None;
    let mut chunk_index_str: Option<String> = None;
    let mut total_chunks_str: Option<String> = None;
    let mut file_name: Option<String> = None;
    let mut form_folder: Option<String> = None;
    let mut chunk_content_type: Option<String> = None;
    let mut chunk_file_name: Option<String> = None;
    // Protokol baru (paralel): ukuran total + offset byte chunk ini.
    // Tanpa keduanya → perilaku lama (append berurutan).
    let mut file_size: Option<i64> = None;
    let mut chunk_offset: Option<i64> = None;

    while let Some(mut field) = multipart
        .next_field()
        .await
        .map_err(|e| ApiError::bad_request(format!("multipart: {e}")))?
    {
        let name = field.name().map(|s| s.to_string()).unwrap_or_default();
        match name.as_str() {
            "chunk" => {
                chunk_content_type = field.content_type().map(|s| s.to_string());
                chunk_file_name = field.file_name().map(|s| s.to_string());
                let mut buf: Vec<u8> = Vec::new();
                while let Some(c) = field
                    .chunk()
                    .await
                    .map_err(|e| ApiError::internal_leaky(format!("{e}")))?
                {
                    buf.extend_from_slice(&c);
                }
                chunk_bytes = Some(buf);
            }
            "fileId" => file_id = field.text().await.ok(),
            "chunkIndex" => chunk_index_str = field.text().await.ok(),
            "totalChunks" => total_chunks_str = field.text().await.ok(),
            "fileName" => file_name = field.text().await.ok(),
            "folderId" => form_folder = field.text().await.ok(),
            "fileSize" => file_size = field.text().await.ok().and_then(|t| t.trim().parse().ok()),
            "chunkOffset" => {
                chunk_offset = field.text().await.ok().and_then(|t| t.trim().parse().ok())
            }
            _ => {}
        }
    }

    // Cek kelengkapan identik: `!chunk || !fileId || idx === null || total === null`.
    if chunk_bytes.is_none()
        || file_id.as_deref().unwrap_or("").is_empty()
        || chunk_index_str.is_none()
        || total_chunks_str.is_none()
    {
        return Err(ApiError::bad_request(
            "Missing chunk/fileId/chunkIndex/totalChunks",
        ));
    }
    let chunk_bytes = chunk_bytes.unwrap();
    let file_id = file_id.unwrap();
    let (Some(chunk_index_str), Some(total_chunks_str)) = (chunk_index_str, total_chunks_str)
    else {
        return Err(ApiError::bad_request(
            "Missing chunk/fileId/chunkIndex/totalChunks",
        ));
    };

    let file_name = file_name
        .or(chunk_file_name)
        .unwrap_or_else(|| "upload".to_string());
    let folder_id = form_folder
        .or_else(|| q.folder_id.clone())
        .filter(|s| !s.is_empty() && s != "null");

    let chunk_index = parse_int10(&chunk_index_str);
    let total_chunks = parse_int10(&total_chunks_str);

    // 2. auth + owner (folderId dari form/query)
    let actor = resolve_actor(
        state,
        headers,
        q.token.as_deref(),
        folder_id.as_deref(),
        "No upload permission",
    )
    .await?;

    // 3. tulis chunk ke `.part`.
    // Protokol lama: index 0 truncate, sisanya append (wajib berurutan).
    // Protokol baru (`fileSize`+`chunkOffset`): tulis di offset byte
    // chunk (seek) sehingga chunk boleh datang paralel/tidak
    // berurutan. Kontraknya: chunk TERAKHIR dikirim klien hanya
    // setelah semua chunk lain ter-ack — jadi saat len == fileSize
    // tidak ada hole yang tertutup. Selesai ditentukan oleh ukuran,
    // bukan semata indeks terakhir.
    ensure_chunk_dir(state).await?;
    let part_path = chunk_dir(state).join(format!("{file_id}.part"));

    if let Some(expected_size) = file_size.filter(|s| *s >= 0) {
        let offset = chunk_offset
            .filter(|o| *o >= 0)
            .unwrap_or_else(|| chunk_index.map(|ci| ci * (2 * 1024 * 1024)).unwrap_or(0));
        let mut opts = tokio::fs::OpenOptions::new();
        opts.write(true).create(true);
        #[cfg(unix)]
        opts.mode(0o600);
        let mut file = opts
            .open(&part_path)
            .await
            .map_err(|e| ApiError::internal_leaky(format!("{e}")))?;
        {
            use tokio::io::{AsyncSeekExt, AsyncWriteExt};
            file.seek(std::io::SeekFrom::Start(offset as u64))
                .await
                .map_err(|e| ApiError::internal_leaky(format!("{e}")))?;
            file.write_all(&chunk_bytes)
                .await
                .map_err(|e| ApiError::internal_leaky(format!("{e}")))?;
            file.flush()
                .await
                .map_err(|e| ApiError::internal_leaky(format!("{e}")))?;
        }
        drop(file);
        let part_len = tokio::fs::metadata(&part_path)
            .await
            .map(|m| m.len() as i64)
            .unwrap_or(0);
        if part_len < expected_size {
            return Ok(Json(json!({
                "success": true,
                "data": { "offset": part_len, "received": chunk_index }
            })));
        }
        if part_len > expected_size {
            // Kelebihan (mis. retry chunk terakhir) — potong ke ukuran pasti.
            let f = tokio::fs::OpenOptions::new()
                .write(true)
                .open(&part_path)
                .await
                .map_err(|e| ApiError::internal_leaky(format!("{e}")))?;
            f.set_len(expected_size as u64)
                .await
                .map_err(|e| ApiError::internal_leaky(format!("{e}")))?;
        }
        // Lanjut finalisasi di bawah.
    } else {
        let truncate = chunk_index == Some(0);
        let existed = tokio::fs::metadata(&part_path).await.is_ok();
        let mode_write = truncate || !existed;

        #[cfg(unix)]
        let mut file = {
            let mut opts = tokio::fs::OpenOptions::new();
            opts.write(true).mode(0o600);
            if mode_write {
                opts.create(true).truncate(true);
            } else {
                opts.append(true);
            }
            opts.open(&part_path)
                .await
                .map_err(|e| ApiError::internal_leaky(format!("{e}")))?
        };
        #[cfg(not(unix))]
        let mut file = {
            let mut opts = tokio::fs::OpenOptions::new();
            opts.write(true);
            if mode_write {
                opts.create(true).truncate(true);
            } else {
                opts.append(true);
            }
            opts.open(&part_path)
                .await
                .map_err(|e| ApiError::internal_leaky(format!("{e}")))?
        };
        {
            use tokio::io::AsyncWriteExt;
            file.write_all(&chunk_bytes)
                .await
                .map_err(|e| ApiError::internal_leaky(format!("{e}")))?;
            // `tokio::fs::File` men-buffer tulisan di memori — tanpa flush,
            // metadata/rename di bawah bisa jalan sebelum bytes sampai ke disk
            // (fileSize DB jadi basi, empiris: 4194304 vs 5242880).
            file.flush()
                .await
                .map_err(|e| ApiError::internal_leaky(format!("{e}")))?;
        }
        drop(file);

        // 4. bukan potongan terakhir → offset + received
        let is_last = match (chunk_index, total_chunks) {
            (Some(ci), Some(tc)) => ci == tc - 1,
            _ => false, // NaN → tak pernah last (quirk)
        };
        if !is_last {
            let offset = tokio::fs::metadata(&part_path)
                .await
                .map(|m| m.len() as i64)
                .unwrap_or(0);
            return Ok(Json(json!({
                "success": true,
                "data": { "offset": offset, "received": chunk_index }
            })));
        }
    }

    // 5. rakit final — tanpa kuota (rute lama tak mengecek).
    let final_size = tokio::fs::metadata(&part_path)
        .await
        .map_err(|e| ApiError::internal_leaky(format!("{e}")))?
        .len() as i64;

    let leaf = file_name
        .rsplit('/')
        .next()
        .unwrap_or(&file_name)
        .to_string();
    let final_name = storage::stored_file_name(&leaf);

    // targetDir: getUserDir(owner, null); folderId → getFolderDir (gagal = diam)
    let mut target_dir = storage::get_user_dir(state, &actor.owner_id, None)
        .await
        .unwrap_or_else(|_| state.config.upload_dir.join(&actor.owner_id));
    if let Some(fid) = &folder_id {
        if let Ok(d) = storage::get_folder_dir(state, &actor.owner_id, Some(fid), None).await {
            target_dir = d;
        }
    }
    storage::mkdir_0700(&target_dir).map_err(ApiError::internal_leaky)?;

    // relativePath terhadap upload_dir (path.relative lama) — dihitung
    // dari direktori tujuan sebelum file dipindah lewat backend.
    let relative = target_dir
        .strip_prefix(&state.config.upload_dir)
        .map_err(|e| ApiError::internal_leaky(format!("relative: {e}")))?
        .join(&final_name)
        .to_string_lossy()
        .replace('\\', "/");

    // Finalisasi lewat backend (lokal: rename; S3: unggah dari spool).
    storage::put_from_path(state, None, &relative, &part_path)
        .await
        .map_err(ApiError::internal_leaky)?;

    // 6. baris File — nama = leaf mentah, storageLocation null.
    let id = crate::util::new_id();
    let mime = chunk_content_type
        .filter(|m| !m.is_empty())
        .unwrap_or_else(|| "application/octet-stream".to_string());
    let now = crate::db::prisma_now();
    sqlx::query(if cfg!(feature = "postgres") {
        "INSERT INTO \"File\" (\"id\", \"name\", \"folderId\", \"ownerId\", \"filePath\", \"storageLocation\", \"mimeType\", \
         \"fileSize\", \"isStarred\", \"isTrashed\", \"contentHash\", \"createdAt\", \"updatedAt\") \
         VALUES ($1, $2, $3, $4, $5, NULL, $6, $7, false, false, NULL, $8::timestamptz, $9::timestamptz)"
    } else {
        "INSERT INTO File (id, name, folderId, ownerId, filePath, storageLocation, mimeType, \
         fileSize, isStarred, isTrashed, contentHash, createdAt, updatedAt) \
         VALUES (?, ?, ?, ?, ?, NULL, ?, ?, 0, 0, NULL, ?, ?)"
    })
    .bind(&id)
    .bind(&leaf)
    .bind(folder_id.as_deref())
    .bind(&actor.owner_id)
    .bind(&relative)
    .bind(&mime)
    .bind(final_size)
    .bind(&now)
    .bind(&now)
    .execute(&state.db)
    .await
    .map_err(|e| ApiError::internal_leaky(format!("{e}")))?;

    let row = super::item::fetch_file_row_raw(state, &id)
        .await?
        .ok_or_else(|| ApiError::internal_leaky("row hilang setelah insert".to_string()))?;

    Ok(Json(json!({
        "success": true,
        "data": { "file": serialize::file_json(&row) }
    })))
}
