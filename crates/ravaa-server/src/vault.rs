//! Vault E2E opt-in (pribadi) — Fase 1 E2E Encryption.
//!
//! Desain zero-knowledge versi sederhana:
//! - Browser membangkitkan kunci vault acak, membungkusnya dengan KEK
//!   hasil PBKDF2(password vault) — server hanya menyimpan `salt`,
//!   `wrappedKey`, `wrapIv`, dan jumlah iterasi. Password dan kunci asli
//!   tidak pernah menyentuh server (tidak ada endpoint yang menerimanya).
//! - Metadata file (nama, mime, ukuran asli, iv, file key terbungkus)
//!   dienkripsi browser → disimpan sebagai `metaCipher`/`metaIv`.
//! - Isi file dienkripsi browser (AES-GCM per file) → blob ciphertext
//!   di-upload ke `PUT /api/vault/files/{id}/blob`, disimpan di disk
//!   `uploads/vault/{userId}/{id}.bin`, diunduh kembali untuk dekripsi.
//! - Tanpa recovery: lupa password vault = kunci tidak bisa dibuka.
//!
//! Batasan fase ini (disengaja): blob dibaca/di-`Bytes`-buffer di memori
//! (client membatasi ukuran plaintext); preview didekripsi di browser,
//! dan pencarian vault berjalan client-side atas metadata yang sudah
//! terdekripsi di memori tab (`lib/vault-search.ts` di frontend) —
//! search server-side dan WebDAV untuk vault tidak didukung karena
//! keduanya butuh plaintext yang memang tidak pernah dimiliki server.

