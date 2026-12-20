//! Dispatch + handler CardDAV — endpoint `/carddav/` (+ `/.well-known/carddav`).
//!
//! Cakupan MVP (RFC 6352 + RFC 6764/6578):
//! - Discovery: `/.well-known/carddav` → 301 `/carddav/`; PROPFIND root →
//!   `current-user-principal` → `addressbook-home-set` → koleksi virtual
//!   `contacts` (satu buku alamat per user).
//! - `REPORT`: `addressbook-query` (filter `text-match` opsional),
//!   `sync-collection` (reuse pola CalDAV), `addressbook-multiget`.
//! - `GET`/`PUT`/`DELETE`/`HEAD` resource `.vcf` — parse/generate lewat
//!   [`crate::carddav::vcard`], data di tabel `Contact`.
//!
//! Query ganda backend (placeholder `?` vs `$1`, kolom camelCase di-quote).

use axum::{
    body::Body,
    extract::{Path, State},
    http::{header, HeaderMap, Method, StatusCode},
    response::{IntoResponse, Response},
};
use sqlx::Row;

use crate::auth::AuthUser;
use crate::caldav::routes::{empty, make_etag, sync_token, valid_id, xml_response};
use crate::caldav::xml;
use crate::carddav::vcard;
use crate::db;
use crate::state::AppState;
use crate::webdav::auth;

// ── Query ganda backend ───────────────────────────────────────────────────

#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
mod q {
    pub const SELECT_CARDS: &str = "SELECT id, displayName, email, note, organization, vcard, \
         etag, updatedAt FROM Contact WHERE ownerId = ? ORDER BY displayName ASC";
    pub const SELECT_CARD: &str = "SELECT id, displayName, email, note, organization, vcard, \
         etag, updatedAt FROM Contact WHERE id = ? AND ownerId = ?";
    pub const INSERT: &str = "INSERT INTO Contact (id, ownerId, uid, firstName, lastName, \
         displayName, email, phone, organization, title, note, vcard, etag, createdAt, \
         updatedAt) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)";
    pub const UPDATE: &str = "UPDATE Contact SET firstName = ?, lastName = ?, displayName = ?, \
         email = ?, phone = ?, organization = ?, title = ?, note = ?, vcard = ?, etag = ?, \
         updatedAt = ? WHERE id = ? AND ownerId = ?";
    pub const DELETE: &str = "DELETE FROM Contact WHERE id = ? AND ownerId = ?";
    pub const SELECT_BY_UID: &str = "SELECT id FROM Contact WHERE ownerId = ? AND uid = ?";
}

#[cfg(feature = "postgres")]
mod q {
    pub const SELECT_CARDS: &str = "SELECT \"id\", \"displayName\", \"email\", \"note\", \
         \"organization\", \"vcard\", \"etag\", \"updatedAt\" FROM \"Contact\" \
         WHERE \"ownerId\" = $1 ORDER BY \"displayName\" ASC";
    pub const SELECT_CARD: &str = "SELECT \"id\", \"displayName\", \"email\", \"note\", \
         \"organization\", \"vcard\", \"etag\", \"updatedAt\" FROM \"Contact\" \
         WHERE \"id\" = $1 AND \"ownerId\" = $2";
    pub const INSERT: &str = "INSERT INTO \"Contact\" (\"id\", \"ownerId\", \"uid\", \"firstName\", \
         \"lastName\", \"displayName\", \"email\", \"phone\", \"organization\", \"title\", \"note\", \
         \"vcard\", \"etag\", \"createdAt\", \"updatedAt\") VALUES ($1, $2, $3, $4, $5, $6, $7, \
         $8, $9, $10, $11, $12, $13, $14, $15)";
    pub const UPDATE: &str = "UPDATE \"Contact\" SET \"firstName\" = $1, \"lastName\" = $2, \
         \"displayName\" = $3, \"email\" = $4, \"phone\" = $5, \"organization\" = $6, \
         \"title\" = $7, \"note\" = $8, \"vcard\" = $9, \"etag\" = $10, \"updatedAt\" = $11 \
         WHERE \"id\" = $12 AND \"ownerId\" = $13";
    pub const DELETE: &str = "DELETE FROM \"Contact\" WHERE \"id\" = $1 AND \"ownerId\" = $2";
    pub const SELECT_BY_UID: &str =
        "SELECT \"id\" FROM \"Contact\" WHERE \"ownerId\" = $1 AND \"uid\" = $2";
}

