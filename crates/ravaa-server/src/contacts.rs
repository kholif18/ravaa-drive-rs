//! API Kontak Ravaa-Drive — sumber data untuk CardDAV (`/carddav/`).
//!
//! Kolom terurai dipakai API web; kolom `vcard` (RFC 6352) disusun ulang
//! setiap create/update sehingga selalu konsisten untuk sinkronisasi.
//! Query ganda backend: `q::` di-bawah cfg (placeholder `?` vs `$n`,
//! kolom camelCase di-quote untuk PostgreSQL).

use axum::{
    extract::{Extension, Path, State},
    Json,
};
use serde_json::{json, Value};
use sqlx::Row;

use crate::auth::AuthUser;
use crate::caldav::routes::make_etag;
use crate::carddav::vcard;
use crate::db::prisma_now;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use crate::util::new_id;

// ── Query ganda backend ───────────────────────────────────────────────────

#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
mod q {
    pub const LIST: &str = "SELECT id, uid, firstName, lastName, displayName, email, phone, \
         organization, title, note, etag, createdAt, updatedAt FROM Contact \
         WHERE ownerId = ? ORDER BY displayName ASC";
    pub const GET: &str = "SELECT id, uid, firstName, lastName, displayName, email, phone, \
         organization, title, note, etag, createdAt, updatedAt FROM Contact \
         WHERE id = ? AND ownerId = ?";
    pub const INSERT: &str = "INSERT INTO Contact (id, ownerId, uid, firstName, lastName, \
         displayName, email, phone, organization, title, note, vcard, etag, createdAt, \
         updatedAt) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)";
    pub const UPDATE: &str = "UPDATE Contact SET firstName = ?, lastName = ?, displayName = ?, \
         email = ?, phone = ?, organization = ?, title = ?, note = ?, vcard = ?, etag = ?, \
         updatedAt = ? WHERE id = ? AND ownerId = ?";
    pub const DELETE: &str = "DELETE FROM Contact WHERE id = ? AND ownerId = ?";
}

#[cfg(feature = "postgres")]
mod q {
    pub const LIST: &str = "SELECT \"id\", \"uid\", \"firstName\", \"lastName\", \"displayName\", \
         \"email\", \"phone\", \"organization\", \"title\", \"note\", \"etag\", \"createdAt\", \
         \"updatedAt\" FROM \"Contact\" WHERE \"ownerId\" = $1 ORDER BY \"displayName\" ASC";
    pub const GET: &str = "SELECT \"id\", \"uid\", \"firstName\", \"lastName\", \"displayName\", \
         \"email\", \"phone\", \"organization\", \"title\", \"note\", \"etag\", \"createdAt\", \
         \"updatedAt\" FROM \"Contact\" WHERE \"id\" = $1 AND \"ownerId\" = $2";
    pub const INSERT: &str = "INSERT INTO \"Contact\" (\"id\", \"ownerId\", \"uid\", \"firstName\", \
         \"lastName\", \"displayName\", \"email\", \"phone\", \"organization\", \"title\", \"note\", \
         \"vcard\", \"etag\", \"createdAt\", \"updatedAt\") VALUES ($1, $2, $3, $4, $5, $6, $7, \
         $8, $9, $10, $11, $12, $13, $14, $15)";
    pub const UPDATE: &str = "UPDATE \"Contact\" SET \"firstName\" = $1, \"lastName\" = $2, \
         \"displayName\" = $3, \"email\" = $4, \"phone\" = $5, \"organization\" = $6, \
         \"title\" = $7, \"note\" = $8, \"vcard\" = $9, \"etag\" = $10, \"updatedAt\" = $11 \
         WHERE \"id\" = $12 AND \"ownerId\" = $13";
    pub const DELETE: &str = "DELETE FROM \"Contact\" WHERE \"id\" = $1 AND \"ownerId\" = $2";
}

// ── Helper ────────────────────────────────────────────────────────────────

/// JSON satu baris Contact — didefinisikan per tipe row konkret (SqliteRow /
/// PgRow) sesuai fitur aktif, pola sama dengan `calendar_json`.
macro_rules! define_contact_json {
    ($t:ty) => {
        fn contact_json(r: &$t) -> Value {
            json!({
                "id": r.try_get::<String, _>("id").unwrap_or_default(),
                "uid": r.try_get::<String, _>("uid").unwrap_or_default(),
                "firstName": r.try_get::<Option<String>, _>("firstName").unwrap_or(None),
                "lastName": r.try_get::<Option<String>, _>("lastName").unwrap_or(None),
                "displayName": r.try_get::<String, _>("displayName").unwrap_or_default(),
                "email": r.try_get::<Option<String>, _>("email").unwrap_or(None),
                "phone": r.try_get::<Option<String>, _>("phone").unwrap_or(None),
                "organization": r.try_get::<Option<String>, _>("organization").unwrap_or(None),
                "title": r.try_get::<Option<String>, _>("title").unwrap_or(None),
                "note": r.try_get::<Option<String>, _>("note").unwrap_or(None),
                "etag": r.try_get::<Option<String>, _>("etag").unwrap_or(None),
                "createdAt": r.try_get::<String, _>("createdAt").unwrap_or_default(),
                "updatedAt": r.try_get::<String, _>("updatedAt").unwrap_or_default(),
            })
        }
    };
}