use axum::{
    body::Bytes,
    extract::{Extension, Path, Query, State},
    http::{header, HeaderMap, HeaderValue},
    response::{IntoResponse, Response},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::Row;
use std::collections::HashMap;
use std::path::PathBuf;

use crate::auth::AuthUser;
use crate::db::prisma_now;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use crate::util::new_id;

/// Iterasi PBKDF2 minimum yang diterima server (client memakai 600rb).
const KDF_MIN: i64 = 100_000;
const KDF_MAX: i64 = 5_000_000;

// ── Query ganda backend ───────────────────────────────────────────────────

#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
mod q {
    pub const KEY_SELECT: &str =
        "SELECT id, userId, salt, wrappedKey, wrapIv, kdfIterations, publicKey, wrappedPrivateKey, privateWrapIv, createdAt, updatedAt \
         FROM VaultKey WHERE userId = ?";
    pub const KEY_INSERT: &str =
        "INSERT INTO VaultKey (id, userId, salt, wrappedKey, wrapIv, kdfIterations, publicKey, wrappedPrivateKey, privateWrapIv, createdAt, updatedAt) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)";
    pub const KEY_UPDATE: &str =
        "UPDATE VaultKey SET salt = ?, wrappedKey = ?, wrapIv = ?, kdfIterations = ?, \
         publicKey = COALESCE(?, publicKey), wrappedPrivateKey = COALESCE(?, wrappedPrivateKey), \
         privateWrapIv = COALESCE(?, privateWrapIv), updatedAt = ? \
         WHERE userId = ?";
    pub const FILE_SELECT_BY_ID: &str =
        "SELECT id, userId, metaCipher, metaIv, size, createdAt, updatedAt \
         FROM VaultFile WHERE id = ?";
    pub const SHARE_INSERT: &str =
        "INSERT INTO VaultShare (id, vaultFileId, ownerId, recipientId, wrappedFileKey, metaCipher, metaIv, createdAt, updatedAt) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?) \
         ON CONFLICT(vaultFileId, recipientId) DO UPDATE SET \
         wrappedFileKey = excluded.wrappedFileKey, metaCipher = excluded.metaCipher, \
         metaIv = excluded.metaIv, updatedAt = excluded.updatedAt";
    pub const SHARE_SELECT: &str =
        "SELECT id, recipientId, wrappedFileKey, metaCipher, metaIv, createdAt \
         FROM VaultShare WHERE vaultFileId = ? AND recipientId = ?";
    pub const SHARE_LIST: &str = "SELECT id, recipientId, createdAt FROM VaultShare \
         WHERE vaultFileId = ? AND ownerId = ? ORDER BY createdAt DESC";
    pub const SHARE_DELETE: &str =
        "DELETE FROM VaultShare WHERE id = ? AND vaultFileId = ? AND ownerId = ?";
    pub const SHARE_EXISTS: &str =
        "SELECT id FROM VaultShare WHERE vaultFileId = ? AND recipientId = ? LIMIT 1";
    pub const SHARED_WITH_ME: &str =
        "SELECT s.id AS sid, s.vaultFileId AS fid, s.wrappedFileKey AS wrapped_file_key, \
         s.metaCipher AS meta_cipher, s.metaIv AS meta_iv, s.ownerId AS owner_id, \
         s.createdAt AS share_created_at, f.size AS fsize, f.createdAt AS file_created_at \
         FROM VaultShare s JOIN VaultFile f ON f.id = s.vaultFileId \
         WHERE s.recipientId = ? ORDER BY s.createdAt DESC";
    pub const USER_ID_BY_EMAIL: &str = "SELECT id FROM User WHERE email = ?";
    pub const USER_EMAIL_BY_ID: &str = "SELECT email FROM User WHERE id = ?";
    pub const FILE_LIST: &str =
        "SELECT id, userId, metaCipher, metaIv, size, createdAt, updatedAt \
         FROM VaultFile WHERE userId = ? ORDER BY createdAt DESC";
    pub const FILE_SELECT: &str =
        "SELECT id, userId, metaCipher, metaIv, size, createdAt, updatedAt \
         FROM VaultFile WHERE id = ? AND userId = ?";
    pub const FILE_INSERT: &str =
        "INSERT INTO VaultFile (id, userId, metaCipher, metaIv, size, createdAt, updatedAt) \
         VALUES (?, ?, ?, ?, ?, ?, ?)";
    pub const FILE_DELETE: &str = "DELETE FROM VaultFile WHERE id = ? AND userId = ?";
}

#[cfg(feature = "postgres")]
mod q {
    pub const KEY_SELECT: &str =
        "SELECT \"id\", \"userId\", \"salt\", \"wrappedKey\", \"wrapIv\", \"kdfIterations\", \"publicKey\", \"wrappedPrivateKey\", \"privateWrapIv\", \"createdAt\", \"updatedAt\" \
         FROM \"VaultKey\" WHERE \"userId\" = $1";
    pub const KEY_INSERT: &str =
        "INSERT INTO \"VaultKey\" (\"id\", \"userId\", \"salt\", \"wrappedKey\", \"wrapIv\", \"kdfIterations\", \"publicKey\", \"wrappedPrivateKey\", \"privateWrapIv\", \"createdAt\", \"updatedAt\") \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)";
    pub const KEY_UPDATE: &str =
        "UPDATE \"VaultKey\" SET \"salt\" = $1, \"wrappedKey\" = $2, \"wrapIv\" = $3, \"kdfIterations\" = $4, \
         \"publicKey\" = COALESCE($5, \"publicKey\"), \"wrappedPrivateKey\" = COALESCE($6, \"wrappedPrivateKey\"), \
         \"privateWrapIv\" = COALESCE($7, \"privateWrapIv\"), \"updatedAt\" = $8 \
         WHERE \"userId\" = $9";
    pub const FILE_SELECT_BY_ID: &str =
        "SELECT \"id\", \"userId\", \"metaCipher\", \"metaIv\", \"size\", \"createdAt\", \"updatedAt\" \
         FROM \"VaultFile\" WHERE \"id\" = $1";
    pub const SHARE_INSERT: &str =
        "INSERT INTO \"VaultShare\" (\"id\", \"vaultFileId\", \"ownerId\", \"recipientId\", \"wrappedFileKey\", \"metaCipher\", \"metaIv\", \"createdAt\", \"updatedAt\") \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) \
         ON CONFLICT(\"vaultFileId\", \"recipientId\") DO UPDATE SET \
         \"wrappedFileKey\" = EXCLUDED.\"wrappedFileKey\", \"metaCipher\" = EXCLUDED.\"metaCipher\", \
         \"metaIv\" = EXCLUDED.\"metaIv\", \"updatedAt\" = EXCLUDED.\"updatedAt\"";
    pub const SHARE_SELECT: &str =
        "SELECT \"id\", \"recipientId\", \"wrappedFileKey\", \"metaCipher\", \"metaIv\", \"createdAt\" \
         FROM \"VaultShare\" WHERE \"vaultFileId\" = $1 AND \"recipientId\" = $2";
    pub const SHARE_LIST: &str =
        "SELECT \"id\", \"recipientId\", \"createdAt\" FROM \"VaultShare\" \
         WHERE \"vaultFileId\" = $1 AND \"ownerId\" = $2 ORDER BY \"createdAt\" DESC";
    pub const SHARE_DELETE: &str =
        "DELETE FROM \"VaultShare\" WHERE \"id\" = $1 AND \"vaultFileId\" = $2 AND \"ownerId\" = $3";
    pub const SHARE_EXISTS: &str =
        "SELECT \"id\" FROM \"VaultShare\" WHERE \"vaultFileId\" = $1 AND \"recipientId\" = $2 LIMIT 1";
    pub const SHARED_WITH_ME: &str =
        "SELECT s.\"id\" AS sid, s.\"vaultFileId\" AS fid, s.\"wrappedFileKey\" AS wrapped_file_key, \
         s.\"metaCipher\" AS meta_cipher, s.\"metaIv\" AS meta_iv, s.\"ownerId\" AS owner_id, \
         s.\"createdAt\" AS share_created_at, f.\"size\" AS fsize, f.\"createdAt\" AS file_created_at \
         FROM \"VaultShare\" s JOIN \"VaultFile\" f ON f.\"id\" = s.\"vaultFileId\" \
         WHERE s.\"recipientId\" = $1 ORDER BY s.\"createdAt\" DESC";
    pub const USER_ID_BY_EMAIL: &str = "SELECT \"id\" FROM \"User\" WHERE \"email\" = $1";
    pub const USER_EMAIL_BY_ID: &str = "SELECT \"email\" FROM \"User\" WHERE \"id\" = $1";
    pub const FILE_LIST: &str =
        "SELECT \"id\", \"userId\", \"metaCipher\", \"metaIv\", \"size\", \"createdAt\", \"updatedAt\" \
         FROM \"VaultFile\" WHERE \"userId\" = $1 ORDER BY \"createdAt\" DESC";
    pub const FILE_SELECT: &str =
        "SELECT \"id\", \"userId\", \"metaCipher\", \"metaIv\", \"size\", \"createdAt\", \"updatedAt\" \
         FROM \"VaultFile\" WHERE \"id\" = $1 AND \"userId\" = $2";
    pub const FILE_INSERT: &str =
        "INSERT INTO \"VaultFile\" (\"id\", \"userId\", \"metaCipher\", \"metaIv\", \"size\", \"createdAt\", \"updatedAt\") \
         VALUES ($1, $2, $3, $4, $5, $6, $7)";
    pub const FILE_DELETE: &str = "DELETE FROM \"VaultFile\" WHERE \"id\" = $1 AND \"userId\" = $2";
}

// ── Serialisasi baris ─────────────────────────────────────────────────────

macro_rules! define_vault_json {
    ($t:ty) => {
        fn vault_key_json(r: &$t) -> Value {
            json!({
                "id": r.try_get::<String, _>("id").unwrap_or_default(),
                "userId": r.try_get::<String, _>("userId").unwrap_or_default(),
                "salt": r.try_get::<String, _>("salt").unwrap_or_default(),
                "wrappedKey": r.try_get::<String, _>("wrappedKey").unwrap_or_default(),
                "wrapIv": r.try_get::<String, _>("wrapIv").unwrap_or_default(),
                "kdfIterations": r.try_get::<i64, _>("kdfIterations").unwrap_or(0),
                "publicKey": r.try_get::<Option<String>, _>("publicKey").unwrap_or(None),
                "wrappedPrivateKey": r.try_get::<Option<String>, _>("wrappedPrivateKey").unwrap_or(None),
                "privateWrapIv": r.try_get::<Option<String>, _>("privateWrapIv").unwrap_or(None),
                "createdAt": r.try_get::<String, _>("createdAt").unwrap_or_default(),
                "updatedAt": r.try_get::<String, _>("updatedAt").unwrap_or_default(),
            })
        }

        fn vault_file_json(r: &$t) -> Value {
            json!({
                "id": r.try_get::<String, _>("id").unwrap_or_default(),
                "userId": r.try_get::<String, _>("userId").unwrap_or_default(),
                "metaCipher": r.try_get::<String, _>("metaCipher").unwrap_or_default(),
                "metaIv": r.try_get::<String, _>("metaIv").unwrap_or_default(),
                // Ukuran ciphertext sebagai number (bukan BigInt Prisma).
                "size": r.try_get::<i64, _>("size").unwrap_or(0),
                "createdAt": r.try_get::<String, _>("createdAt").unwrap_or_default(),
                "updatedAt": r.try_get::<String, _>("updatedAt").unwrap_or_default(),
            })
        }
    };
}

#[cfg(not(feature = "postgres"))]
define_vault_json!(sqlx::sqlite::SqliteRow);

#[cfg(feature = "postgres")]
define_vault_json!(sqlx::postgres::PgRow);

// ── Helper ────────────────────────────────────────────────────────────────

/// Path blob di disk untuk satu entri — `id`/`user_id` berasal dari DB
/// (cuid buatan server), aman dipakai sebagai nama segmen path.
fn blob_path(state: &AppState, user_id: &str, entry_id: &str) -> PathBuf {
    state
        .config
        .upload_dir
        .join("vault")
        .join(user_id)
        .join(format!("{entry_id}.bin"))
}

/// Validasi field kriptografi dari client: tidak kosong, tanpa spasi,
/// dan tidak melebihi batas wajar (melindungi DB dari payload gila).
fn check_field(name: &str, value: &str, max: usize) -> ApiResult<()> {
    if value.trim().is_empty() || value.len() > max {
        return Err(ApiError::bad_request(format!("{name} tidak valid")));
    }
    Ok(())
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct KeyPackageBody {
    pub salt: Option<String>,
    #[serde(rename = "wrappedKey")]
    pub wrapped_key: Option<String>,
    #[serde(rename = "wrapIv")]
    pub wrap_iv: Option<String>,
    #[serde(rename = "kdfIterations")]
    pub kdf_iterations: Option<i64>,
    /// Kunci publik RSA-OAEP (SPKI base64) — opsional, untuk vault lama.
    #[serde(rename = "publicKey")]
    pub public_key: Option<String>,
    /// Kunci privat PKCS8 yang dibungkus kunci vault (base64).
    #[serde(rename = "wrappedPrivateKey")]
    pub wrapped_private_key: Option<String>,
    #[serde(rename = "privateWrapIv")]
    pub private_wrap_iv: Option<String>,
}

/// Hasil validasi body key-package (field RSA opsional).
struct ValidatedKey {
    salt: String,
    wrapped: String,
    iv: String,
    iterations: i64,
    public_key: Option<String>,
    wrapped_private: Option<String>,
    private_iv: Option<String>,
}

fn validate_key_body(body: &KeyPackageBody) -> ApiResult<ValidatedKey> {
    let salt = body.salt.as_deref().unwrap_or("");
    let wrapped = body.wrapped_key.as_deref().unwrap_or("");
    let iv = body.wrap_iv.as_deref().unwrap_or("");
    check_field("salt", salt, 512)?;
    check_field("wrappedKey", wrapped, 512)?;
    check_field("wrapIv", iv, 128)?;
    let iterations = body.kdf_iterations.unwrap_or(0);
    if !(KDF_MIN..=KDF_MAX).contains(&iterations) {
        return Err(ApiError::bad_request("kdfIterations tidak valid"));
    }
    if let Some(pk) = &body.public_key {
        check_field("publicKey", pk, 4096)?;
    }
    if let Some(wp) = &body.wrapped_private_key {
        check_field("wrappedPrivateKey", wp, 8192)?;
    }
    if let Some(piv) = &body.private_wrap_iv {
        check_field("privateWrapIv", piv, 128)?;
    }
    Ok(ValidatedKey {
        salt: salt.to_string(),
        wrapped: wrapped.to_string(),
        iv: iv.to_string(),
        iterations,
        public_key: body.public_key.clone(),
        wrapped_private: body.wrapped_private_key.clone(),
        private_iv: body.private_wrap_iv.clone(),
    })
}

async fn select_key(state: &AppState, user_id: &str) -> ApiResult<Option<Value>> {
    let row = sqlx::query(q::KEY_SELECT)
        .bind(user_id)
        .fetch_optional(&state.db)
        .await?;
    Ok(row.as_ref().map(vault_key_json))
}

async fn select_file(state: &AppState, user_id: &str, entry_id: &str) -> ApiResult<Option<Value>> {
    let row = sqlx::query(q::FILE_SELECT)
        .bind(entry_id)
        .bind(user_id)
        .fetch_optional(&state.db)
        .await?;
    Ok(row.as_ref().map(vault_file_json))
}

async fn select_file_by_id(state: &AppState, entry_id: &str) -> ApiResult<Option<Value>> {
    let row = sqlx::query(q::FILE_SELECT_BY_ID)
        .bind(entry_id)
        .fetch_optional(&state.db)
        .await?;
    Ok(row.as_ref().map(vault_file_json))
}

async fn user_id_by_email(state: &AppState, email: &str) -> ApiResult<Option<String>> {
    let row = sqlx::query(q::USER_ID_BY_EMAIL)
        .bind(email)
        .fetch_optional(&state.db)
        .await?;
    Ok(row.map(|r| r.get::<String, _>("id")))
}

async fn user_email_by_id(state: &AppState, user_id: &str) -> ApiResult<Option<String>> {
    let row = sqlx::query(q::USER_EMAIL_BY_ID)
        .bind(user_id)
        .fetch_optional(&state.db)
        .await?;
    Ok(row.map(|r| r.get::<String, _>("email")))
}

// ── Key package ───────────────────────────────────────────────────────────

/// `GET /api/vault/key-package` — bahan buka kunci milik sesi sendiri.
/// Belum setup → `{exists:false, ...null}` (200, bukan 404, agar UI
/// bisa langsung bercabang setup vs unlock).
#[utoipa::path(
    get,
    path = "/api/vault/key-package",
    tag = "vault",
    security(("ravaa_session" = [])),
    responses(
        (status = 200, description = "Paket kunci vault (exists=false bila belum setup)", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
    )
)]
pub async fn get_key_package(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> ApiResult<Json<Value>> {
    match select_key(&state, &user.id).await? {
        Some(key) => Ok(Json(json!({
            "success": true,
            "data": { "exists": true, "keyPackage": key },
        }))),
        None => Ok(Json(json!({
            "success": true,
            "data": { "exists": false, "keyPackage": null },
        }))),
    }
}

/// `POST /api/vault/key-package` — setup vault pertama kali (409 bila
/// sudah ada; ganti password memakai PATCH).
#[utoipa::path(
    post,
    path = "/api/vault/key-package",
    tag = "vault",
    security(("ravaa_session" = [])),
    request_body = KeyPackageBody,
    responses(
        (status = 200, description = "Vault dibuat", body = Value),
        (status = 400, description = "Payload tidak valid", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
        (status = 409, description = "Vault sudah dibuat", body = Value),
    )
)]
pub async fn create_key_package(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Json(body): Json<KeyPackageBody>,
) -> ApiResult<Json<Value>> {
    let v = validate_key_body(&body)?;
    if select_key(&state, &user.id).await?.is_some() {
        return Err(ApiError::conflict("Vault sudah dibuat"));
    }
    let now = prisma_now();
    sqlx::query(q::KEY_INSERT)
        .bind(new_id())
        .bind(&user.id)
        .bind(&v.salt)
        .bind(&v.wrapped)
        .bind(&v.iv)
        .bind(v.iterations)
        .bind(&v.public_key)
        .bind(&v.wrapped_private)
        .bind(&v.private_iv)
        .bind(&now)
        .bind(&now)
        .execute(&state.db)
        .await?;
    let key = select_key(&state, &user.id).await?.unwrap_or(Value::Null);
    Ok(Json(
        json!({ "success": true, "data": { "keyPackage": key } }),
    ))
}

/// `PATCH /api/vault/key-package` — bungkus ulang kunci dengan password
/// baru (ganti password vault). Client mengirim salt+wrap baru; kunci
/// vault asli tidak berubah sehingga file lama tetap bisa dibuka.
#[utoipa::path(
    patch,
    path = "/api/vault/key-package",
    tag = "vault",
    security(("ravaa_session" = [])),
    request_body = KeyPackageBody,
    responses(
        (status = 200, description = "Paket kunci diperbarui", body = Value),
        (status = 400, description = "Payload tidak valid", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
        (status = 404, description = "Vault belum dibuat", body = Value),
    )
)]
pub async fn update_key_package(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Json(body): Json<KeyPackageBody>,
) -> ApiResult<Json<Value>> {
    let v = validate_key_body(&body)?;
    if select_key(&state, &user.id).await?.is_none() {
        return Err(ApiError::not_found("Vault belum dibuat"));
    }
    sqlx::query(q::KEY_UPDATE)
        .bind(&v.salt)
        .bind(&v.wrapped)
        .bind(&v.iv)
        .bind(v.iterations)
        .bind(&v.public_key)
        .bind(&v.wrapped_private)
        .bind(&v.private_iv)
        .bind(prisma_now())
        .bind(&user.id)
        .execute(&state.db)
        .await?;
    let key = select_key(&state, &user.id).await?.unwrap_or(Value::Null);
    Ok(Json(
        json!({ "success": true, "data": { "keyPackage": key } }),
    ))
}