// ── Model ringan ──────────────────────────────────────────────────────────

struct CardRow {
    id: String,
    display: String,
    email: Option<String>,
    note: Option<String>,
    org: Option<String>,
    vcard: String,
    etag: Option<String>,
    updated_at: String,
}

impl CardRow {
    fn etag(&self) -> String {
        match &self.etag {
            Some(e) if !e.is_empty() => e.clone(),
            _ => make_etag(&format!("{}:{}", self.updated_at, self.id)),
        }
    }
}

/// Mapping baris → [`CardRow`] per tipe row konkret (SqliteRow / PgRow)
/// sesuai fitur aktif — pola sama dengan `contact_json`.
macro_rules! define_map_card {
    ($t:ty) => {
        fn map_card(r: &$t) -> CardRow {
            CardRow {
                id: r.try_get("id").unwrap_or_default(),
                display: r.try_get("displayName").unwrap_or_default(),
                email: r.try_get("email").ok().flatten(),
                note: r.try_get("note").ok().flatten(),
                org: r.try_get("organization").ok().flatten(),
                vcard: r.try_get("vcard").unwrap_or_default(),
                etag: r.try_get("etag").ok().flatten(),
                updated_at: r.try_get("updatedAt").unwrap_or_default(),
            }
        }
    };
}

#[cfg(not(feature = "postgres"))]
define_map_card!(sqlx::sqlite::SqliteRow);

#[cfg(feature = "postgres")]
define_map_card!(sqlx::postgres::PgRow);

async fn fetch_cards(state: &AppState, owner: &str) -> Result<Vec<CardRow>, sqlx::Error> {
    let rows = sqlx::query(q::SELECT_CARDS)
        .bind(owner)
        .fetch_all(&state.db)
        .await?;
    Ok(rows.iter().map(map_card).collect())
}

async fn fetch_card(
    state: &AppState,
    owner: &str,
    id: &str,
) -> Result<Option<CardRow>, sqlx::Error> {
    let row = sqlx::query(q::SELECT_CARD)
        .bind(id)
        .bind(owner)
        .fetch_optional(&state.db)
        .await?;
    Ok(row.as_ref().map(map_card))
}

// ── Props XML ─────────────────────────────────────────────────────────────

fn principal_props_carddav(display: &str, principal: &str, home: &str, email: &str) -> String {
    format!(
        r#"<D:resourcetype><D:principal/><D:collection/></D:resourcetype>
    <D:displayname>{}</D:displayname>
    <D:principal-URL><D:href>{}</D:href></D:principal-URL>
    <C:addressbook-home-set><D:href>{}</D:href></C:addressbook-home-set>
    <C:calendar-user-address-set><D:href>mailto:{}</D:href></C:calendar-user-address-set>"#,
        xml::esc(display),
        xml::esc(principal),
        xml::esc(home),
        xml::esc(email)
    )
}

fn book_props(name: &str, ctag: &str, owner_principal: &str) -> String {
    format!(
        r#"<D:resourcetype><D:collection/><C:addressbook/></D:resourcetype>
    <D:displayname>{}</D:displayname>
    <CS:getctag>{}</CS:getctag>
    <C:supported-address-data><C:address-data content-type="text/vcard" version="3.0"/></C:supported-address-data>
    <D:owner><D:href>{}</D:href></D:owner>"#,
        xml::esc(name),
        xml::esc(ctag),
        xml::esc(owner_principal)
    )
}

