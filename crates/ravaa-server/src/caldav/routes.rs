//! Dispatch + handler CalDAV — endpoint `/caldav/` (+ `/.well-known/caldav`).
//!
//! Cakupan MVP (RFC 4791/6764/6578):
//! - Discovery: `/.well-known/caldav` → 301 `/caldav/`; PROPFIND root →
//!   `current-user-principal` → `calendar-home-set` → daftar kalender.
//! - `MKCALENDAR` buat kalender, `DELETE` kalender/event.
//! - `REPORT`: `calendar-query` (filter rentang waktu), `sync-collection`
//!   (token = hash daftar id+etag; delta penuh bila token tak dikenal),
//!   `calendar-multiget` (ambil per href).
//! - `GET`/`PUT`/`DELETE`/`HEAD` resource `.ics` (serialize ↔ parse lewat
//!   [`crate::caldav::ics`]).
//!
//! Filter rentang waktu dihitung di Rust (bukan SQL) supaya satu jalur
//! berlaku untuk SQLite dan PostgreSQL — kolom datetime bertipe TEXT di
//! kedua backend sehingga perbandingan SQL lintas format offset rawan.

use axum::{
    body::Body,
    extract::{Path, State},
    http::{header, HeaderMap, Method, StatusCode},
    response::{IntoResponse, Response},
};
use chrono::{DateTime, Utc};
use sha2::{Digest, Sha256};
use sqlx::Row;

use crate::auth::AuthUser;
use crate::caldav::{ics, rrule, xml};
use crate::db;
use crate::state::AppState;
use crate::webdav::auth;

// ── Query ganda backend (placeholder `?` vs `$1`, kolom camelCase di-quote) ──

#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
mod q {
    pub const SELECT_CALENDARS: &str = "SELECT id, name, description, color, ctag FROM Calendar \
         WHERE ownerId = ? ORDER BY isDefault DESC, createdAt ASC";
    pub const SELECT_CALENDAR: &str =
        "SELECT id, name, description, color, ctag FROM Calendar WHERE id = ? AND ownerId = ?";
    pub const SELECT_EVENTS: &str =
        "SELECT id, uid, title, description, location, startAt, endAt, \
         allDay, rrule, alarms, status, etag, ics, updatedAt FROM CalendarEvent WHERE calendarId = ?";
    pub const SELECT_EVENT: &str = "SELECT id, uid, title, description, location, startAt, endAt, \
         allDay, rrule, alarms, status, etag, ics, updatedAt FROM CalendarEvent \
         WHERE id = ? AND calendarId = ?";
    pub const INSERT_EVENT: &str = "INSERT INTO CalendarEvent (id, calendarId, uid, etag, ics, \
         title, description, location, startAt, endAt, allDay, rrule, alarms, attendees, status, \
         createdAt, updatedAt) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)";
    pub const UPDATE_EVENT: &str = "UPDATE CalendarEvent SET title = ?, description = ?, \
         location = ?, startAt = ?, endAt = ?, allDay = ?, rrule = ?, alarms = ?, status = ?, \
         etag = ?, ics = ?, updatedAt = ? WHERE id = ? AND calendarId = ?";
    pub const DELETE_EVENT: &str = "DELETE FROM CalendarEvent WHERE id = ? AND calendarId = ?";
    pub const INSERT_CALENDAR: &str = "INSERT INTO Calendar (id, name, color, timezone, ownerId, \
         provider, ctag, createdAt, updatedAt) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)";
    pub const DELETE_CALENDAR: &str = "DELETE FROM Calendar WHERE id = ? AND ownerId = ?";
}