// ── File vault ────────────────────────────────────────────────────────────

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct CreateFileBody {
    #[serde(rename = "metaCipher")]
    pub meta_cipher: Option<String>,
    #[serde(rename = "metaIv")]
    pub meta_iv: Option<String>,
    pub size: Option<i64>,
}

/// `POST /api/vault/files` — daftarkan metadata terenkripsi satu file.
/// Blob-nya di-upload menyusul ke `PUT .../blob` (urutan ini supaya
/// client gagal di tengah bisa membersihkan entri yatim).
#[utoipa::path(
    post,
    path = "/api/vault/files",
    tag = "vault",
    security(("ravaa_session" = [])),
    request_body = CreateFileBody,
    responses(
        (status = 200, description = "Entri vault dibuat", body = Value),
        (status = 400, description = "Payload tidak valid", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
    )
)]
pub async fn create_file(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Json(body): Json<CreateFileBody>,
) -> ApiResult<Json<Value>> {
    let meta_cipher = body.meta_cipher.as_deref().unwrap_or("");
    let meta_iv = body.meta_iv.as_deref().unwrap_or("");
    check_field("metaCipher", meta_cipher, 65_536)?;
    check_field("metaIv", meta_iv, 128)?;
    let size = body.size.unwrap_or(-1);
    if size < 0 {
        return Err(ApiError::bad_request("size tidak valid"));
    }
    let id = new_id();
    let now = prisma_now();
    sqlx::query(q::FILE_INSERT)
        .bind(&id)
        .bind(&user.id)
        .bind(meta_cipher)
        .bind(meta_iv)
        .bind(size)
        .bind(&now)
        .bind(&now)
        .execute(&state.db)
        .await?;
    let entry = select_file(&state, &user.id, &id)
        .await?
        .unwrap_or(Value::Null);
    Ok(Json(json!({ "success": true, "data": { "file": entry } })))
}