#[cfg(not(feature = "postgres"))]
define_contact_json!(sqlx::sqlite::SqliteRow);

#[cfg(feature = "postgres")]
define_contact_json!(sqlx::postgres::PgRow);

/// Field string dari body: `null` → kosongkan, tidak hadir → `None`
/// (biarkan lama), string → isi.
fn str_field(body: &Value, key: &str) -> Option<Option<String>> {
    match body.get(key) {
        None => None,
        Some(Value::Null) => Some(None),
        Some(v) => Some(
            v.as_str()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
        ),
    }
}

/// Baca semua field kontak dari body (create/update).
/// Tiap field bertipe triple-state: `None` = tidak hadir (biarkan),
/// `Some(None)` = `null` (kosongkan), `Some(Some(v))` = isi baru.
struct ContactFields {
    first: Option<Option<String>>,
    last: Option<Option<String>>,
    display: Option<Option<String>>,
    email: Option<Option<String>>,
    phone: Option<Option<String>>,
    org: Option<Option<String>>,
    title: Option<Option<String>>,
    note: Option<Option<String>>,
}

fn read_fields(body: &Value) -> ContactFields {
    ContactFields {
        first: str_field(body, "firstName"),
        last: str_field(body, "lastName"),
        display: str_field(body, "displayName"),
        email: str_field(body, "email"),
        phone: str_field(body, "phone"),
        org: str_field(body, "organization"),
        title: str_field(body, "title"),
        note: str_field(body, "note"),
    }
}

fn parse_body(bytes: &[u8]) -> ApiResult<Value> {
    serde_json::from_slice(bytes).map_err(|_| ApiError::bad_request("Invalid JSON"))
}

/// Gabungkan nilai lama dengan perubahan (None = tidak berubah).
fn merge(old: &Option<String>, change: Option<Option<String>>) -> Option<String> {
    match change {
        None => old.clone(),
        Some(v) => v,
    }
}

// ── Handler ───────────────────────────────────────────────────────────────

