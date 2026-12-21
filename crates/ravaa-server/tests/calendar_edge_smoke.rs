#![cfg(not(feature = "postgres"))]
//! Coverage lanjutan `calendar.rs` — cabang yang belum teruji di
//! `calendar_smoke.rs`:
//! - `GET /api/calendars` (urut isDefault DESC, name ASC) + default
//!   color/timezone saat create; nama kosong → 400; JSON rusak → 400;
//! - PATCH kalender: 404 (tak ada/milik orang), patch parsial COALESCE;
//!   DELETE kalender: 404 / sukses;
//! - POST event: judul kosong, startAt hilang/salah format/angka,
//!   endAt < startAt → 400; fallback kalender default; auto-create
//!   "Kalender Saya"; calendarId milik orang → auto-create (quirk);
//! - GET events: filter satu parameter (perilaku lama startAt < from /
//!   endAt >= to), filter calendarId orang; PATCH/DELETE event asing → 404.

use axum::{
    body::Body,
    http::{header, Request, StatusCode},
};
use ravaa_server::test_support::{read_json, send_json, TestFixture};
use serde_json::json;
use tower::ServiceExt;

async fn send_raw_json(
    app: &axum::Router,
    method: &str,
    uri: &str,
    cookie: Option<&str>,
    raw: &[u8],
) -> (StatusCode, serde_json::Value) {
    let mut req = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(t) = cookie {
        req = req.header(header::COOKIE, format!("token={t}"));
    }
    let res = app
        .clone()
        .oneshot(req.body(Body::from(raw.to_vec())).unwrap())
        .await
        .unwrap();
    let st = res.status();
    (st, read_json(res).await)
}

async fn seed_calendar(fx: &TestFixture, id: &str, name: &str, owner: &str, is_default: bool) {
    let now = ravaa_server::db::prisma_now();
    sqlx::query("INSERT INTO Calendar (id, name, color, timezone, isDefault, isVisible, ownerId, provider, createdAt, updatedAt) VALUES (?, ?, '#3b82f6', 'Asia/Jakarta', ?, 1, ?, 'local', ?, ?)")
        .bind(id).bind(name).bind(is_default as i64).bind(owner).bind(&now).bind(&now)
        .execute(&fx.pool()).await.expect("seed calendar");
}