/// `GET /api/vault/files` — daftar entri vault milik sesi sendiri.
#[utoipa::path(
    get,
    path = "/api/vault/files",
    tag = "vault",
    security(("ravaa_session" = [])),
    responses(
        (status = 200, description = "Daftar file vault", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
    )
)]
pub async fn list_files(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> ApiResult<Json<Value>> {
    let rows = sqlx::query(q::FILE_LIST)
        .bind(&user.id)
        .fetch_all(&state.db)
        .await?;
    let files: Vec<Value> = rows.iter().map(vault_file_json).collect();
    Ok(Json(json!({ "success": true, "data": { "files": files } })))
}

/// `PUT /api/vault/files/{id}/blob` — upload ciphertext (body mentah).
/// Panjang body wajib sama dengan `size` pada entri (anti korup separuh).
#[utoipa::path(
    put,
    path = "/api/vault/files/{id}/blob",
    tag = "vault",
    security(("ravaa_session" = [])),
    params(("id" = String, Path, description = "ID entri vault")),
    request_body = Value,
    responses(
        (status = 200, description = "Blob tersimpan", body = Value),
        (status = 400, description = "Ukuran blob tidak cocok", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
        (status = 404, description = "Entri tidak ditemukan", body = Value),
    )
)]
pub async fn put_blob(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(entry_id): Path<String>,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    let entry = select_file(&state, &user.id, &entry_id)
        .await?
        .ok_or_else(|| ApiError::not_found("Vault file not found"))?;
    let expected = entry.get("size").and_then(|v| v.as_i64()).unwrap_or(-1);
    if body.len() as i64 != expected {
        return Err(ApiError::bad_request("Blob size mismatch"));
    }
    let entry_id = entry
        .get("id")
        .and_then(|v| v.as_str())
        .unwrap_or(&entry_id)
        .to_string();
    let path = blob_path(&state, &user.id, &entry_id);
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| ApiError::internal(format!("io: {e}")))?;
    }
    tokio::fs::write(&path, &body)
        .await
        .map_err(|e| ApiError::internal(format!("io: {e}")))?;
    Ok(Json(json!({
        "success": true,
        "data": { "id": entry_id, "size": body.len() },
    })))
}