#[utoipa::path(
    get,
    path = "/api/contacts",
    tag = "contacts",
    security(("ravaa_session" = [])),
    responses((status = 200, description = "Daftar kontak milik pengguna", body = Value))
)]
pub async fn contacts_get(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> ApiResult<Json<Value>> {
    let rows = sqlx::query(q::LIST)
        .bind(&user.id)
        .fetch_all(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
    let contacts: Vec<Value> = rows.iter().map(contact_json).collect();
    Ok(Json(
        json!({ "success": true, "data": { "contacts": contacts } }),
    ))
}

#[utoipa::path(
    post,
    path = "/api/contacts",
    tag = "contacts",
    security(("ravaa_session" = [])),
    request_body = Value,
    responses(
        (status = 200, description = "Kontak dibuat", body = Value),
        (status = 400, description = "Body kosong / JSON tidak valid", body = Value)
    )
)]
pub async fn contacts_post(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    body_bytes: axum::body::Bytes,
) -> ApiResult<Json<Value>> {
    let body = parse_body(&body_bytes)?;
    let f = read_fields(&body);

    let first = f.first.flatten().unwrap_or_default();
    let last = f.last.flatten().unwrap_or_default();
    let email = f.email.flatten();
    let phone = f.phone.flatten();
    let org = f.org.flatten();
    let title = f.title.flatten();
    let note = f.note.flatten();
    let display = f
        .display
        .flatten()
        .unwrap_or_else(|| vcard::display_name(&first, &last, email.as_deref().unwrap_or("")));
    // minimal satu field bermakna
    if display == "(tanpa nama)" {
        return Err(ApiError::bad_request(
            "Minimal isi firstName/lastName/displayName/email",
        ));
    }

    let id = new_id();
    let uid = format!("{id}@ravaa-drive");
    let vcard_body = vcard::build(&vcard::VCard {
        uid: uid.clone(),
        first: (!first.is_empty()).then(|| first.clone()),
        last: (!last.is_empty()).then(|| last.clone()),
        display_name: display.clone(),
        email: email.clone(),
        phone: phone.clone(),
        organization: org.clone(),
        title: title.clone(),
        note: note.clone(),
    });
    let etag = make_etag(&vcard_body);
    let now = prisma_now();

    sqlx::query(q::INSERT)
        .bind(&id)
        .bind(&user.id)
        .bind(&uid)
        .bind(&first)
        .bind(&last)
        .bind(&display)
        .bind(&email)
        .bind(&phone)
        .bind(&org)
        .bind(&title)
        .bind(&note)
        .bind(&vcard_body)
        .bind(&etag)
        .bind(&now)
        .bind(&now)
        .execute(&state.db)
        .await
        .map_err(|e| match &e {
            sqlx::Error::Database(db) if db.is_unique_violation() => {
                ApiError::conflict("uid duplikat")
            }
            _ => ApiError::Sqlx(e),
        })?;

    let row = sqlx::query(q::GET)
        .bind(&id)
        .bind(&user.id)
        .fetch_optional(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
    let contact = row.as_ref().map(contact_json).unwrap_or(Value::Null);
    Ok(Json(
        json!({ "success": true, "data": { "contact": contact } }),
    ))
}

#[utoipa::path(
    patch,
    path = "/api/contacts/{id}",
    tag = "contacts",
    security(("ravaa_session" = [])),
    request_body = Value,
    params(("id" = String, Path, description = "ID kontak")),
    responses(
        (status = 200, description = "Kontak diperbarui", body = Value),
        (status = 404, description = "Tidak ditemukan", body = Value)
    )
)]
pub async fn contacts_patch(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(id): Path<String>,
    body_bytes: axum::body::Bytes,
) -> ApiResult<Json<Value>> {
    let body = parse_body(&body_bytes)?;
    let f = read_fields(&body);

    let old = sqlx::query(q::GET)
        .bind(&id)
        .bind(&user.id)
        .fetch_optional(&state.db)
        .await
        .map_err(ApiError::Sqlx)?
        .ok_or_else(|| ApiError::not_found("Kontak tidak ditemukan"))?;

    let old_first: Option<String> = old.try_get("firstName").ok().flatten();
    let old_last: Option<String> = old.try_get("lastName").ok().flatten();
    let old_display: String = old.try_get("displayName").unwrap_or_default();
    let old_email: Option<String> = old.try_get("email").ok().flatten();
    let old_phone: Option<String> = old.try_get("phone").ok().flatten();
    let old_org: Option<String> = old.try_get("organization").ok().flatten();
    let old_title: Option<String> = old.try_get("title").ok().flatten();
    let old_note: Option<String> = old.try_get("note").ok().flatten();
    let old_uid: String = old.try_get("uid").unwrap_or_default();

    let first_changed = f.first.is_some();
    let last_changed = f.last.is_some();
    let first = merge(&old_first, f.first);
    let last = merge(&old_last, f.last);
    let email = merge(&old_email, f.email);
    let phone = merge(&old_phone, f.phone);
    let org = merge(&old_org, f.org);
    let title = merge(&old_title, f.title);
    let note = merge(&old_note, f.note);
    // displayName: eksplisit di body, atau dihitung ulang bila nama berubah
    let display = match f.display {
        Some(d) => d.unwrap_or_default(),
        None if first_changed || last_changed => vcard::display_name(
            first.as_deref().unwrap_or(""),
            last.as_deref().unwrap_or(""),
            email.as_deref().unwrap_or(""),
        ),
        None => old_display,
    };
    let display = if display.is_empty() {
        vcard::display_name(
            first.as_deref().unwrap_or(""),
            last.as_deref().unwrap_or(""),
            email.as_deref().unwrap_or(""),
        )
    } else {
        display
    };

    let vcard_body = vcard::build(&vcard::VCard {
        uid: old_uid.clone(),
        first: first.clone(),
        last: last.clone(),
        display_name: display.clone(),
        email: email.clone(),
        phone: phone.clone(),
        organization: org.clone(),
        title: title.clone(),
        note: note.clone(),
    });
    let etag = make_etag(&vcard_body);
    let now = prisma_now();

    sqlx::query(q::UPDATE)
        .bind(&first)
        .bind(&last)
        .bind(&display)
        .bind(&email)
        .bind(&phone)
        .bind(&org)
        .bind(&title)
        .bind(&note)
        .bind(&vcard_body)
        .bind(&etag)
        .bind(&now)
        .bind(&id)
        .bind(&user.id)
        .execute(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;

    let row = sqlx::query(q::GET)
        .bind(&id)
        .bind(&user.id)
        .fetch_optional(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
    let contact = row.as_ref().map(contact_json).unwrap_or(Value::Null);
    Ok(Json(
        json!({ "success": true, "data": { "contact": contact } }),
    ))
}

#[utoipa::path(
    delete,
    path = "/api/contacts/{id}",
    tag = "contacts",
    security(("ravaa_session" = [])),
    params(("id" = String, Path, description = "ID kontak")),
    responses(
        (status = 200, description = "Kontak dihapus", body = Value),
        (status = 404, description = "Tidak ditemukan", body = Value)
    )
)]
pub async fn contacts_delete(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let result = sqlx::query(q::DELETE)
        .bind(&id)
        .bind(&user.id)
        .execute(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
    if result.rows_affected() == 0 {
        return Err(ApiError::not_found("Kontak tidak ditemukan"));
    }
    Ok(Json(
        json!({ "success": true, "data": { "deleted": true } }),
    ))
}