fn card_props(card: &CardRow, last_modified: &str, data: Option<&str>) -> String {
    let data_xml = match data {
        Some(d) => format!("\n    <C:address-data>{}</C:address-data>", xml::esc(d)),
        None => String::new(),
    };
    format!(
        r#"<D:resourcetype/>
    <D:displayname>{}</D:displayname>
    <D:getcontenttype>text/vcard; charset=utf-8</D:getcontenttype>
    <D:getetag>{}</D:getetag>
    <D:getlastmodified>{}</D:getlastmodified>{}"#,
        xml::esc(&card.display),
        xml::esc(&card.etag()),
        xml::esc(last_modified),
        data_xml
    )
}

// ── Path ──────────────────────────────────────────────────────────────────

enum Target {
    Root,
    Principal(String),
    Home(String),
    Book(String),
    Card(String, String),
    NotFound,
}

fn parse_target(path: &str) -> Target {
    let segs: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    match segs.as_slice() {
        [] => Target::Root,
        ["principals", uid] => Target::Principal((*uid).to_string()),
        ["users", uid] => Target::Home((*uid).to_string()),
        ["users", uid, book] if *book == "contacts" => Target::Book((*uid).to_string()),
        ["users", uid, book, file] if *book == "contacts" => match file.strip_suffix(".vcf") {
            Some(id) => Target::Card((*uid).to_string(), id.to_string()),
            None => Target::NotFound,
        },
        _ => Target::NotFound,
    }
}

fn target_owned(target: &Target, user_id: &str) -> bool {
    match target {
        Target::Root => true,
        Target::Principal(uid) | Target::Home(uid) | Target::Book(uid) => uid == user_id,
        Target::Card(uid, _) => uid == user_id,
        Target::NotFound => false,
    }
}

fn book_name() -> &'static str {
    "Kontak"
}

async fn book_ctag(state: &AppState, owner: &str) -> String {
    let etags: Vec<(String, Option<String>)> = fetch_cards(state, owner)
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|c| (c.id, c.etag))
        .collect();
    sync_token(&etags)
}

// ── Dispatcher ────────────────────────────────────────────────────────────

/// OPTIONS `/carddav…` — kemampuan CardDAV.
pub async fn handle_options(State(_state): State<AppState>) -> Response {
    Response::builder()
        .status(StatusCode::OK)
        .header("DAV", "1, 2, addressbook, sync-collection")
        .header("Allow", "OPTIONS, GET, HEAD, PUT, DELETE, PROPFIND, REPORT")
        .header("MS-Author-Via", "DAV")
        .body(Body::empty())
        .unwrap_or_else(|_| StatusCode::OK.into_response())
}

/// Discovery RFC 6764: `/.well-known/carddav` → 301 `/carddav/`.
pub async fn well_known(State(_state): State<AppState>) -> Response {
    (
        StatusCode::MOVED_PERMANENTLY,
        [(header::LOCATION, "/carddav/")],
    )
        .into_response()
}

/// Handler `/carddav` dan `/carddav/`.
pub async fn dispatch_root(
    State(state): State<AppState>,
    method: Method,
    headers: HeaderMap,
    body: Body,
) -> Response {
    dispatch_inner(state, "", method, headers, body).await
}

/// Handler `/carddav/{*path}`.
pub async fn dispatch(
    State(state): State<AppState>,
    Path(raw_path): Path<String>,
    method: Method,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let path = raw_path.trim_start_matches('/').trim_end_matches('/');
    dispatch_inner(state, path, method, headers, body).await
}