/// `GET /api/vault/files/{id}/blob` — unduh ciphertext untuk dekripsi
/// di browser. Server tidak bisa membaca isinya.
#[utoipa::path(
    get,
    path = "/api/vault/files/{id}/blob",
    tag = "vault",
    security(("ravaa_session" = [])),
    params(("id" = String, Path, description = "ID entri vault")),
    responses(
        (status = 200, description = "Ciphertext file", body = String),
        (status = 401, description = "Tidak terautentikasi", body = Value),
        (status = 404, description = "Entri/blob tidak ditemukan", body = Value),
    )
)]
pub async fn get_blob(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(entry_id): Path<String>,
) -> ApiResult<Response> {
    // Akses blob: pemilik ATAU penerima share yang masih aktif.
    // Path disk selalu memakai ownerId dari baris pemilik (bukan pemanggil).
    let entry = match select_file(&state, &user.id, &entry_id).await? {
        Some(e) => Some(e),
        None => {
            let shared = sqlx::query(q::SHARE_EXISTS)
                .bind(&entry_id)
                .bind(&user.id)
                .fetch_optional(&state.db)
                .await?;
            if shared.is_some() {
                select_file_by_id(&state, &entry_id).await?
            } else {
                None
            }
        }
    }
    .ok_or_else(|| ApiError::not_found("Vault file not found"))?;
    let entry_id = entry
        .get("id")
        .and_then(|v| v.as_str())
        .unwrap_or(&entry_id)
        .to_string();
    let owner_id = entry
        .get("userId")
        .and_then(|v| v.as_str())
        .unwrap_or(&user.id)
        .to_string();
    let path = blob_path(&state, &owner_id, &entry_id);
    let bytes = tokio::fs::read(&path)
        .await
        .map_err(|_| ApiError::not_found("Vault blob not found"))?;
    let len = bytes.len();
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    headers.insert(
        header::CONTENT_LENGTH,
        HeaderValue::from_str(&len.to_string())
            .map_err(|e| ApiError::internal(format!("content-length invalid: {e}")))?,
    );
    Ok((headers, Bytes::from(bytes)).into_response())
}

