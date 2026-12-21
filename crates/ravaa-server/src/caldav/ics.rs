//! Konversi iCalendar (RFC 5545) ↔ struktur event untuk CalDAV.
//!
//! Ditulis ringan tanpa crate tambahan (repo ini memilih implementasi
//! sendiri, pola `js.rs`). Cakupan MVP: VEVENT dengan properti yang
//! dipakai aplikasi (UID, DTSTART/DTEND/DURATION, SUMMARY, DESCRIPTION,
//! LOCATION, RRULE, STATUS, VALARM → offset pengingat).
//!
//! Batasan yang diketahui:
//! - Waktu tanpa zona (`TZID`) diinterpretasi sebagai UTC, kecuali zona
//!   Indonesia umum (WIB/WITA/WIT) yang dipetakan ke offsetnya.
//! - DATE (all-day) dianggap tengah malam UTC — tampil benar untuk zona
//!   di bawah/atas khatulistiwa ±14 jam.

use chrono::{DateTime, Duration, FixedOffset, NaiveDate, NaiveDateTime, TimeZone, Utc};

/// Satu event VEVENT yang siap di-serialize / hasil parse.
#[derive(Debug, Clone, Default)]
pub struct VEvent {
    pub uid: String,
    pub summary: String,
    pub description: Option<String>,
    pub location: Option<String>,
    /// RFC 3339 (UTC atau offset)
    pub start: String,
    pub end: Option<String>,
    pub all_day: bool,
    pub rrule: Option<String>,
    /// Occurrence yang dikecualikan (EXDATE, RFC3339) — di-skip ekspansi.
    pub exdates: Vec<String>,
    /// Occurrence tambahan di luar RRULE (RDATE, RFC3339).
    pub rdates: Vec<String>,
    /// Offset pengingat dalam menit sebelum mulai (dari VALARM TRIGGER)
    pub alarms: Vec<i64>,
    pub status: String,
}

const PRODID: &str = "-//ravaa-drive//CalDAV 0.1//ID";

/// Escape teks ICS (RFC 5545 §3.3.11): backslash, titik-koma, koma, newline.
/// Escape vCard (RFC 6352 §3.4) memakai aturan yang sama — dipakai juga
/// oleh `carddav::vcard`.
pub fn ics_escape(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace(';', "\\;")
        .replace(',', "\\,")
        .replace("\r\n", "\\n")
        .replace('\n', "\\n")
}

/// Balik escape ICS / vCard.
pub fn ics_unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') | Some('N') => out.push('\n'),
                Some(other) => out.push(other),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Fold baris panjang >75 oktet (RFC 5545 §3.1): lanjutan diawali spasi.
/// Berlaku juga untuk vCard.
pub fn fold(line: String) -> String {
    if line.len() <= 75 {
        return line;
    }
    let mut out = String::new();
    let mut rest = line.as_str();
    let mut first = true;
    while rest.len() > 75 {
        let mut cut = 75;
        if !first {
            cut -= 1; // spasi lanjutan
        }
        // jangan potong di tengah karakter UTF-8
        while !rest.is_char_boundary(cut) {
            cut -= 1;
        }
        if first {
            out.push_str(&rest[..cut]);
            first = false;
        } else {
            out.push(' ');
            out.push_str(&rest[..cut]);
        }
        out.push_str("\r\n");
        rest = &rest[cut..];
    }
    if !rest.is_empty() {
        if !first {
            out.push(' ');
        }
        out.push_str(rest);
    }
    out
}

/// Format RFC 3339 → `YYYYMMDDTHHMMSSZ` (UTC) atau `YYYYMMDD` (all-day).
fn fmt_dt(rfc3339: &str, all_day: bool) -> Option<String> {
    let dt = DateTime::parse_from_rfc3339(rfc3339).ok()?;
    if all_day {
        Some(dt.format("%Y%m%d").to_string())
    } else {
        Some(dt.with_timezone(&Utc).format("%Y%m%dT%H%M%SZ").to_string())
    }
}