#[cfg(feature = "postgres")]
mod q {
    pub const SELECT_CALENDARS: &str = "SELECT \"id\", \"name\", \"description\", \"color\", \
         \"ctag\" FROM \"Calendar\" WHERE \"ownerId\" = $1 \
         ORDER BY \"isDefault\" DESC, \"createdAt\" ASC";
    pub const SELECT_CALENDAR: &str = "SELECT \"id\", \"name\", \"description\", \"color\", \
         \"ctag\" FROM \"Calendar\" WHERE \"id\" = $1 AND \"ownerId\" = $2";
    pub const SELECT_EVENTS: &str = "SELECT \"id\", \"uid\", \"title\", \"description\", \
         \"location\", \"startAt\", \"endAt\", \"allDay\", \"rrule\", \"alarms\", \"status\", \
         \"etag\", \"ics\", \"updatedAt\" FROM \"CalendarEvent\" WHERE \"calendarId\" = $1";
    pub const SELECT_EVENT: &str = "SELECT \"id\", \"uid\", \"title\", \"description\", \
         \"location\", \"startAt\", \"endAt\", \"allDay\", \"rrule\", \"alarms\", \"status\", \
         \"etag\", \"ics\", \"updatedAt\" FROM \"CalendarEvent\" \
         WHERE \"id\" = $1 AND \"calendarId\" = $2";
    pub const INSERT_EVENT: &str = "INSERT INTO \"CalendarEvent\" (\"id\", \"calendarId\", \
         \"uid\", \"etag\", \"ics\", \"title\", \"description\", \"location\", \"startAt\", \
         \"endAt\", \"allDay\", \"rrule\", \"alarms\", \"attendees\", \"status\", \"createdAt\", \
         \"updatedAt\") VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, \
         $14, $15, $16, $17)";
    pub const UPDATE_EVENT: &str = "UPDATE \"CalendarEvent\" SET \"title\" = $1, \
         \"description\" = $2, \"location\" = $3, \"startAt\" = $4, \"endAt\" = $5, \
         \"allDay\" = $6, \"rrule\" = $7, \"alarms\" = $8, \"status\" = $9, \"etag\" = $10, \
         \"ics\" = $11, \"updatedAt\" = $12 WHERE \"id\" = $13 AND \"calendarId\" = $14";
    pub const DELETE_EVENT: &str =
        "DELETE FROM \"CalendarEvent\" WHERE \"id\" = $1 AND \"calendarId\" = $2";
    pub const INSERT_CALENDAR: &str = "INSERT INTO \"Calendar\" (\"id\", \"name\", \"color\", \
         \"timezone\", \"ownerId\", \"provider\", \"ctag\", \"createdAt\", \"updatedAt\") \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)";
    pub const DELETE_CALENDAR: &str =
        "DELETE FROM \"Calendar\" WHERE \"id\" = $1 AND \"ownerId\" = $2";
}

// ── Model ringan (row → struct tanpa generic sqlx) ────────────────────────

struct CalendarRow {
    id: String,
    name: String,
    description: Option<String>,
    color: String,
    ctag: Option<String>,
}

struct EventRow {
    id: String,
    uid: String,
    title: String,
    description: Option<String>,
    location: Option<String>,
    start_at: String,
    end_at: Option<String>,
    all_day: bool,
    rrule: Option<String>,
    alarms: String,
    status: String,
    etag: Option<String>,
    /// ICS mentah tersimpan (sumber EXDATE/RDATE — kolom terurai tidak
    /// punya tempat untuk keduanya).
    ics: Option<String>,
    updated_at: String,
}

impl EventRow {
    /// Konversi ke `VEvent` untuk serialisasi iCalendar.
    fn to_vevent(&self) -> ics::VEvent {
        let alarms = serde_json::from_str::<Vec<serde_json::Value>>(&self.alarms)
            .unwrap_or_default()
            .iter()
            .filter_map(|a| a.get("minutes").and_then(|m| m.as_i64()))
            .collect();
        let parsed = self.ics.as_deref().and_then(ics::parse_ics);
        ics::VEvent {
            uid: self.uid.clone(),
            summary: self.title.clone(),
            description: self.description.clone(),
            location: self.location.clone(),
            start: self.start_at.clone(),
            end: self.end_at.clone(),
            all_day: self.all_day,
            rrule: self.rrule.clone(),
            exdates: parsed
                .as_ref()
                .map(|p| p.exdates.clone())
                .unwrap_or_default(),
            rdates: parsed
                .as_ref()
                .map(|p| p.rdates.clone())
                .unwrap_or_default(),
            alarms,
            status: self.status.clone(),
        }
    }

    /// ETag RFC 7232 (dari kolom, fallback hash updatedAt+id).
    fn etag(&self) -> String {
        match &self.etag {
            Some(e) if !e.is_empty() => e.clone(),
            _ => make_etag(&format!("{}:{}", self.updated_at, self.id)),
        }
    }
}