/// `DELETE /api/vault/files/{id}` — hapus entri + blob ciphertext-nya.
#[utoipa::path(
    delete,
    path = "/api/vault/files/{id}",
    tag = "vault",
    security(("ravaa_session" = [])),
    params(("id" = String, Path, description = "ID entri vault")),
    responses(
        (status = 200, description = "Entri dihapus", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
        (status = 404, description = "Entri tidak ditemukan", body = Value),
    )
)]
pub async fn delete_file(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(entry_id): Path<String>,
) -> ApiResult<Json<Value>> {
    let entry = select_file(&state, &user.id, &entry_id)
        .await?
        .ok_or_else(|| ApiError::not_found("Vault file not found"))?;
    let entry_id = entry
        .get("id")
        .and_then(|v| v.as_str())
        .unwrap_or(&entry_id)
        .to_string();
    sqlx::query(q::FILE_DELETE)
        .bind(&entry_id)
        .bind(&user.id)
        .execute(&state.db)
        .await?;
    let path = blob_path(&state, &user.id, &entry_id);
    if let Err(e) = tokio::fs::remove_file(&path).await {
        if e.kind() != std::io::ErrorKind::NotFound {
            tracing::warn!(path = %path.display(), error = %e, "gagal menghapus blob vault");
        }
    }
    Ok(Json(
        json!({ "success": true, "data": { "deleted": true } }),
    ))
}