async fn dispatch_inner(
    state: AppState,
    path: &str,
    method: Method,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let user = match auth::authenticate(&state, &headers).await {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    match method.as_str() {
        "OPTIONS" => handle_options(State(state)).await,
        "PROPFIND" => propfind(&state, &user, path, &headers, body).await,
        "REPORT" => report(&state, &user, path, body).await,
        "GET" => get_card(&state, &user, path, false).await,
        "HEAD" => get_card(&state, &user, path, true).await,
        "PUT" => put_card(&state, &user, path, body).await,
        "DELETE" => delete_card(&state, &user, path).await,
        _ => empty(StatusCode::METHOD_NOT_ALLOWED),
    }
}

// ── PROPFIND ──────────────────────────────────────────────────────────────

async fn propfind(
    state: &AppState,
    user: &AuthUser,
    path: &str,
    headers: &HeaderMap,
    body: Body,
) -> Response {
    let depth = headers
        .get("depth")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("1")
        .to_string();
    let want_data = {
        let b = axum::body::to_bytes(body, 64 * 1024)
            .await
            .unwrap_or_default();
        String::from_utf8_lossy(&b).contains("address-data")
    };
    let target = parse_target(path);
    if !target_owned(&target, &user.id) {
        return empty(StatusCode::NOT_FOUND);
    }

    let principal = format!("/carddav/principals/{}/", user.id);
    let home = format!("/carddav/users/{}/", user.id);
    let book = format!("{home}contacts/");
    let display = user
        .full_name
        .clone()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| user.email.clone());

    match target {
        Target::Root => xml_response(
            StatusCode::MULTI_STATUS,
            xml::multistatus(
                &[xml::CalResource {
                    href: "/carddav/".into(),
                    props: xml::root_props(&principal),
                }],
                "",
            ),
        ),
        Target::Principal(uid) => {
            if uid != user.id {
                return empty(StatusCode::NOT_FOUND);
            }
            xml_response(
                StatusCode::MULTI_STATUS,
                xml::multistatus(
                    &[xml::CalResource {
                        href: principal.clone(),
                        props: principal_props_carddav(&display, &principal, &home, &user.email),
                    }],
                    "",
                ),
            )
        }
        Target::Home(uid) => {
            if uid != user.id {
                return empty(StatusCode::NOT_FOUND);
            }
            let mut res = vec![xml::CalResource {
                href: home.clone(),
                props: xml::home_props(&display, &principal),
            }];
            if depth != "0" {
                let ctag = book_ctag(state, &user.id).await;
                res.push(xml::CalResource {
                    href: book.clone(),
                    props: book_props(book_name(), &ctag, &principal),
                });
            }
            xml_response(StatusCode::MULTI_STATUS, xml::multistatus(&res, ""))
        }
        Target::Book(uid) => {
            if uid != user.id {
                return empty(StatusCode::NOT_FOUND);
            }
            let ctag = book_ctag(state, &user.id).await;
            let mut res = vec![xml::CalResource {
                href: book.clone(),
                props: book_props(book_name(), &ctag, &principal),
            }];
            if depth != "0" {
                let cards = match fetch_cards(state, &user.id).await {
                    Ok(c) => c,
                    Err(_) => return empty(StatusCode::INTERNAL_SERVER_ERROR),
                };
                for c in cards {
                    let last = crate::webdav::xml::format_http_date(&c.updated_at);
                    res.push(xml::CalResource {
                        href: format!("{book}{}.vcf", c.id),
                        props: card_props(&c, &last, None),
                    });
                }
            }
            xml_response(StatusCode::MULTI_STATUS, xml::multistatus(&res, ""))
        }
        Target::Card(uid, card_id) => {
            let Some(c) = fetch_card(state, &uid, &card_id).await.ok().flatten() else {
                return empty(StatusCode::NOT_FOUND);
            };
            let last = crate::webdav::xml::format_http_date(&c.updated_at);
            let data = want_data.then(|| c.vcard.clone());
            xml_response(
                StatusCode::MULTI_STATUS,
                xml::multistatus(
                    &[xml::CalResource {
                        href: format!("{book}{card_id}.vcf"),
                        props: card_props(&c, &last, data.as_deref()),
                    }],
                    "",
                ),
            )
        }
        Target::NotFound => empty(StatusCode::NOT_FOUND),
    }
}