/// Ambil semua event satu kalender (mapping inline — tipe row terdeduksi
/// sesuai fitur backend, tanpa generic).
async fn fetch_events(state: &AppState, cal_id: &str) -> Result<Vec<EventRow>, sqlx::Error> {
    let rows = sqlx::query(q::SELECT_EVENTS)
        .bind(cal_id)
        .fetch_all(&state.db)
        .await?;
    Ok(rows
        .iter()
        .map(|r| EventRow {
            id: r.get("id"),
            uid: r.get("uid"),
            title: r.get("title"),
            description: r.get("description"),
            location: r.get("location"),
            start_at: r.get("startAt"),
            end_at: r.get("endAt"),
            all_day: r.get("allDay"),
            rrule: r.get("rrule"),
            alarms: r.get("alarms"),
            status: r.get("status"),
            etag: r.get("etag"),
            ics: r.get("ics"),
            updated_at: r.get("updatedAt"),
        })
        .collect())
}

async fn fetch_event(
    state: &AppState,
    cal_id: &str,
    event_id: &str,
) -> Result<Option<EventRow>, sqlx::Error> {
    let row = sqlx::query(q::SELECT_EVENT)
        .bind(event_id)
        .bind(cal_id)
        .fetch_optional(&state.db)
        .await?;
    Ok(row.map(|r| EventRow {
        id: r.get("id"),
        uid: r.get("uid"),
        title: r.get("title"),
        description: r.get("description"),
        location: r.get("location"),
        start_at: r.get("startAt"),
        end_at: r.get("endAt"),
        all_day: r.get("allDay"),
        rrule: r.get("rrule"),
        alarms: r.get("alarms"),
        status: r.get("status"),
        etag: r.get("etag"),
        ics: r.get("ics"),
        updated_at: r.get("updatedAt"),
    }))
}

async fn fetch_calendars(
    state: &AppState,
    owner_id: &str,
) -> Result<Vec<CalendarRow>, sqlx::Error> {
    let rows = sqlx::query(q::SELECT_CALENDARS)
        .bind(owner_id)
        .fetch_all(&state.db)
        .await?;
    Ok(rows
        .iter()
        .map(|r| CalendarRow {
            id: r.get("id"),
            name: r.get("name"),
            description: r.get("description"),
            color: r.get("color"),
            ctag: r.get("ctag"),
        })
        .collect())
}

async fn fetch_calendar(
    state: &AppState,
    cal_id: &str,
    owner_id: &str,
) -> Result<Option<CalendarRow>, sqlx::Error> {
    let row = sqlx::query(q::SELECT_CALENDAR)
        .bind(cal_id)
        .bind(owner_id)
        .fetch_optional(&state.db)
        .await?;
    Ok(row.map(|r| CalendarRow {
        id: r.get("id"),
        name: r.get("name"),
        description: r.get("description"),
        color: r.get("color"),
        ctag: r.get("ctag"),
    }))
}

// ── Util ──────────────────────────────────────────────────────────────────

/// ETag kuasi-unik dari seed apa pun (sha256 dipotong).
pub(crate) fn make_etag(seed: &str) -> String {
    let mut h = Sha256::new();
    h.update(seed.as_bytes());
    let d = h.finalize();
    format!("\"{}\"", hex::encode(&d[..8]))
}

/// Token sinkronisasi = hash terurut `id:etag` semua event (RFC 6578
/// tidak menentukan format token — bebas selama opaque & stabil).
pub(crate) fn sync_token(etags: &[(String, Option<String>)]) -> String {
    let mut items: Vec<String> = etags
        .iter()
        .map(|(id, e)| format!("{id}:{}", e.as_deref().unwrap_or("")))
        .collect();
    items.sort();
    let mut h = Sha256::new();
    h.update(items.join(";").as_bytes());
    let d = h.finalize();
    format!("data:,{}", hex::encode(&d[..12]))
}

pub(crate) fn xml_response(status: StatusCode, body: String) -> Response {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "application/xml; charset=utf-8")
        .body(Body::from(body))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

pub(crate) fn empty(status: StatusCode) -> Response {
    status.into_response()
}

/// Segmen path yang diizinkan sebagai id (cegah path traversal aneh).
pub(crate) fn valid_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
}

/// Hasil parse target path `/caldav/…`.
enum Target {
    Root,
    Principal(String),
    Home(String),
    Collection(String, String),
    Event(String, String, String),
    NotFound,
}