// ── Berbagi antar-user ────────────────────────────────────────────────────

#[derive(Debug, Deserialize, Default)]
#[serde(default)]
pub struct PublicKeyQuery {
    email: Option<String>,
}

/// `GET /api/vault/public-key?email=` — kunci publik RSA penerima.
/// Kunci publik memang publik; endpoint ini hanya untuk sesi login.
#[utoipa::path(
    get,
    path = "/api/vault/public-key",
    tag = "vault",
    security(("ravaa_session" = [])),
    params(("email" = Option<String>, Query, description = "Email penerima")),
    responses(
        (status = 200, description = "Kunci publik penerima", body = Value),
        (status = 400, description = "Email kosong", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
        (status = 404, description = "User/vault penerima tidak ditemukan", body = Value),
    )
)]
pub async fn get_public_key(
    State(state): State<AppState>,
    Extension(_user): Extension<AuthUser>,
    Query(q): Query<PublicKeyQuery>,
) -> ApiResult<Json<Value>> {
    let email = q.email.as_deref().unwrap_or("").trim().to_lowercase();
    if email.is_empty() {
        return Err(ApiError::bad_request("email diperlukan"));
    }
    let recipient_id = user_id_by_email(&state, &email)
        .await?
        .ok_or_else(|| ApiError::not_found("User not found"))?;
    let key = select_key(&state, &recipient_id)
        .await?
        .and_then(|k| {
            k.get("publicKey")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
        })
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ApiError::not_found("Recipient vault not set up"))?;
    Ok(Json(json!({
        "success": true,
        "data": { "email": email, "publicKey": key },
    })))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct CreateShareBody {
    pub email: Option<String>,
    #[serde(rename = "wrappedFileKey")]
    pub wrapped_file_key: Option<String>,
    #[serde(rename = "metaCipher")]
    pub meta_cipher: Option<String>,
    #[serde(rename = "metaIv")]
    pub meta_iv: Option<String>,
}

/// `POST /api/vault/files/{id}/share` — bagikan satu file ke user lain.
/// Client mengirim file-key yang sudah dibungkus kunci publik penerima
/// (RSA-OAEP) + metadata yang dienkripsi file-key itu; server tidak
/// bisa membuka keduanya. Share ulang ke penerima sama = perbarui.
#[utoipa::path(
    post,
    path = "/api/vault/files/{id}/share",
    tag = "vault",
    security(("ravaa_session" = [])),
    params(("id" = String, Path, description = "ID entri vault")),
    request_body = CreateShareBody,
    responses(
        (status = 200, description = "Share disimpan", body = Value),
        (status = 400, description = "Payload/email tidak valid", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
        (status = 404, description = "File/user tidak ditemukan", body = Value),
        (status = 409, description = "Penerima belum membuat vault", body = Value),
    )
)]
pub async fn create_share(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(entry_id): Path<String>,
    Json(body): Json<CreateShareBody>,
) -> ApiResult<Json<Value>> {
    let entry = select_file(&state, &user.id, &entry_id)
        .await?
        .ok_or_else(|| ApiError::not_found("Vault file not found"))?;
    let entry_pk = entry
        .get("id")
        .and_then(|v| v.as_str())
        .unwrap_or(&entry_id)
        .to_string();

    let email = body.email.as_deref().unwrap_or("").trim().to_lowercase();
    if email.is_empty() {
        return Err(ApiError::bad_request("email diperlukan"));
    }
    let wrapped = body.wrapped_file_key.as_deref().unwrap_or("");
    let meta_cipher = body.meta_cipher.as_deref().unwrap_or("");
    let meta_iv = body.meta_iv.as_deref().unwrap_or("");
    check_field("wrappedFileKey", wrapped, 8192)?;
    check_field("metaCipher", meta_cipher, 65_536)?;
    check_field("metaIv", meta_iv, 128)?;

    let recipient_id = user_id_by_email(&state, &email)
        .await?
        .ok_or_else(|| ApiError::not_found("User not found"))?;
    if recipient_id == user.id {
        return Err(ApiError::bad_request("Cannot share with yourself"));
    }
    let recipient_public = select_key(&state, &recipient_id)
        .await?
        .and_then(|k| {
            k.get("publicKey")
                .and_then(|v| v.as_str())
                .map(|s| !s.is_empty())
        })
        .unwrap_or(false);
    if !recipient_public {
        return Err(ApiError::conflict("Recipient vault not set up"));
    }

    let now = prisma_now();
    sqlx::query(q::SHARE_INSERT)
        .bind(new_id())
        .bind(&entry_pk)
        .bind(&user.id)
        .bind(&recipient_id)
        .bind(wrapped)
        .bind(meta_cipher)
        .bind(meta_iv)
        .bind(&now)
        .bind(&now)
        .execute(&state.db)
        .await?;

    let row = sqlx::query(q::SHARE_SELECT)
        .bind(&entry_pk)
        .bind(&recipient_id)
        .fetch_optional(&state.db)
        .await;
    let share = row
        .ok()
        .flatten()
        .map(|r| {
            json!({
                "id": r.get::<String, _>("id"),
                "recipientId": r.get::<String, _>("recipientId"),
                "wrappedFileKey": r.get::<String, _>("wrappedFileKey"),
                "metaCipher": r.get::<String, _>("metaCipher"),
                "metaIv": r.get::<String, _>("metaIv"),
                "createdAt": r.get::<String, _>("createdAt"),
            })
        })
        .unwrap_or(Value::Null);
    Ok(Json(json!({ "success": true, "data": { "share": share } })))
}