// ── REPORT ────────────────────────────────────────────────────────────────

fn report_kind(body: &str) -> &'static str {
    if body.contains("addressbook-multiget") {
        "multiget"
    } else if body.contains("addressbook-query") {
        "query"
    } else if body.contains("sync-collection") {
        "sync"
    } else {
        "unknown"
    }
}

async fn report(state: &AppState, user: &AuthUser, path: &str, body: Body) -> Response {
    let bytes = match axum::body::to_bytes(body, 1024 * 1024).await {
        Ok(b) => b,
        Err(_) => return empty(StatusCode::BAD_REQUEST),
    };
    let req = String::from_utf8_lossy(&bytes);
    let target = parse_target(path);
    if !target_owned(&target, &user.id) {
        return empty(StatusCode::NOT_FOUND);
    }
    let in_book = matches!(target, Target::Book(_));
    if !in_book {
        return empty(StatusCode::FORBIDDEN);
    }

    let cards = match fetch_cards(state, &user.id).await {
        Ok(c) => c,
        Err(_) => return empty(StatusCode::INTERNAL_SERVER_ERROR),
    };
    let book = format!("/carddav/users/{}/contacts/", user.id);

    match report_kind(&req) {
        "query" => {
            // Filter text-match opsional (RFC 6352 §5.3.3) — substring
            // case-insensitive pada nama/email/note.
            let needle = xml::extract_tag_text(&req, "text-match")
                .map(|s| s.trim().to_lowercase())
                .filter(|s| !s.is_empty());
            let mut res = Vec::new();
            for c in cards.iter().filter(|c| match &needle {
                None => true,
                Some(n) => {
                    let hay = format!(
                        "{} {} {} {}",
                        c.display.to_lowercase(),
                        c.email.as_deref().unwrap_or("").to_lowercase(),
                        c.note.as_deref().unwrap_or("").to_lowercase(),
                        c.org.as_deref().unwrap_or("").to_lowercase()
                    );
                    hay.contains(n)
                }
            }) {
                let data = c.vcard.clone();
                let last = crate::webdav::xml::format_http_date(&c.updated_at);
                res.push(xml::CalResource {
                    href: format!("{book}{}.vcf", c.id),
                    props: card_props(c, &last, Some(&data)),
                });
            }
            xml_response(StatusCode::MULTI_STATUS, xml::multistatus(&res, ""))
        }
        "sync" => {
            let etags: Vec<(String, Option<String>)> = cards
                .iter()
                .map(|c| (c.id.clone(), c.etag.clone()))
                .collect();
            let current = sync_token(&etags);
            let requested = xml::extract_tag_text(&req, "sync-token").unwrap_or_default();
            if requested == current {
                return xml_response(
                    StatusCode::MULTI_STATUS,
                    xml::multistatus(
                        &[],
                        &format!("<D:sync-token>{}</D:sync-token>", xml::esc(&current)),
                    ),
                );
            }
            // Token kosong/tak dikenal → full resync (delta penuh).
            let mut res = Vec::new();
            for c in &cards {
                let last = crate::webdav::xml::format_http_date(&c.updated_at);
                res.push(xml::CalResource {
                    href: format!("{book}{}.vcf", c.id),
                    props: card_props(c, &last, None),
                });
            }
            xml_response(
                StatusCode::MULTI_STATUS,
                xml::multistatus(
                    &res,
                    &format!("<D:sync-token>{}</D:sync-token>", xml::esc(&current)),
                ),
            )
        }
        "multiget" => {
            let wanted = xml::extract_hrefs(&req);
            let mut res = Vec::new();
            let mut missing = Vec::new();
            for href in &wanted {
                let Some(id) = href.rsplit('/').next().and_then(|f| f.strip_suffix(".vcf")) else {
                    continue;
                };
                if let Some(c) = cards.iter().find(|c| c.id == id) {
                    let last = crate::webdav::xml::format_http_date(&c.updated_at);
                    res.push(xml::CalResource {
                        href: format!("{book}{}.vcf", c.id),
                        props: card_props(c, &last, Some(&c.vcard)),
                    });
                } else {
                    missing.push(href.clone());
                }
            }
            xml_response(
                StatusCode::MULTI_STATUS,
                xml::multistatus_missing(&res, &missing, ""),
            )
        }
        _ => empty(StatusCode::FORBIDDEN),
    }
}