fn parse_target(path: &str) -> Target {
    let segs: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    match segs.as_slice() {
        [] => Target::Root,
        ["principals", uid] => Target::Principal((*uid).to_string()),
        ["calendars", uid] => Target::Home((*uid).to_string()),
        ["calendars", uid, cal] => Target::Collection((*uid).to_string(), (*cal).to_string()),
        ["calendars", uid, cal, file] => {
            if let Some(id) = file.strip_suffix(".ics") {
                Target::Event((*uid).to_string(), (*cal).to_string(), id.to_string())
            } else {
                Target::NotFound
            }
        }
        _ => Target::NotFound,
    }
}

// ── Dispatcher ────────────────────────────────────────────────────────────

/// OPTIONS `/caldav…` — kemampuan CalDAV.
pub async fn handle_options(State(_state): State<AppState>) -> Response {
    Response::builder()
        .status(StatusCode::OK)
        .header("DAV", "1, 2, 3, calendar-access, sync-collection")
        .header(
            "Allow",
            "OPTIONS, GET, HEAD, PUT, DELETE, PROPFIND, REPORT, MKCALENDAR",
        )
        .header("MS-Author-Via", "DAV")
        .body(Body::empty())
        .unwrap_or_else(|_| StatusCode::OK.into_response())
}

/// Discovery RFC 6764: `/.well-known/caldav` → 301 `/caldav/`.
pub async fn well_known(State(_state): State<AppState>) -> Response {
    (
        StatusCode::MOVED_PERMANENTLY,
        [(header::LOCATION, "/caldav/")],
    )
        .into_response()
}

/// Handler `/caldav` dan `/caldav/`.
pub async fn dispatch_root(
    State(state): State<AppState>,
    method: Method,
    headers: HeaderMap,
    body: Body,
) -> Response {
    dispatch_inner(state, "", method, headers, body).await
}