/// Serialize satu event menjadi blok VEVENT (tanpa wrapper VCALENDAR).
fn vevent_str(e: &VEvent) -> String {
    let mut lines: Vec<String> = Vec::new();
    lines.push("BEGIN:VEVENT".into());
    lines.push(format!("UID:{}", e.uid));
    // ProdID/dtstamp wajib menurut RFC untuk METHOD PUBLISH; ikut disertakan
    lines.push(format!("DTSTAMP:{}", Utc::now().format("%Y%m%dT%H%M%SZ")));
    match fmt_dt(&e.start, e.all_day) {
        Some(v) if e.all_day => lines.push(format!("DTSTART;VALUE=DATE:{v}")),
        Some(v) => lines.push(format!("DTSTART:{v}")),
        None => lines.push(format!("DTSTART:{}", e.start)),
    }
    if let Some(end) = &e.end {
        match fmt_dt(end, e.all_day) {
            Some(v) if e.all_day => lines.push(format!("DTEND;VALUE=DATE:{v}")),
            Some(v) => lines.push(format!("DTEND:{v}")),
            None => lines.push(format!("DTEND:{end}")),
        }
    }
    lines.push(format!("SUMMARY:{}", ics_escape(&e.summary)));
    if let Some(d) = &e.description {
        if !d.is_empty() {
            lines.push(format!("DESCRIPTION:{}", ics_escape(d)));
        }
    }
    if let Some(l) = &e.location {
        if !l.is_empty() {
            lines.push(format!("LOCATION:{}", ics_escape(l)));
        }
    }
    if let Some(r) = &e.rrule {
        if !r.is_empty() {
            lines.push(format!("RRULE:{r}"));
        }
    }
    for (name, list) in [("EXDATE", &e.exdates), ("RDATE", &e.rdates)] {
        for v in list {
            match fmt_dt(v, e.all_day) {
                Some(s) if e.all_day => lines.push(format!("{name};VALUE=DATE:{s}")),
                Some(s) => lines.push(format!("{name}:{s}")),
                None => lines.push(format!("{name}:{v}")),
            }
        }
    }
    if !e.status.is_empty() {
        lines.push(format!("STATUS:{}", e.status));
    }
    for m in &e.alarms {
        lines.push("BEGIN:VALARM".into());
        lines.push("ACTION:DISPLAY".into());
        lines.push(format!("DESCRIPTION:{}", ics_escape(&e.summary)));
        if *m <= 0 {
            lines.push("TRIGGER:PT0M".into());
        } else {
            lines.push(format!("TRIGGER:-PT{m}M"));
        }
        lines.push("END:VALARM".into());
    }
    lines.push("END:VEVENT".into());

    lines.into_iter().map(fold).collect::<Vec<_>>().join("\r\n")
}

/// Bungkus daftar event jadi satu dokumen VCALENDAR.
pub fn to_ics(events: &[VEvent]) -> String {
    let mut out = String::from("BEGIN:VCALENDAR\r\n");
    out.push_str(&format!("PRODID:{PRODID}\r\n"));
    out.push_str("VERSION:2.0\r\n");
    out.push_str("CALSCALE:GREGORIAN\r\n");
    for e in events {
        out.push_str(&vevent_str(e));
        out.push('\r');
        out.push('\n');
    }
    out.push_str("END:VCALENDAR\r\n");
    out
}

/// Wrapper VCALENDAR untuk `<calendar-data>` pada respons REPORT.
pub fn wrap_calendar_data(vevent: &str) -> String {
    format!(
        "BEGIN:VCALENDAR\r\nPRODID:{PRODID}\r\nVERSION:2.0\r\nCALSCALE:GREGORIAN\r\n{vevent}\r\nEND:VCALENDAR\r\n"
    )
}

/// Un-fold baris (lanjutan diawali spasi/kramat).
pub fn unfold(body: &str) -> String {
    body.replace("\r\n ", "")
        .replace("\n ", "")
        .replace("\r ", "")
}