/// `GET /api/vault/files/{id}/shares` — penerima satu file (pemilik saja).
#[utoipa::path(
    get,
    path = "/api/vault/files/{id}/shares",
    tag = "vault",
    security(("ravaa_session" = [])),
    params(("id" = String, Path, description = "ID entri vault")),
    responses(
        (status = 200, description = "Daftar penerima share", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
        (status = 404, description = "Entri tidak ditemukan", body = Value),
    )
)]
pub async fn list_shares(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(entry_id): Path<String>,
) -> ApiResult<Json<Value>> {
    let entry = select_file(&state, &user.id, &entry_id)
        .await?
        .ok_or_else(|| ApiError::not_found("Vault file not found"))?;
    let entry_pk = entry
        .get("id")
        .and_then(|v| v.as_str())
        .unwrap_or(&entry_id)
        .to_string();
    let rows = sqlx::query(q::SHARE_LIST)
        .bind(&entry_pk)
        .bind(&user.id)
        .fetch_all(&state.db)
        .await?;
    let mut shares: Vec<Value> = Vec::with_capacity(rows.len());
    for r in &rows {
        let recipient_id: String = r.get("recipientId");
        let email = user_email_by_id(&state, &recipient_id).await?;
        shares.push(json!({
            "id": r.get::<String, _>("id"),
            "recipientId": recipient_id,
            "recipientEmail": email,
            "createdAt": r.get::<String, _>("createdAt"),
        }));
    }
    Ok(Json(
        json!({ "success": true, "data": { "shares": shares } }),
    ))
}

/// `DELETE /api/vault/files/{id}/shares/{shareId}` — cabut satu share.
#[utoipa::path(
    delete,
    path = "/api/vault/files/{id}/shares/{shareId}",
    tag = "vault",
    security(("ravaa_session" = [])),
    params(
        ("id" = String, Path, description = "ID entri vault"),
        ("shareId" = String, Path, description = "ID share"),
    ),
    responses(
        (status = 200, description = "Share dicabut", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
        (status = 404, description = "Share tidak ditemukan", body = Value),
    )
)]
pub async fn delete_share(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path((entry_id, share_id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let res = sqlx::query(q::SHARE_DELETE)
        .bind(&share_id)
        .bind(&entry_id)
        .bind(&user.id)
        .execute(&state.db)
        .await?;
    if res.rows_affected() == 0 {
        return Err(ApiError::not_found("Share not found"));
    }
    Ok(Json(
        json!({ "success": true, "data": { "deleted": true } }),
    ))
}

/// `GET /api/vault/shared-with-me` — file vault yang dibagikan ke sesi.
/// Metadata di sini adalah varian yang dienkripsi file-key (bukan kunci
/// vault pemilik) sehingga penerima bisa membacanya setelah unwrap RSA.
#[utoipa::path(
    get,
    path = "/api/vault/shared-with-me",
    tag = "vault",
    security(("ravaa_session" = [])),
    responses(
        (status = 200, description = "File vault yang dibagikan ke saya", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
    )
)]
pub async fn shared_with_me(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> ApiResult<Json<Value>> {
    let rows = sqlx::query(q::SHARED_WITH_ME)
        .bind(&user.id)
        .fetch_all(&state.db)
        .await?;
    let mut owners: HashMap<String, Option<String>> = HashMap::new();
    let mut files: Vec<Value> = Vec::with_capacity(rows.len());
    for r in &rows {
        let owner_id: String = r.get("owner_id");
        if !owners.contains_key(&owner_id) {
            let email = user_email_by_id(&state, &owner_id).await?;
            owners.insert(owner_id.clone(), email);
        }
        files.push(json!({
            "shareId": r.get::<String, _>("sid"),
            "fileId": r.get::<String, _>("fid"),
            "wrappedFileKey": r.get::<String, _>("wrapped_file_key"),
            "metaCipher": r.get::<String, _>("meta_cipher"),
            "metaIv": r.get::<String, _>("meta_iv"),
            "size": r.get::<i64, _>("fsize"),
            "createdAt": r.get::<String, _>("file_created_at"),
            "sharedAt": r.get::<String, _>("share_created_at"),
            "ownerId": owner_id,
            "ownerEmail": owners.get(&owner_id).cloned().flatten(),
        }));
    }
    Ok(Json(json!({ "success": true, "data": { "files": files } })))
}