// ── GET / HEAD ────────────────────────────────────────────────────────────

async fn get_card(state: &AppState, user: &AuthUser, path: &str, head: bool) -> Response {
    let target = parse_target(path);
    if !target_owned(&target, &user.id) {
        return empty(StatusCode::NOT_FOUND);
    }
    let Target::Card(_, card_id) = target else {
        return Response::builder()
            .status(StatusCode::METHOD_NOT_ALLOWED)
            .header("Allow", "OPTIONS, PROPFIND, REPORT, DELETE")
            .body(Body::empty())
            .unwrap_or_else(|_| StatusCode::METHOD_NOT_ALLOWED.into_response());
    };
    let Some(c) = fetch_card(state, &user.id, &card_id).await.ok().flatten() else {
        return empty(StatusCode::NOT_FOUND);
    };
    let etag = c.etag();
    let mut builder = Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/vcard; charset=utf-8")
        .header("ETag", etag)
        .header(
            header::LAST_MODIFIED,
            crate::webdav::xml::format_http_date(&c.updated_at),
        );
    if head {
        builder = builder.header(header::CONTENT_LENGTH, c.vcard.len().to_string());
        builder
            .body(Body::empty())
            .unwrap_or_else(|_| StatusCode::OK.into_response())
    } else {
        builder
            .body(Body::from(c.vcard))
            .unwrap_or_else(|_| StatusCode::OK.into_response())
    }
}

// ── PUT ───────────────────────────────────────────────────────────────────