/// Parse offset zona dari parameter `TZID` — hanya zona Indonesia yang
/// dikenali (lihat batasan di doc modul); selain itu dianggap UTC.
/// Semua offset di sini konstanta statis < 24 jam, jadi `east_opt`
/// selalu `Some` — `unwrap()` di bawah aman dan tidak bisa gagal.
fn tzid_offset(tzid: &str) -> FixedOffset {
    let t = tzid.to_ascii_lowercase();
    if t.contains("makassar") || t.contains("wita") {
        FixedOffset::east_opt(8 * 3600).unwrap() // offset < 24 jam: selalu Some
    } else if t.contains("jayapura") || (t.contains("wit") && !t.contains("wita")) {
        FixedOffset::east_opt(9 * 3600).unwrap() // offset < 24 jam: selalu Some
    } else if t.contains("jakarta") || t.contains("wib") || t.contains("pontianak") {
        FixedOffset::east_opt(7 * 3600).unwrap() // offset < 24 jam: selalu Some
    } else {
        FixedOffset::east_opt(0).unwrap() // offset < 24 jam: selalu Some
    }
}

/// Parse tanggal waktu iCalendar → RFC 3339.
///
/// Format yang didukung: `YYYYMMDDTHHMMSSZ`, `YYYYMMDDTHHMMSS` (+TZID opsional),
/// `YYYYMMDD` (VALUE=DATE → all-day, tengah malam UTC).
fn parse_dt(value: &str, tzid: Option<&str>) -> Option<(String, bool)> {
    let v = value.trim();
    if v.len() == 8 && !v.contains('T') {
        let date = NaiveDate::parse_from_str(v, "%Y%m%d").ok()?;
        return Some((format!("{}T00:00:00.000Z", date.format("%Y-%m-%d")), true));
    }
    // lepas zona bila ada
    let (base, zone) = match v.strip_suffix('Z') {
        Some(b) => (b, FixedOffset::east_opt(0).unwrap()), // offset 0 selalu valid
        None => {
            let b = v.trim_end_matches('z');
            (
                b,
                tzid.map(tzid_offset)
                    .unwrap_or_else(|| FixedOffset::east_opt(0).unwrap()), // offset 0 selalu valid
            )
        }
    };
    let naive = NaiveDateTime::parse_from_str(base, "%Y%m%dT%H%M%S").ok()?;
    // FixedOffset selalu punya satu interpretasi lokal (tanpa DST).
    let dt = zone.from_local_datetime(&naive).single()?;
    Some((dt.with_timezone(&Utc).to_rfc3339(), false))
}

/// Parse durasi iCalendar (`PT1H`, `PT30M`, `P1D`, `PT1H30M`) → menit.
fn parse_duration_minutes(s: &str) -> Option<i64> {
    let s = s.trim().trim_start_matches('-');
    if !s.starts_with('P') {
        return None;
    }
    let rest = &s[1..];
    let mut total = 0i64;
    let mut num = String::new();
    for c in rest.chars() {
        if c.is_ascii_digit() {
            num.push(c);
            continue;
        }
        // pemisah tanggal/waktu tanpa angka sebelumnya (`PT1H`)
        if c == 'T' && num.is_empty() {
            continue;
        }
        // angka tanpa unit → format tidak dikenal
        let Ok(n) = num.parse::<i64>() else {
            return None;
        };
        num.clear();
        match c {
            'T' => total += n * 1440, // hari sebelum T (`P1DT2H`)
            'H' => total += n * 60,
            'M' => total += n,
            'S' => total += (n + 59) / 60, // detik → menit (bulat ke atas)
            'D' => total += n * 1440,
            'W' => total += n * 10080,
            _ => return None,
        }
    }
    // angka tanpa unit di akhir → format tidak dikenal
    if !num.is_empty() {
        return None;
    }
    Some(total)
}

/// Parse offset pengingat dari `TRIGGER` VALARM (`-PT10M`, `PT0S`, `-P1D`).
/// Nilai positif (setelah mulai) juga disimpan sebagai offset absolut —
/// aplikasi hanya mengenal "menit sebelum mulai".
fn parse_trigger_minutes(s: &str) -> Option<i64> {
    parse_duration_minutes(s.trim().trim_start_matches(['-', '+']))
}

