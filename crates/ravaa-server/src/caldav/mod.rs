//! Modul CalDAV — implementasi RFC 4791 (calendar-access) di atas
//! fondasi WebDAV (auth + path + XML).
//!
//! Endpoint:
//! - `/.well-known/caldav` → 301 `/caldav/` (discovery RFC 6764)
//! - `OPTIONS|PROPFIND|REPORT|MKCALENDAR|GET|HEAD|PUT|DELETE /caldav/…`
//!
//! Struktur resource:
//! - `/caldav/` — root, menunjuk `current-user-principal`
//! - `/caldav/principals/{userId}/` — principal user
//! - `/caldav/calendars/{userId}/` — calendar-home (daftar kalender)
//! - `/caldav/calendars/{userId}/{calendarId}/` — satu collection
//! - `/caldav/calendars/{userId}/{calendarId}/{eventId}.ics` — satu event
//!
//! Auth: reuse `webdav::auth` (HTTP Basic email:password / Bearer token).

pub mod ics;
pub mod routes;
pub mod rrule;
pub mod xml;