async fn put_card(state: &AppState, user: &AuthUser, path: &str, body: Body) -> Response {
    let target = parse_target(path);
    let Target::Card(_, card_id) = target else {
        return empty(StatusCode::BAD_REQUEST);
    };
    if !valid_id(&card_id) {
        return empty(StatusCode::BAD_REQUEST);
    }

    let bytes = match axum::body::to_bytes(body, 4 * 1024 * 1024).await {
        Ok(b) => b,
        Err(_) => return empty(StatusCode::BAD_REQUEST),
    };
    let raw = String::from_utf8_lossy(&bytes).to_string();
    let Some(parsed) = vcard::parse(&raw) else {
        return empty(StatusCode::BAD_REQUEST); // bukan vCard valid
    };
    let uid = if parsed.uid.is_empty() {
        format!("{card_id}@ravaa-drive")
    } else {
        parsed.uid.clone()
    };
    let etag = make_etag(&raw);
    let now = db::prisma_now();

    let existing = fetch_card(state, &user.id, &card_id).await.ok().flatten();
    if existing.is_some() {
        let res = sqlx::query(q::UPDATE)
            .bind(&parsed.first)
            .bind(&parsed.last)
            .bind(&parsed.display_name)
            .bind(&parsed.email)
            .bind(&parsed.phone)
            .bind(&parsed.organization)
            .bind(&parsed.title)
            .bind(&parsed.note)
            .bind(&raw)
            .bind(&etag)
            .bind(&now)
            .bind(&card_id)
            .bind(&user.id)
            .execute(&state.db)
            .await;
        return match res {
            Ok(_) => Response::builder()
                .status(StatusCode::NO_CONTENT)
                .header("ETag", etag)
                .body(Body::empty())
                .unwrap_or_else(|_| StatusCode::NO_CONTENT.into_response()),
            Err(_) => empty(StatusCode::INTERNAL_SERVER_ERROR),
        };
    }

    let res = sqlx::query(q::INSERT)
        .bind(&card_id)
        .bind(&user.id)
        .bind(&uid)
        .bind(&parsed.first)
        .bind(&parsed.last)
        .bind(&parsed.display_name)
        .bind(&parsed.email)
        .bind(&parsed.phone)
        .bind(&parsed.organization)
        .bind(&parsed.title)
        .bind(&parsed.note)
        .bind(&raw)
        .bind(&etag)
        .bind(&now)
        .bind(&now)
        .execute(&state.db)
        .await;
    match res {
        Ok(_) => Response::builder()
            .status(StatusCode::CREATED)
            .header(
                header::LOCATION,
                format!("/carddav/users/{}/contacts/{}.vcf", user.id, card_id),
            )
            .header("ETag", etag)
            .body(Body::empty())
            .unwrap_or_else(|_| StatusCode::CREATED.into_response()),
        Err(sqlx::Error::Database(db)) if db.is_unique_violation() => {
            // uid sudah dipakai kontak lain — overwrite baris itu agar
            // klien (Thunderbird dsb.) tidak menggantung.
            match fetch_id_by_uid(state, &user.id, &uid).await {
                Ok(Some(other_id)) => {
                    let _ = sqlx::query(q::UPDATE)
                        .bind(&parsed.first)
                        .bind(&parsed.last)
                        .bind(&parsed.display_name)
                        .bind(&parsed.email)
                        .bind(&parsed.phone)
                        .bind(&parsed.organization)
                        .bind(&parsed.title)
                        .bind(&parsed.note)
                        .bind(&raw)
                        .bind(&etag)
                        .bind(&now)
                        .bind(&other_id)
                        .bind(&user.id)
                        .execute(&state.db)
                        .await;
                    Response::builder()
                        .status(StatusCode::NO_CONTENT)
                        .header("ETag", etag)
                        .body(Body::empty())
                        .unwrap_or_else(|_| StatusCode::NO_CONTENT.into_response())
                }
                _ => empty(StatusCode::CONFLICT),
            }
        }
        Err(_) => empty(StatusCode::INTERNAL_SERVER_ERROR),
    }
}

/// Cari id kontak lain dengan uid sama (jalur unique violation saat PUT).
async fn fetch_id_by_uid(
    state: &AppState,
    owner: &str,
    uid: &str,
) -> Result<Option<String>, sqlx::Error> {
    let row = sqlx::query(q::SELECT_BY_UID)
        .bind(owner)
        .bind(uid)
        .fetch_optional(&state.db)
        .await?;
    Ok(row.map(|r| r.try_get::<String, _>("id").unwrap_or_default()))
}

// ── DELETE ────────────────────────────────────────────────────────────────

async fn delete_card(state: &AppState, user: &AuthUser, path: &str) -> Response {
    let target = parse_target(path);
    if !target_owned(&target, &user.id) {
        return empty(StatusCode::NOT_FOUND);
    }
    match target {
        Target::Card(_, card_id) => {
            let res = sqlx::query(q::DELETE)
                .bind(&card_id)
                .bind(&user.id)
                .execute(&state.db)
                .await;
            match res {
                Ok(r) if r.rows_affected() > 0 => empty(StatusCode::NO_CONTENT),
                Ok(_) => empty(StatusCode::NOT_FOUND),
                Err(_) => empty(StatusCode::INTERNAL_SERVER_ERROR),
            }
        }
        // buku virtual, principal, dan home tidak bisa dihapus via CardDAV
        _ => empty(StatusCode::METHOD_NOT_ALLOWED),
    }
}