/// Parse blok VEVENT pertama dari dokumen iCalendar.
///
/// Mengembalikan `None` bila `BEGIN:VEVENT` tidak ada.
pub fn parse_ics(body: &str) -> Option<VEvent> {
    let flat = unfold(body);
    let begin = flat.find("BEGIN:VEVENT")?;
    let end = flat[begin..].find("END:VEVENT")?;
    let block = &flat[begin..begin + end + "END:VEVENT".len()];

    let mut ev = VEvent::default();
    let mut in_alarm = false;
    let mut trigger: Option<String> = None;

    for raw_line in block.lines() {
        let line = raw_line.trim_end();
        if line.starts_with("BEGIN:VALARM") {
            in_alarm = true;
            trigger = None;
            continue;
        }
        if line.starts_with("END:VALARM") {
            if let Some(t) = trigger.take() {
                if let Some(m) = parse_trigger_minutes(&t) {
                    if (0..=10080).contains(&m) {
                        ev.alarms.push(m);
                    }
                }
            }
            in_alarm = false;
            continue;
        }
        if in_alarm {
            if let Some(rest) = line.strip_prefix("TRIGGER") {
                if let Some(idx) = rest.find(':') {
                    trigger = Some(rest[idx + 1..].to_string());
                }
            }
            continue;
        }

        // Properti dengan parameter: `NAME;PARAM=VAL:isi`
        let Some(colon) = line.find(':') else {
            continue;
        };
        let head = &line[..colon];
        let value = &line[colon + 1..];
        let (name_part, _params) = match head.split_once(';') {
            Some((n, p)) => (n, Some(p)),
            None => (head, None),
        };
        let name = name_part.trim().to_ascii_uppercase();

        // Param TZID / VALUE dari head
        let tzid = head
            .split(';')
            .skip(1)
            .find_map(|p| p.strip_prefix("TZID="))
            .map(|s| s.trim_matches('"'));
        let is_date = head.contains("VALUE=DATE");

        match name.as_str() {
            "UID" => ev.uid = value.trim().to_string(),
            "SUMMARY" => ev.summary = ics_unescape(value),
            "DESCRIPTION" => ev.description = Some(ics_unescape(value)),
            "LOCATION" => ev.location = Some(ics_unescape(value)),
            "RRULE" => ev.rrule = Some(value.trim().to_string()),
            // EXDATE/RDATE boleh multi-nilai (koma) dan/atau multi-baris;
            // tiap nilai diparse seperti DTSTART (hormati TZID/VALUE=DATE).
            "EXDATE" => {
                for part in value.split(',') {
                    if let Some((iso, _)) = parse_dt(part.trim(), tzid) {
                        ev.exdates.push(iso);
                    }
                }
            }
            "RDATE" => {
                for part in value.split(',') {
                    if let Some((iso, _)) = parse_dt(part.trim(), tzid) {
                        ev.rdates.push(iso);
                    }
                }
            }
            "STATUS" => ev.status = value.trim().to_string(),
            "DTSTART" => {
                if let Some((iso, all_day)) = parse_dt(value, tzid) {
                    ev.start = iso;
                    ev.all_day = all_day || is_date;
                }
            }
            "DTEND" => {
                if let Some((iso, _)) = parse_dt(value, tzid) {
                    ev.end = Some(iso);
                }
            }
            "DURATION" if ev.end.is_none() => {
                if let (Some(mins), Ok(start)) = (
                    parse_duration_minutes(value),
                    DateTime::parse_from_rfc3339(&ev.start),
                ) {
                    ev.end = Some((start + Duration::minutes(mins)).to_rfc3339());
                }
            }
            _ => {}
        }
    }

    if ev.start.is_empty() {
        return None;
    }
    if ev.summary.is_empty() {
        ev.summary = "(tanpa judul)".into();
    }
    if ev.status.is_empty() {
        ev.status = "CONFIRMED".into();
    }
    Some(ev)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> VEvent {
        VEvent {
            uid: "abc@ravaa-drive".into(),
            summary: "Rapat; tim, satu".into(),
            description: Some("Baris satu\nBaris dua".into()),
            location: Some("Ruang A".into()),
            start: "2026-12-22T02:00:00+00:00".into(),
            end: Some("2026-12-22T03:00:00+00:00".into()),
            all_day: false,
            rrule: Some("FREQ=WEEKLY;BYDAY=MO".into()),
            exdates: vec!["2026-12-29T02:00:00+00:00".into()],
            rdates: vec!["2026-12-31T02:00:00+00:00".into()],
            alarms: vec![10, 1440],
            status: "CONFIRMED".into(),
        }
    }

    #[test]
    fn roundtrip_vevent() {
        let ics = to_ics(&[sample()]);
        let parsed = parse_ics(&ics).expect("parse balik");
        assert_eq!(parsed.uid, "abc@ravaa-drive");
        assert_eq!(parsed.summary, "Rapat; tim, satu");
        assert_eq!(parsed.description.as_deref(), Some("Baris satu\nBaris dua"));
        assert_eq!(parsed.location.as_deref(), Some("Ruang A"));
        assert_eq!(parsed.start, "2026-12-22T02:00:00+00:00");
        assert_eq!(parsed.rrule.as_deref(), Some("FREQ=WEEKLY;BYDAY=MO"));
        assert_eq!(parsed.alarms, vec![10, 1440]);
    }

    #[test]
    fn parse_exdate_rdate_and_roundtrip() {
        let raw = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:u1\r\nDTSTART:20260105T100000Z\r\nDTEND:20260105T110000Z\r\nSUMMARY:Rapat\r\nRRULE:FREQ=WEEKLY;COUNT=4\r\nEXDATE:20260112T100000Z,20260119T100000Z\r\nRDATE:20260114T100000Z\r\nEND:VEVENT\r\nEND:VCALENDAR";
        let ev = parse_ics(raw).expect("parse");
        assert_eq!(ev.exdates.len(), 2);
        assert_eq!(ev.rdates.len(), 1);
        let out = crate::caldav::ics::to_ics(&[ev]);
        assert!(
            out.contains("EXDATE:20260112T100000Z"),
            "EXDATE keluar: {out}"
        );
        assert!(
            out.contains("RDATE:20260114T100000Z"),
            "RDATE keluar: {out}"
        );
    }

    #[test]
    fn parse_allday_and_tzid() {
        let ics = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:x1\r\nSUMMARY:Cuti\r\n\
                   DTSTART;VALUE=DATE:20261225\r\nDTEND;VALUE=DATE:20261226\r\nEND:VEVENT\r\nEND:VCALENDAR";
        let p = parse_ics(ics).unwrap();
        assert!(p.all_day);
        assert_eq!(p.start, "2026-12-25T00:00:00.000Z");

        let ics2 = "BEGIN:VEVENT\r\nUID:x2\r\nSUMMARY:Lokal\r\n\
                    DTSTART;TZID=Asia/Jakarta:20261222T090000\r\nEND:VEVENT";
        let p2 = parse_ics(ics2).unwrap();
        // 09:00 WIB = 02:00 UTC
        assert_eq!(p2.start, "2026-12-22T02:00:00+00:00");
    }

    #[test]
    fn parse_duration_and_trigger() {
        assert_eq!(parse_duration_minutes("PT1H"), Some(60));
        assert_eq!(parse_duration_minutes("PT30M"), Some(30));
        assert_eq!(parse_duration_minutes("P1D"), Some(1440));
        assert_eq!(parse_trigger_minutes("-PT15M"), Some(15));
        assert_eq!(parse_trigger_minutes("PT0S"), Some(0));
        assert_eq!(parse_trigger_minutes("-P1D"), Some(1440));
    }

    #[test]
    fn fold_long_summary() {
        let mut e = sample();
        e.summary = "x".repeat(200);
        let ics = to_ics(&[e]);
        assert!(ics.lines().all(|l| l.len() <= 76), "baris harus ter-fold");
        let back = parse_ics(&ics).unwrap();
        assert_eq!(back.summary.len(), 200);
    }
}