#[tokio::test]
async fn calendar_crud_defaults_and_validation() {
    let fx = TestFixture::new("caledge").await.unwrap();
    fx.seed_user(
        "ce1",
        "cal-owner@ravaa.local",
        "secret123",
        "user",
        5_368_709_120,
    )
    .await
    .unwrap();
    fx.seed_user(
        "ce2",
        "cal-other@ravaa.local",
        "secret123",
        "user",
        5_368_709_120,
    )
    .await
    .unwrap();
    let app = fx.app();
    let t1 = fx
        .login(&app, "cal-owner@ravaa.local", "secret123")
        .await
        .unwrap();
    let t2 = fx
        .login(&app, "cal-other@ravaa.local", "secret123")
        .await
        .unwrap();

    seed_calendar(&fx, "ce-def", "Utama", "ce1", true).await;
    seed_calendar(&fx, "ce-zeta", "Zeta", "ce1", false).await;

    // ── List: default pertama, lalu nama ASC ───────────────────────────
    let (st, v) = send_json(&app, "GET", "/api/calendars", Some(&t1), json!({})).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let names: Vec<&str> = v["data"]["calendars"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Utama", "Zeta"], "isDefault DESC lalu name ASC");
    assert_eq!(v["data"]["calendars"][0]["isDefault"], true);

    // ── Create: validasi + default color/timezone ──────────────────────
    let (st, v) = send_json(
        &app,
        "POST",
        "/api/calendars",
        Some(&t1),
        json!({"name": "  "}),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"], "Name required");
    let (st, v) = send_raw_json(&app, "POST", "/api/calendars", Some(&t1), b"{oops").await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"], "Invalid JSON");
    let (st, v) = send_json(
        &app,
        "POST",
        "/api/calendars",
        Some(&t1),
        json!({"name": "Alpha"}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let alpha_id = v["data"]["calendar"]["id"].as_str().unwrap().to_string();
    assert_eq!(v["data"]["calendar"]["color"], "#3b82f6", "default color");
    assert_eq!(
        v["data"]["calendar"]["timezone"], "Asia/Jakarta",
        "default timezone"
    );
    assert_eq!(v["data"]["calendar"]["isDefault"], false);

    // ── PATCH: 404 tak ada / milik orang; parsial mempertahankan field ─
    let (st, v) = send_json(
        &app,
        "PATCH",
        "/api/calendars/tidak-ada",
        Some(&t1),
        json!({"color": "#000000"}),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND, "{v}");
    assert_eq!(v["error"], "Calendar not found");
    let (st, _) = send_json(
        &app,
        "PATCH",
        "/api/calendars/ce-zeta",
        Some(&t2),
        json!({"color": "#000000"}),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND, "kalender orang → 404");
    let (st, v) = send_json(
        &app,
        "PATCH",
        "/api/calendars/ce-zeta",
        Some(&t1),
        json!({"color": "#ff0000"}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["calendar"]["color"], "#ff0000");
    assert_eq!(v["data"]["calendar"]["name"], "Zeta", "COALESCE: name utuh");

    // ── DELETE: 404 asing; sukses milik sendiri ────────────────────────
    let (st, _) = send_json(
        &app,
        "DELETE",
        "/api/calendars/ce-def",
        Some(&t2),
        json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let (st, v) = send_json(
        &app,
        "DELETE",
        "/api/calendars/ce-zeta",
        Some(&t1),
        json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["deleted"], true);
    let (_, v) = send_json(&app, "GET", "/api/calendars", Some(&t1), json!({})).await;
    let names: Vec<&str> = v["data"]["calendars"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Utama", "Alpha"], "Zeta terhapus");

    // ── Event: validasi urutan (judul → kalender → tanggal) ────────────
    let ev = |extra: serde_json::Value| {
        let mut m = serde_json::Map::new();
        m.insert("calendarId".into(), json!(alpha_id));
        if let serde_json::Value::Object(o) = extra {
            m.extend(o);
        }
        serde_json::Value::Object(m)
    };
    let (st, v) = send_json(
        &app,
        "POST",
        "/api/calendar-events",
        Some(&t1),
        ev(json!({"title": " ", "startAt": "2026-01-10T10:00:00Z"})),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"], "Title required");
    let (st, v) = send_json(
        &app,
        "POST",
        "/api/calendar-events",
        Some(&t1),
        ev(json!({"title": "Tanpa Mulai"})),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"], "startAt required");
    let (st, v) = send_json(
        &app,
        "POST",
        "/api/calendar-events",
        Some(&t1),
        ev(json!({"title": "X", "startAt": "kemarin"})),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"], "startAt must be ISO-8601");
    let (st, v) = send_json(
        &app,
        "POST",
        "/api/calendar-events",
        Some(&t1),
        ev(json!({"title": "X", "startAt": 123})),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"], "startAt must be ISO-8601", "non-string sama");
    let (st, v) = send_json(
        &app,
        "POST",
        "/api/calendar-events",
        Some(&t1),
        ev(json!({"title": "X", "startAt": "2026-01-10T11:00:00Z", "endAt": "2026-01-10T10:00:00Z"})),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"], "endAt must not precede startAt");
    let (st, v) = send_raw_json(
        &app,
        "POST",
        "/api/calendar-events",
        Some(&t1),
        b"{\"title\":",
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"], "Invalid JSON");

    // ── Dua event untuk filter rentang ─────────────────────────────────
    async fn mk_event(
        app: &axum::Router,
        tok: &str,
        cal: &str,
        title: &str,
        start: &str,
        end: &str,
    ) -> String {
        let (st, v) = send_json(
            app,
            "POST",
            "/api/calendar-events",
            Some(tok),
            json!({"calendarId": cal, "title": title, "startAt": start, "endAt": end}),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{v}");
        v["data"]["event"]["id"].as_str().unwrap().to_string()
    }
    let e1 = mk_event(
        &app,
        &t1,
        &alpha_id,
        "Awal",
        "2026-01-10T10:00:00Z",
        "2026-01-10T11:00:00Z",
    )
    .await;
    let e2 = mk_event(
        &app,
        &t1,
        &alpha_id,
        "Akhir",
        "2026-01-20T10:00:00Z",
        "2026-01-20T11:00:00Z",
    )
    .await;

    let ev_ids = |v: &serde_json::Value| -> Vec<String> {
        v["data"]["events"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["id"].as_str().unwrap().to_string())
            .collect()
    };
    // Hanya `from`: SQL lama `startAt < from` → yang MULAI sebelum from.
    let (st, v) = send_json(
        &app,
        "GET",
        "/api/calendar-events?from=2026-01-15T00:00:00Z",
        Some(&t1),
        json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(ev_ids(&v), vec![e1.clone()], "legacy from-only");
    // Hanya `to`: `endAt >= to` → yang berakhir sesudah/sepatutnya to.
    let (_, v) = send_json(
        &app,
        "GET",
        "/api/calendar-events?to=2026-01-15T00:00:00Z",
        Some(&t1),
        json!({}),
    )
    .await;
    assert_eq!(ev_ids(&v), vec![e2.clone()], "legacy to-only");
    // calendarId milik orang → kosong (join owner).
    let (st, v) = send_json(
        &app,
        "GET",
        &format!("/api/calendar-events?calendarId={alpha_id}"),
        Some(&t2),
        json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(ev_ids(&v).len(), 0, "kalender orang tak terlihat");

    // ── PATCH/DELETE event asing & tak ada → 404 ───────────────────────
    let (st, v) = send_json(
        &app,
        "PATCH",
        &format!("/api/calendar-events/{e1}"),
        Some(&t2),
        json!({"title": "Rampas"}),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND, "{v}");
    assert_eq!(v["error"], "Event not found");
    let (st, _) = send_json(
        &app,
        "DELETE",
        &format!("/api/calendar-events/{e1}"),
        Some(&t2),
        json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let (st, _) = send_json(
        &app,
        "DELETE",
        "/api/calendar-events/tidak-ada",
        Some(&t1),
        json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);

    // ── PATCH event sendiri: judul+alarms berubah, startAt utuh ────────
    let (st, v) = send_json(
        &app,
        "PATCH",
        &format!("/api/calendar-events/{e1}"),
        Some(&t1),
        json!({"title": "Awal Diubah", "alarms": [{"minutes": 15, "action": "DISPLAY"}]}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["event"]["title"], "Awal Diubah");
    assert_eq!(v["data"]["event"]["alarms"][0]["minutes"], 15);
    assert!(
        v["data"]["event"]["startAt"]
            .as_str()
            .unwrap()
            .contains("2026-01-10"),
        "startAt tak berubah: {v}"
    );
    let (st, v) = send_json(
        &app,
        "PATCH",
        &format!("/api/calendar-events/{e1}"),
        Some(&t1),
        json!({"startAt": "sampah"}),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"], "startAt must be ISO-8601");

    // ── DELETE event sendiri → 200, hilang dari daftar, ulang → 404 ────
    let (st, v) = send_json(
        &app,
        "DELETE",
        &format!("/api/calendar-events/{e1}"),
        Some(&t1),
        json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["deleted"], true);
    let (_, v) = send_json(
        &app,
        "GET",
        &format!("/api/calendar-events?calendarId={alpha_id}"),
        Some(&t1),
        json!({}),
    )
    .await;
    assert!(!ev_ids(&v).contains(&e1), "event terhapus hilang");
    let (st, _) = send_json(
        &app,
        "DELETE",
        &format!("/api/calendar-events/{e1}"),
        Some(&t1),
        json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND, "hapus dua kali → 404");

    // ── Google best-effort: kalender google tanpa koneksi OAuth ────────
    // Push create/update/delete harus gagal diam-diam (warn), operasi
    // lokal tetap sukses — cabang Err di events_post/patch/delete.
    {
        let now = ravaa_server::db::prisma_now();
        sqlx::query("INSERT INTO Calendar (id, name, color, timezone, isDefault, isVisible, ownerId, provider, remoteId, createdAt, updatedAt) VALUES ('ce-goog', 'GoogleCal', '#3b82f6', 'Asia/Jakarta', 0, 1, 'ce1', 'google', 'gcal-remote-1', ?, ?)")
            .bind(&now).bind(&now)
            .execute(&fx.pool()).await.unwrap();
    }
    let (st, v) = send_json(
        &app,
        "POST",
        "/api/calendar-events",
        Some(&t1),
        json!({"calendarId": "ce-goog", "title": "Di Google", "startAt": "2026-03-01T10:00:00Z", "endAt": "2026-03-01T11:00:00Z"}),
    )
    .await;
    assert_eq!(
        st,
        StatusCode::OK,
        "push gagal = lokal tetap tersimpan: {v}"
    );
    let geval = v["data"]["event"]["id"].as_str().unwrap().to_string();
    let (st, v) = send_json(
        &app,
        "PATCH",
        &format!("/api/calendar-events/{geval}"),
        Some(&t1),
        json!({"title": "Di Google Baru"}),
    )
    .await;
    assert_eq!(
        st,
        StatusCode::OK,
        "patch lokal sukses walau push gagal: {v}"
    );
    assert_eq!(v["data"]["event"]["title"], "Di Google Baru");
    // Tandai seolah berasal dari Google, lalu DELETE: push-delete gagal
    // diam-diam, baris lokal tetap terhapus.
    sqlx::query("UPDATE CalendarEvent SET uid = 'gid-1@google.com' WHERE id = ?")
        .bind(&geval)
        .execute(&fx.pool())
        .await
        .unwrap();
    let (st, v) = send_json(
        &app,
        "DELETE",
        &format!("/api/calendar-events/{geval}"),
        Some(&t1),
        json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["deleted"], true);

    // ── Ekspansi recurrence + EXDATE dalam jendela (kedua parameter) ───
    {
        let now = ravaa_server::db::prisma_now();
        let ics = [
            "BEGIN:VCALENDAR",
            "PRODID:-//ravaa-drive//edge//EN",
            "VERSION:2.0",
            "BEGIN:VEVENT",
            "UID:ce-recur@ravaa-drive",
            "DTSTAMP:20260101T000000Z",
            "DTSTART:20260105T090000Z",
            "DTEND:20260105T100000Z",
            "SUMMARY:Harian",
            "RRULE:FREQ=DAILY;COUNT=5",
            "EXDATE:20260107T090000Z",
            "END:VEVENT",
            "END:VCALENDAR",
            "",
        ]
        .join("\r\n");
        sqlx::query("INSERT INTO CalendarEvent (id, calendarId, uid, etag, remoteHref, title, startAt, endAt, allDay, rrule, alarms, attendees, status, ics, createdAt, updatedAt) VALUES ('ce-recur', ?, 'ce-recur@ravaa-drive', '', '', 'Harian', '2026-01-05T09:00:00Z', '2026-01-05T10:00:00Z', 0, 'FREQ=DAILY;COUNT=5', '[]', '[]', 'CONFIRMED', ?, ?, ?)")
            .bind(&alpha_id).bind(&ics).bind(&now).bind(&now)
            .execute(&fx.pool()).await.unwrap();
    }
    let (st, v) = send_json(
        &app,
        "GET",
        "/api/calendar-events?from=2026-01-01T00:00:00Z&to=2026-01-31T23:59:59Z",
        Some(&t1),
        json!({}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let starts: Vec<&str> = v["data"]["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["title"] == "Harian")
        .map(|e| e["startAt"].as_str().unwrap())
        .collect();
    assert_eq!(starts.len(), 4, "COUNT=5 minus 1 EXDATE: {starts:?}");
    assert!(
        starts.iter().all(|s| !s.contains("2026-01-07")),
        "EXDATE tersaring: {starts:?}"
    );
    assert!(
        starts[0].contains("2026-01-05"),
        "instance pertama: {starts:?}"
    );

    // ── Fallback kalender default (ce1 punya ce-def isDefault) ──────────
    let (st, v) = send_json(
        &app,
        "POST",
        "/api/calendar-events",
        Some(&t1),
        json!({"title": "Default", "startAt": "2026-02-01T10:00:00Z"}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(
        v["data"]["event"]["calendarId"], "ce-def",
        "tanpa calendarId → default"
    );

    // ── Tanpa kalender sama sekali → auto-create "Kalender Saya" ───────
    fx.seed_user(
        "ce3",
        "cal-new@ravaa.local",
        "secret123",
        "user",
        5_368_709_120,
    )
    .await
    .unwrap();
    let t3 = fx
        .login(&app, "cal-new@ravaa.local", "secret123")
        .await
        .unwrap();
    let (st, v) = send_json(
        &app,
        "POST",
        "/api/calendar-events",
        Some(&t3),
        json!({"title": "Pertama", "startAt": "2026-02-01T10:00:00Z"}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let auto_cal = v["data"]["event"]["calendarId"]
        .as_str()
        .unwrap()
        .to_string();
    let (_, v) = send_json(&app, "GET", "/api/calendars", Some(&t3), json!({})).await;
    assert_eq!(v["data"]["calendars"].as_array().unwrap().len(), 1);
    assert_eq!(v["data"]["calendars"][0]["name"], "Kalender Saya");
    assert_eq!(v["data"]["calendars"][0]["isDefault"], true);

    // ── Quirk: calendarId milik ORANG → auto-create baru (bukan default) ─
    let (st, v) = send_json(
        &app,
        "POST",
        "/api/calendar-events",
        Some(&t3),
        json!({"calendarId": alpha_id, "title": "Nyasar", "startAt": "2026-02-02T10:00:00Z"}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let cal2 = v["data"]["event"]["calendarId"]
        .as_str()
        .unwrap()
        .to_string();
    assert_ne!(cal2, alpha_id);
    assert_ne!(cal2, auto_cal, "dibuat kalender baru kedua");
    let (_, v) = send_json(&app, "GET", "/api/calendars", Some(&t3), json!({})).await;
    assert_eq!(
        v["data"]["calendars"].as_array().unwrap().len(),
        2,
        "quirk auto-create kedua"
    );

    fx.cleanup().await;
}