/// Handler `/caldav/{*path}`.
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
        "MKCALENDAR" => mkcalendar(&state, &user, path, body).await,
        "GET" => get_resource(&state, &user, path, false).await,
        "HEAD" => get_resource(&state, &user, path, true).await,
        "PUT" => put_resource(&state, &user, path, body).await,
        "DELETE" => delete_resource(&state, &user, path).await,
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
        let s = String::from_utf8_lossy(&b);
        s.contains("calendar-data")
    };
    let target = parse_target(path);
    if !target_owned(&target, &user.id) {
        return empty(StatusCode::NOT_FOUND);
    }

    let principal = format!("/caldav/principals/{}/", user.id);
    let home = format!("/caldav/calendars/{}/", user.id);

    match target {
        Target::Root => xml_response(
            StatusCode::MULTI_STATUS,
            xml::multistatus(
                &[xml::CalResource {
                    href: "/caldav/".into(),
                    props: xml::root_props(&principal),
                }],
                "",
            ),
        ),
        Target::Principal(uid) => {
            if uid != user.id {
                return empty(StatusCode::NOT_FOUND);
            }
            let display = user.full_name.clone().unwrap_or_else(|| user.email.clone());
            xml_response(
                StatusCode::MULTI_STATUS,
                xml::multistatus(
                    &[xml::CalResource {
                        href: format!("/caldav/principals/{uid}/"),
                        props: xml::principal_props(
                            &display,
                            &format!("/caldav/principals/{uid}/"),
                            &home,
                            &user.email,
                        ),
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
                props: xml::home_props("Kalender", &principal),
            }];
            if depth != "0" {
                match fetch_calendars(state, &user.id).await {
                    Ok(cals) => {
                        for c in cals {
                            res.push(xml::CalResource {
                                href: format!("{home}{}/", c.id),
                                props: xml::calendar_props(
                                    &c.name,
                                    c.description.as_deref(),
                                    &c.color,
                                    c.ctag.as_deref().unwrap_or(""),
                                    &principal,
                                ),
                            });
                        }
                    }
                    Err(_) => return empty(StatusCode::INTERNAL_SERVER_ERROR),
                }
            }
            xml_response(StatusCode::MULTI_STATUS, xml::multistatus(&res, ""))
        }
        Target::Collection(uid, cal_id) => {
            let Some(cal) = fetch_calendar(state, &cal_id, &uid).await.ok().flatten() else {
                return empty(StatusCode::NOT_FOUND);
            };
            let base = format!("/caldav/calendars/{uid}/{cal_id}/");
            let mut res = vec![xml::CalResource {
                href: base.clone(),
                props: xml::calendar_props(
                    &cal.name,
                    cal.description.as_deref(),
                    &cal.color,
                    cal.ctag.as_deref().unwrap_or(""),
                    &principal,
                ),
            }];
            if depth != "0" {
                match fetch_events(state, &cal_id).await {
                    Ok(events) => {
                        for e in events {
                            let last = crate::webdav::xml::format_http_date(&e.updated_at);
                            res.push(xml::CalResource {
                                href: format!("{base}{}.ics", e.id),
                                props: xml::event_props(&e.title, &e.etag(), &last, None),
                            });
                        }
                    }
                    Err(_) => return empty(StatusCode::INTERNAL_SERVER_ERROR),
                }
            }
            xml_response(StatusCode::MULTI_STATUS, xml::multistatus(&res, ""))
        }
        Target::Event(uid, cal_id, event_id) => {
            let Some(_) = fetch_calendar(state, &cal_id, &uid).await.ok().flatten() else {
                return empty(StatusCode::NOT_FOUND);
            };
            let Some(e) = fetch_event(state, &cal_id, &event_id).await.ok().flatten() else {
                return empty(StatusCode::NOT_FOUND);
            };
            let data = want_data.then(|| ics::to_ics(&[e.to_vevent()]));
            let last = crate::webdav::xml::format_http_date(&e.updated_at);
            xml_response(
                StatusCode::MULTI_STATUS,
                xml::multistatus(
                    &[xml::CalResource {
                        href: format!("/caldav/calendars/{uid}/{cal_id}/{event_id}.ics"),
                        props: xml::event_props(&e.title, &e.etag(), &last, data.as_deref()),
                    }],
                    "",
                ),
            )
        }
        Target::NotFound => empty(StatusCode::NOT_FOUND),
    }
}

/// Target harus milik user yang sama (semua jalur dikunci ke `user.id`).
fn target_owned(target: &Target, user_id: &str) -> bool {
    match target {
        Target::Root => true,
        Target::Principal(uid) | Target::Home(uid) => uid == user_id,
        Target::Collection(uid, _) | Target::Event(uid, _, _) => uid == user_id,
        Target::NotFound => false,
    }
}

// ── REPORT ────────────────────────────────────────────────────────────────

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

    match (xml::report_kind(&req), target) {
        (xml::ReportKind::CalendarQuery, Target::Collection(uid, cal_id)) => {
            let Some(_) = fetch_calendar(state, &cal_id, &uid).await.ok().flatten() else {
                return empty(StatusCode::NOT_FOUND);
            };
            let events = match fetch_events(state, &cal_id).await {
                Ok(e) => e,
                Err(_) => return empty(StatusCode::INTERNAL_SERVER_ERROR),
            };
            // Filter time-range (opsional) di Rust — lihat doc modul.
            let range_start =
                xml::extract_attr(&req, "time-range", "start").and_then(|v| parse_ics_dt(&v));
            let range_end =
                xml::extract_attr(&req, "time-range", "end").and_then(|v| parse_ics_dt(&v));
            let base = format!("/caldav/calendars/{uid}/{cal_id}/");
            // Sertakan calendar-data hanya bila diminta (hemat bandwidth).
            let want_data = req.contains("calendar-data");
            let mut res = Vec::new();
            for e in events
                .iter()
                .filter(|e| in_range(e, &range_start, &range_end))
            {
                let data = want_data.then(|| ics::to_ics(&[e.to_vevent()]));
                let last = crate::webdav::xml::format_http_date(&e.updated_at);
                res.push(xml::CalResource {
                    href: format!("{base}{}.ics", e.id),
                    props: xml::event_props(&e.title, &e.etag(), &last, data.as_deref()),
                });
            }
            xml_response(StatusCode::MULTI_STATUS, xml::multistatus(&res, ""))
        }
        (xml::ReportKind::SyncCollection, Target::Collection(uid, cal_id)) => {
            let Some(_) = fetch_calendar(state, &cal_id, &uid).await.ok().flatten() else {
                return empty(StatusCode::NOT_FOUND);
            };
            let events = match fetch_events(state, &cal_id).await {
                Ok(e) => e,
                Err(_) => return empty(StatusCode::INTERNAL_SERVER_ERROR),
            };
            let etags: Vec<(String, Option<String>)> = events
                .iter()
                .map(|e| (e.id.clone(), e.etag.clone()))
                .collect();
            let current = sync_token(&etags);
            let requested = xml::extract_tag_text(&req, "sync-token").unwrap_or_default();
            let base = format!("/caldav/calendars/{uid}/{cal_id}/");

            if requested == current {
                // Tidak ada perubahan — respons berisi sync-token saja.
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
            for e in &events {
                let last = crate::webdav::xml::format_http_date(&e.updated_at);
                res.push(xml::CalResource {
                    href: format!("{base}{}.ics", e.id),
                    props: xml::event_props(&e.title, &e.etag(), &last, None),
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
        (xml::ReportKind::CalendarMultiget, Target::Collection(uid, cal_id)) => {
            let Some(_) = fetch_calendar(state, &cal_id, &uid).await.ok().flatten() else {
                return empty(StatusCode::NOT_FOUND);
            };
            let events = match fetch_events(state, &cal_id).await {
                Ok(e) => e,
                Err(_) => return empty(StatusCode::INTERNAL_SERVER_ERROR),
            };
            let base = format!("/caldav/calendars/{uid}/{cal_id}/");
            let wanted = xml::extract_hrefs(&req);
            let mut res = Vec::new();
            let mut missing = Vec::new();
            for href in &wanted {
                let Some(id) = href.rsplit('/').next().and_then(|f| f.strip_suffix(".ics")) else {
                    continue;
                };
                if let Some(e) = events.iter().find(|e| e.id == id) {
                    let data = ics::to_ics(&[e.to_vevent()]);
                    let last = crate::webdav::xml::format_http_date(&e.updated_at);
                    res.push(xml::CalResource {
                        href: format!("{base}{}.ics", e.id),
                        props: xml::event_props(&e.title, &e.etag(), &last, Some(&data)),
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
        // REPORT lain (mis. free-busy) belum didukung
        _ => empty(StatusCode::FORBIDDEN),
    }
}

/// `YYYYMMDDTHHMMSSZ` → `DateTime<Utc>` (format time-range RFC 4791).
fn parse_ics_dt(s: &str) -> Option<DateTime<Utc>> {
    chrono::NaiveDateTime::parse_from_str(s.trim(), "%Y%m%dT%H%M%SZ")
        .ok()
        .map(|n| n.and_utc())
}

/// Event overlap dengan rentang filter (None = tanpa batas).
///
/// Event berulang (`rrule` valid) dicocokkan lewat ekspansi occurrence
/// ([`rrule::overlaps`]) — RFC 4791 mewajibkan time-range memperhitungkan
/// recurrence, jadi event dengan `DTSTART` di luar jendela tetap match
/// bila ada occurrence di dalamnya. RRULE tak dikenal → perlakukan
/// non-berulang (perilaku lama).
fn in_range(e: &EventRow, start: &Option<DateTime<Utc>>, end: &Option<DateTime<Utc>>) -> bool {
    let Ok(s_off) = DateTime::parse_from_rfc3339(&e.start_at) else {
        return false;
    };
    let s = s_off.with_timezone(&Utc);
    let en = e
        .end_at
        .as_deref()
        .and_then(|x| DateTime::parse_from_rfc3339(x).ok())
        .map(|d| d.with_timezone(&Utc))
        .unwrap_or(s);

    if let Some(rr) = e.rrule.as_deref().map(str::trim).filter(|r| !r.is_empty()) {
        if let Some(rule) = rrule::parse(rr) {
            // EXDATE/RDATE dibaca dari ICS mentah tersimpan.
            let to_utc = |list: &[String]| -> Vec<DateTime<Utc>> {
                list.iter()
                    .filter_map(|v| {
                        DateTime::parse_from_rfc3339(v)
                            .ok()
                            .map(|d| d.with_timezone(&Utc))
                    })
                    .collect()
            };
            let (exdates, rdates) = match e.ics.as_deref().and_then(ics::parse_ics) {
                Some(p) => (to_utc(&p.exdates), to_utc(&p.rdates)),
                None => (Vec::new(), Vec::new()),
            };
            return rrule::overlaps_ex(&rule, s_off, en - s, *start, *end, &exdates, &rdates);
        }
    }

    let from = start.unwrap_or(DateTime::<Utc>::MIN_UTC);
    let to = end.unwrap_or(DateTime::<Utc>::MAX_UTC);
    s < to && en > from
}

// ── MKCALENDAR ────────────────────────────────────────────────────────────

async fn mkcalendar(state: &AppState, user: &AuthUser, path: &str, body: Body) -> Response {
    let target = parse_target(path);
    let Target::Collection(uid, cal_id) = target else {
        return empty(StatusCode::BAD_REQUEST);
    };
    if uid != user.id || !valid_id(&cal_id) {
        return empty(StatusCode::BAD_REQUEST);
    }
    if fetch_calendar(state, &cal_id, &user.id)
        .await
        .ok()
        .flatten()
        .is_some()
    {
        return empty(StatusCode::METHOD_NOT_ALLOWED); // sudah ada
    }

    let bytes = axum::body::to_bytes(body, 64 * 1024)
        .await
        .unwrap_or_default();
    let req = String::from_utf8_lossy(&bytes);
    let name = xml::extract_tag_text(&req, "displayname")
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| cal_id.clone());
    let now = db::prisma_now();
    let ctag = make_etag(&format!("new:{cal_id}:{now}"));

    let res = sqlx::query(q::INSERT_CALENDAR)
        .bind(&cal_id)
        .bind(name.trim())
        .bind("#3b82f6")
        .bind("Asia/Jakarta")
        .bind(&user.id)
        .bind("local")
        .bind(&ctag)
        .bind(&now)
        .bind(&now)
        .execute(&state.db)
        .await;
    match res {
        Ok(_) => Response::builder()
            .status(StatusCode::CREATED)
            .header(
                header::LOCATION,
                format!("/caldav/calendars/{uid}/{cal_id}/"),
            )
            .body(Body::empty())
            .unwrap_or_else(|_| StatusCode::CREATED.into_response()),
        Err(sqlx::Error::Database(db)) if db.is_unique_violation() => {
            empty(StatusCode::METHOD_NOT_ALLOWED)
        }
        Err(_) => empty(StatusCode::INTERNAL_SERVER_ERROR),
    }
}

// ── GET / HEAD ────────────────────────────────────────────────────────────

async fn get_resource(state: &AppState, user: &AuthUser, path: &str, head: bool) -> Response {
    let target = parse_target(path);
    if !target_owned(&target, &user.id) {
        return empty(StatusCode::NOT_FOUND);
    }
    let Target::Event(_uid, cal_id, event_id) = target else {
        // GET collection/principal/home tidak didukung (klien memakai PROPFIND)
        return Response::builder()
            .status(StatusCode::METHOD_NOT_ALLOWED)
            .header("Allow", "OPTIONS, PROPFIND, REPORT, MKCALENDAR, DELETE")
            .body(Body::empty())
            .unwrap_or_else(|_| StatusCode::METHOD_NOT_ALLOWED.into_response());
    };
    let Some(e) = fetch_event(state, &cal_id, &event_id).await.ok().flatten() else {
        return empty(StatusCode::NOT_FOUND);
    };
    let ics_body = ics::to_ics(&[e.to_vevent()]);
    let etag = e.etag();
    let mut builder = Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/calendar; charset=utf-8")
        .header("ETag", etag)
        .header(
            header::LAST_MODIFIED,
            crate::webdav::xml::format_http_date(&e.updated_at),
        );
    if head {
        builder = builder.header(header::CONTENT_LENGTH, ics_body.len().to_string());
        builder
            .body(Body::empty())
            .unwrap_or_else(|_| StatusCode::OK.into_response())
    } else {
        builder
            .body(Body::from(ics_body))
            .unwrap_or_else(|_| StatusCode::OK.into_response())
    }
}

// ── PUT ───────────────────────────────────────────────────────────────────

async fn put_resource(state: &AppState, user: &AuthUser, path: &str, body: Body) -> Response {
    let target = parse_target(path);
    let Target::Event(uid, cal_id, event_id) = target else {
        return empty(StatusCode::BAD_REQUEST);
    };
    if uid != user.id || !valid_id(&event_id) {
        return empty(StatusCode::BAD_REQUEST);
    }
    if fetch_calendar(state, &cal_id, &user.id)
        .await
        .ok()
        .flatten()
        .is_none()
    {
        return empty(StatusCode::CONFLICT); // collection tidak ada
    }

    let bytes = match axum::body::to_bytes(body, 4 * 1024 * 1024).await {
        Ok(b) => b,
        Err(_) => return empty(StatusCode::BAD_REQUEST),
    };
    let raw = String::from_utf8_lossy(&bytes).to_string();
    let Some(parsed) = ics::parse_ics(&raw) else {
        return empty(StatusCode::BAD_REQUEST); // bukan VEVENT valid
    };
    let uid_field = if parsed.uid.is_empty() {
        event_id.clone()
    } else {
        parsed.uid.clone()
    };
    let alarms = serde_json::to_string(
        &parsed
            .alarms
            .iter()
            .map(|m| serde_json::json!({ "minutes": m, "action": "DISPLAY" }))
            .collect::<Vec<_>>(),
    )
    .unwrap_or_else(|_| "[]".into());
    let now = db::prisma_now();
    let etag = make_etag(&format!("{now}:{}", raw.len()));

    // Sudah ada di collection ini?
    let existing = fetch_event(state, &cal_id, &event_id).await.ok().flatten();
    if existing.is_some() {
        let res = sqlx::query(q::UPDATE_EVENT)
            .bind(&parsed.summary)
            .bind(&parsed.description)
            .bind(&parsed.location)
            .bind(&parsed.start)
            .bind(&parsed.end)
            .bind(parsed.all_day)
            .bind(&parsed.rrule)
            .bind(&alarms)
            .bind(&parsed.status)
            .bind(&etag)
            .bind(&raw)
            .bind(&now)
            .bind(&event_id)
            .bind(&cal_id)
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

    let res = sqlx::query(q::INSERT_EVENT)
        .bind(&event_id)
        .bind(&cal_id)
        .bind(&uid_field)
        .bind(&etag)
        .bind(&raw)
        .bind(&parsed.summary)
        .bind(&parsed.description)
        .bind(&parsed.location)
        .bind(&parsed.start)
        .bind(&parsed.end)
        .bind(parsed.all_day)
        .bind(&parsed.rrule)
        .bind(&alarms)
        .bind("[]") // attendees — CalDAV MVP tidak mengelola peserta
        .bind(&parsed.status)
        .bind(&now)
        .bind(&now)
        .execute(&state.db)
        .await;
    match res {
        Ok(_) => Response::builder()
            .status(StatusCode::CREATED)
            .header(
                header::LOCATION,
                format!("/caldav/calendars/{uid}/{cal_id}/{event_id}.ics"),
            )
            .header("ETag", etag)
            .body(Body::empty())
            .unwrap_or_else(|_| StatusCode::CREATED.into_response()),
        Err(sqlx::Error::Database(db)) if db.is_unique_violation() => {
            empty(StatusCode::CONFLICT) // uid sudah dipakai event lain
        }
        Err(_) => empty(StatusCode::INTERNAL_SERVER_ERROR),
    }
}

// ── DELETE ────────────────────────────────────────────────────────────────

async fn delete_resource(state: &AppState, user: &AuthUser, path: &str) -> Response {
    let target = parse_target(path);
    if !target_owned(&target, &user.id) {
        return empty(StatusCode::NOT_FOUND);
    }
    match target {
        Target::Event(_, cal_id, event_id) => {
            let res = sqlx::query(q::DELETE_EVENT)
                .bind(&event_id)
                .bind(&cal_id)
                .execute(&state.db)
                .await;
            match res {
                Ok(r) if r.rows_affected() > 0 => empty(StatusCode::NO_CONTENT),
                Ok(_) => empty(StatusCode::NOT_FOUND),
                Err(_) => empty(StatusCode::INTERNAL_SERVER_ERROR),
            }
        }
        Target::Collection(_, cal_id) => {
            let res = sqlx::query(q::DELETE_CALENDAR)
                .bind(&cal_id)
                .bind(&user.id)
                .execute(&state.db)
                .await;
            match res {
                Ok(r) if r.rows_affected() > 0 => empty(StatusCode::NO_CONTENT),
                Ok(_) => empty(StatusCode::NOT_FOUND),
                Err(_) => empty(StatusCode::INTERNAL_SERVER_ERROR),
            }
        }
        // principal/home tidak boleh dihapus via CalDAV
        _ => empty(StatusCode::METHOD_NOT_ALLOWED),
    }
}
