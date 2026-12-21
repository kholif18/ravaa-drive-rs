//! Parser & ekspander `RRULE` (RFC 5545 §3.3.10).
//!
//! Dipakai untuk filter **time-range** `calendar-query` CalDAV (RFC 4791
//! mewajibkan ekspansi recurrence) sehingga event berulang muncul di
//! Thunderbird/DAVx5 pada rentang yang benar, walau `DTSTART`-nya di luar
//! rentang.
//!
//! Cakupan MVP — bagian yang paling lazim dipakai klien nyata:
//! - `FREQ`: `DAILY`, `WEEKLY`, `MONTHLY`, `YEARLY`
//!   (per detik/menit/jam → ditolak)
//! - `INTERVAL`, `COUNT`, `UNTIL` (datetime UTC `…Z` atau date-only)
//! - `BYDAY` (termasuk ordinal `2TU`, `-1FR`), `BYMONTHDAY` (negatif =
//!   dari akhir bulan), `BYMONTH`, `WKST`
//!
//! Bagian yang belum didukung (`BYSETPOS`, `BYWEEKNO`, `BYYEARDAY`,
//! `BYHOUR`, `BYMINUTE`, `BYSECOND`) membuat `parse` mengembalikan
//! `None`, dan pemanggil menjatuhkan event ke perilaku lama
//! (diperlakukan non-berulang) — aman, alih-alih mengekspansi salah.
//! `EXDATE`/`RDATE` bukan bagian RRULE — ditangani di luar parser ini
//! (`expand_ex`/`overlaps_ex` menerima daftarnya dari lapisan ICS).
//!
//! Algoritma: iterasi hari dari `DTSTART` (pada zona lokal DTSTART),
//! tiap tanggal diuji terhadap aturan, dihentikan oleh `COUNT`/`UNTIL`/
//! batas jendela/`MAX_DAYS`.

use chrono::{
    DateTime, Datelike, FixedOffset, NaiveDate, NaiveDateTime, NaiveTime, TimeDelta, Utc, Weekday,
};
use serde_json::{json, Value};

/// Batas iterasi hari (±200 tahun) supaya aturan tanpa batas tetap aman.
const MAX_DAYS: i64 = 366 * 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Freq {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

/// Salah satu token `BYDAY`: ordinal opsional + hari (`2TU`, `-1FR`, `MO`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ByDay {
    ordinal: Option<i8>,
    day: Weekday,
}

/// Nilai `UNTIL`: date-only (dibandingkan pada tanggal lokal DTSTART) atau
/// datetime UTC.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Until {
    Date(NaiveDate),
    At(DateTime<Utc>),
}

/// Hasil parse satu aturan RRULE.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RRule {
    freq: Freq,
    interval: u32,
    count: Option<u64>,
    until: Option<Until>,
    by_day: Vec<ByDay>,
    by_month_day: Vec<i8>,
    by_month: Vec<u8>,
    wkst: Weekday,
}

impl RRule {
    /// Aturan tanpa batas (tanpa `COUNT` maupun `UNTIL`).
    fn is_infinite(&self) -> bool {
        self.count.is_none() && self.until.is_none()
    }
}

// ── Parse ─────────────────────────────────────────────────────────────────

/// Huruf dua karakter → [`Weekday`].
fn weekday_2(s: &str) -> Option<Weekday> {
    match s {
        "SU" => Some(Weekday::Sun),
        "MO" => Some(Weekday::Mon),
        "TU" => Some(Weekday::Tue),
        "WE" => Some(Weekday::Wed),
        "TH" => Some(Weekday::Thu),
        "FR" => Some(Weekday::Fri),
        "SA" => Some(Weekday::Sat),
        _ => None,
    }
}

/// Token `BYDAY` → [`ByDay`] (ordinal boleh kosong).
fn parse_byday(tok: &str) -> Option<ByDay> {
    if tok.len() < 2 {
        return None;
    }
    let (ord_s, day_s) = tok.split_at(tok.len() - 2);
    let day = weekday_2(day_s)?;
    let ordinal = if ord_s.is_empty() {
        None
    } else {
        let n: i8 = ord_s.parse().ok()?;
        if n == 0 {
            return None; // RFC: ordinal ±1..±53
        }
        Some(n)
    };
    Some(ByDay { ordinal, day })
}

/// `UNTIL` → [`Until`] (date-only `YYYYMMDD` atau UTC `YYYYMMDDTHHMMSSZ`).
fn parse_until(v: &str) -> Option<Until> {
    if v.len() == 8 {
        NaiveDate::parse_from_str(v, "%Y%m%d").ok().map(Until::Date)
    } else {
        let v = v.trim_end_matches('Z');
        NaiveDateTime::parse_from_str(v, "%Y%m%dT%H%M%S")
            .ok()
            .map(|ndt| Until::At(ndt.and_utc()))
    }
}

/// Parse string RRULE → [`RRule`]. Mengembalikan `None` bila tidak valid
/// atau memuat bagian yang belum didukung (lihat doc modul).
pub fn parse(input: &str) -> Option<RRule> {
    let mut s = input.trim();
    if s.len() >= 6 && s[..6].eq_ignore_ascii_case("rrule:") {
        s = s[6..].trim();
    }

    let mut freq = None;
    let mut interval: u32 = 1;
    let mut count: Option<u64> = None;
    let mut until: Option<Until> = None;
    let mut by_day: Vec<ByDay> = Vec::new();
    let mut by_month_day: Vec<i8> = Vec::new();
    let mut by_month: Vec<u8> = Vec::new();
    let mut wkst = Weekday::Mon; // default RFC

    for part in s.split(';') {
        if part.trim().is_empty() {
            continue;
        }
        let (k, v) = part.split_once('=')?;
        let k = k.trim().to_ascii_uppercase();
        let v = v.trim();
        match k.as_str() {
            "FREQ" => {
                freq = Some(match v.to_ascii_uppercase().as_str() {
                    "DAILY" => Freq::Daily,
                    "WEEKLY" => Freq::Weekly,
                    "MONTHLY" => Freq::Monthly,
                    "YEARLY" => Freq::Yearly,
                    _ => return None,
                });
            }
            "INTERVAL" => {
                interval = v.parse().ok()?;
                if interval == 0 {
                    return None;
                }
            }
            "COUNT" => count = Some(v.parse().ok()?),
            "UNTIL" => until = Some(parse_until(v)?),
            "BYDAY" => {
                for tok in v.split(',') {
                    by_day.push(parse_byday(tok.trim())?);
                }
            }
            "BYMONTHDAY" => {
                for tok in v.split(',') {
                    let n: i8 = tok.trim().parse().ok()?;
                    if n == 0 || !(-31..=31).contains(&n) {
                        return None;
                    }
                    by_month_day.push(n);
                }
            }
            "BYMONTH" => {
                for tok in v.split(',') {
                    let n: u8 = tok.trim().parse().ok()?;
                    if !(1..=12).contains(&n) {
                        return None;
                    }
                    by_month.push(n);
                }
            }
            "WKST" => wkst = weekday_2(v)?,
            // Bagian tak didukung → tolak seluruh aturan (caller jatuh ke
            // perilaku non-berulang, bukan ekspansi yang salah).
            _ => return None,
        }
    }

    if count.is_some() && until.is_some() {
        return None; // RFC: COUNT dan UNTIL tidak boleh bersamaan
    }
    Some(RRule {
        freq: freq?,
        interval,
        count,
        until,
        by_day,
        by_month_day,
        by_month,
        wkst,
    })
}

// ── Ekspansi ──────────────────────────────────────────────────────────────

/// Awal pekan menurut `wkst` (dipakai alignment `FREQ=WEEKLY;INTERVAL`).
fn week_start(d: NaiveDate, wkst: Weekday) -> NaiveDate {
    let diff =
        (d.weekday().num_days_from_monday() as i32 - wkst.num_days_from_monday() as i32 + 7) % 7;
    d - chrono::TimeDelta::days(diff as i64)
}

/// Jumlah bulan dari `a` ke `b` (b ≥ a pada komponen bulan).
fn months_between(a: NaiveDate, b: NaiveDate) -> i64 {
    (b.year() - a.year()) as i64 * 12 + (b.month() as i64 - a.month() as i64)
}

/// Jumlah hari dalam tahun `y` (kabisat Gregorian).
fn days_in_year(y: i32) -> i64 {
    let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    if leap {
        366
    } else {
        365
    }
}

/// Context ordinal `BYDAY`: relatif bulan (MONTHLY, atau YEARLY dengan
/// `BYMONTH`) atau relatif tahun (YEARLY tanpa `BYMONTH`).
#[derive(Clone, Copy)]
enum OrdinalCtx {
    Month,
    Year,
}

/// `d` cocok dengan token `BYDAY` `b` pada konteks `ctx`.
fn byday_matches(b: &ByDay, d: NaiveDate, ctx: OrdinalCtx) -> bool {
    if b.day != d.weekday() {
        return false;
    }
    let Some(ord) = b.ordinal else { return true };
    let (nth, nth_end) = match ctx {
        OrdinalCtx::Month => {
            let len = d.num_days_in_month() as i32;
            let day = d.day() as i32;
            ((day - 1) / 7 + 1, (len - day) / 7 + 1)
        }
        OrdinalCtx::Year => {
            let len = days_in_year(d.year()) as i32;
            let doy = d.ordinal() as i32;
            ((doy - 1) / 7 + 1, (len - doy) / 7 + 1)
        }
    };
    if ord > 0 {
        nth == ord as i32
    } else {
        nth_end == -(ord as i32)
    }
}

/// Cocokkan aturan hari-dalam-periode (`BYDAY`/`BYMONTHDAY`) untuk
/// MONTHLY/YEARLY. Tanpa keduanya → jangkar pada hari-bulan DTSTART.
fn day_of_period(rule: &RRule, d: NaiveDate, dt0: NaiveDate, ctx: OrdinalCtx) -> bool {
    if rule.by_day.is_empty() && rule.by_month_day.is_empty() {
        return d.day() == dt0.day();
    }
    let ok_md = rule.by_month_day.is_empty()
        || rule.by_month_day.iter().any(|&md| {
            if md > 0 {
                d.day() == md as u32
            } else {
                d.day() as i32 == d.num_days_in_month() as i32 + md as i32 + 1
            }
        });
    let ok_bd = rule.by_day.is_empty() || rule.by_day.iter().any(|b| byday_matches(b, d, ctx));
    ok_md && ok_bd
}

/// Apakah tanggal `d` merupakan occurrence ke-(dihitung dari DTSTART)
/// sesuai aturan (tanpa memperhitungkan COUNT/UNTIL).
fn matches(rule: &RRule, d: NaiveDate, dt0: NaiveDate) -> bool {
    match rule.freq {
        Freq::Daily => {
            if (d - dt0).num_days() % rule.interval as i64 != 0 {
                return false;
            }
            // BYDAY pada DAILY = penyaring hari (tanpa ordinal).
            rule.by_day.is_empty() || rule.by_day.iter().any(|b| b.day == d.weekday())
        }
        Freq::Weekly => {
            let weeks = (week_start(d, rule.wkst) - week_start(dt0, rule.wkst)).num_days() / 7;
            if weeks % rule.interval as i64 != 0 {
                return false;
            }
            if rule.by_day.is_empty() {
                d.weekday() == dt0.weekday()
            } else {
                rule.by_day.iter().any(|b| b.day == d.weekday())
            }
        }
        Freq::Monthly => {
            if months_between(dt0, d) % rule.interval as i64 != 0 {
                return false;
            }
            day_of_period(rule, d, dt0, OrdinalCtx::Month)
        }
        Freq::Yearly => {
            if (d.year() - dt0.year()) as i64 % rule.interval as i64 != 0 {
                return false;
            }
            if !rule.by_month.is_empty() && !rule.by_month.contains(&(d.month() as u8)) {
                return false;
            }
            if rule.by_day.is_empty() && rule.by_month_day.is_empty() {
                // Default tahunan: bulan + hari DTSTART (29 Feb → hanya
                // tahun kabisat). Dengan BYMONTH, bulan sudah disaring di
                // atas → hari DTSTART saja (mis. BYMONTH=1,7 + dtstart 15
                // → tiap 15 Jan & 15 Jul).
                return if rule.by_month.is_empty() {
                    d.month() == dt0.month() && d.day() == dt0.day()
                } else {
                    d.day() == dt0.day()
                };
            }
            let ctx = if rule.by_month.is_empty() {
                OrdinalCtx::Year
            } else {
                OrdinalCtx::Month
            };
            day_of_period(rule, d, dt0, ctx)
        }
    }
}

/// Susun occurrence UTC dari tanggal lokal + jam + offset DTSTART.
fn local_to_utc(d: NaiveDate, tod: NaiveTime, off: FixedOffset) -> Option<DateTime<Utc>> {
    d.and_time(tod)
        .and_local_timezone(off)
        .single()
        .map(|dt| dt.with_timezone(&Utc))
}

/// Jalankan `f` untuk tiap occurrence dengan `occ < to` (None = tanpa
/// batas). Berhenti lebih awal bila `f` mengembalikan `true` (→ hasil
/// `true`). `COUNT` dihitung sejak DTSTART (termasuk occurrence di luar
/// rentang), `UNTIL` menghentikan iterasi. Penyaringan batas bawah
/// (`from`) menjadi tanggung jawab `f` — occurrence yang **mulai** sebelum
/// `from` tetap dipanggil bila durasinya masuk ke jendela.
fn for_each(
    rule: &RRule,
    dtstart: DateTime<FixedOffset>,
    to: Option<DateTime<Utc>>,
    mut f: impl FnMut(DateTime<Utc>) -> bool,
) -> bool {
    let dt0 = dtstart.date_naive();
    let tod = dtstart.time();
    let off = *dtstart.offset();
    let to = to.unwrap_or(DateTime::<Utc>::MAX_UTC);

    // Batas tanggal lokal: setelah tanggal ini tidak mungkin ada lagi
    // occurrence di dalam jendela (konversi `to` ke zona DTSTART).
    let to_local = (to != DateTime::<Utc>::MAX_UTC).then(|| to.with_timezone(&off).date_naive());

    let mut used: u64 = 0;
    let mut d = dt0;
    for _ in 0..MAX_DAYS {
        if let Some(tl) = to_local {
            if d > tl {
                break;
            }
        }
        if matches(rule, d, dt0) {
            if let Some(c) = rule.count {
                if used >= c {
                    break; // occurrence ke-(c+1) → lewat kuota
                }
            }
            used += 1;
            let Some(occ) = local_to_utc(d, tod, off) else {
                break;
            };
            match rule.until {
                Some(Until::At(u)) if occ > u => break,
                Some(Until::Date(ud)) if d > ud => break,
                _ => {}
            }
            if occ >= to {
                break;
            }
            if f(occ) {
                return true;
            }
        }
        match d.succ_opt() {
            Some(next) => d = next,
            None => break,
        }
    }
    false
}

/// Apakah event berulang punya occurrence yang **overlap** rentang
/// `[from, to)` (None = tanpa batas)? `dur` = durasi event (`end − start`).
///
/// Syarat overlap satu occurrence: `occ < to && occ + dur > from`
/// (konsisten dengan filter non-berulang di `in_range`).
pub fn overlaps(
    rule: &RRule,
    dtstart: DateTime<FixedOffset>,
    dur: TimeDelta,
    from: Option<DateTime<Utc>>,
    to: Option<DateTime<Utc>>,
) -> bool {
    let dur = dur.max(TimeDelta::zero());
    let from_u = from.unwrap_or(DateTime::<Utc>::MIN_UTC);
    let to_u = to.unwrap_or(DateTime::<Utc>::MAX_UTC);
    if to_u <= from_u {
        return false;
    }
    // Aturan tak berhingga + jendela terbuka ke masa depan → pasti ada
    // occurrence di dalamnya (ekspansi tak terbatas ke depan).
    if rule.is_infinite() && to.is_none() {
        return true;
    }
    for_each(rule, dtstart, to, |occ| {
        // `occ` sudah < to (for_each); sisa syarat overlap: durasi
        // melewati batas bawah secara strict (berlaku juga utk dur = 0).
        occ + dur > from_u
    })
}

/// Kumpulkan awal occurrence (UTC) di dalam `[from, to)` — dipakai test
/// dan (menyusul) ekspansi tampilan kalender. `cap` membatasi hasil.
pub fn expand(
    rule: &RRule,
    dtstart: DateTime<FixedOffset>,
    from: Option<DateTime<Utc>>,
    to: Option<DateTime<Utc>>,
    cap: usize,
) -> Vec<DateTime<Utc>> {
    let mut out = Vec::new();
    let from_u = from.unwrap_or(DateTime::<Utc>::MIN_UTC);
    for_each(rule, dtstart, to, |occ| {
        if occ < from_u {
            return false; // di bawah batas bawah — lanjut
        }
        out.push(occ);
        out.len() >= cap
    });
    out
}

/// Seperti [`overlaps`], tetapi occurrence dalam `exdates` di-skip dan
/// `rdates` ikut dihitung (EXDATE menang atas RDATE pada instant sama).
pub fn overlaps_ex(
    rule: &RRule,
    dtstart: DateTime<FixedOffset>,
    dur: TimeDelta,
    from: Option<DateTime<Utc>>,
    to: Option<DateTime<Utc>>,
    exdates: &[DateTime<Utc>],
    rdates: &[DateTime<Utc>],
) -> bool {
    let dur = dur.max(TimeDelta::zero());
    let from_u = from.unwrap_or(DateTime::<Utc>::MIN_UTC);
    let to_u = to.unwrap_or(DateTime::<Utc>::MAX_UTC);
    if to_u <= from_u {
        return false;
    }
    // EXDATE daftarnya selalu berhingga → aturan tak berhingga tetap
    // punya occurrence masa depan di luar daftar itu.
    if rule.is_infinite() && to.is_none() {
        return true;
    }
    let hit = |occ: DateTime<Utc>| occ < to_u && occ + dur > from_u && !exdates.contains(&occ);
    if rdates.iter().any(|&r| hit(r)) {
        return true;
    }
    for_each(rule, dtstart, to, hit)
}

/// Seperti [`expand`], dengan EXDATE di-skip dan RDATE digabung
/// (terurut, tanpa duplikat, dipotong `cap`).
pub fn expand_ex(
    rule: &RRule,
    dtstart: DateTime<FixedOffset>,
    from: Option<DateTime<Utc>>,
    to: Option<DateTime<Utc>>,
    exdates: &[DateTime<Utc>],
    rdates: &[DateTime<Utc>],
    cap: usize,
) -> Vec<DateTime<Utc>> {
    let from_u = from.unwrap_or(DateTime::<Utc>::MIN_UTC);
    let to_u = to.unwrap_or(DateTime::<Utc>::MAX_UTC);
    let mut out: Vec<DateTime<Utc>> = Vec::new();
    for_each(rule, dtstart, to, |occ| {
        if occ < from_u || exdates.contains(&occ) {
            return false;
        }
        out.push(occ);
        out.len() >= cap
    });
    for &r in rdates {
        if r >= from_u && r < to_u && !exdates.contains(&r) && !out.contains(&r) {
            out.push(r);
        }
    }
    out.sort_unstable();
    out.dedup();
    out.truncate(cap);
    out
}

/// Parse satu batas jendela (RFC3339 atau tanggal `YYYY-MM-DD` → tengah
/// malam UTC) untuk ekspansi tampilan kalender web.
fn parse_window_instant(s: &str) -> Option<DateTime<Utc>> {
    let s = s.trim();
    if let Ok(d) = DateTime::parse_from_rfc3339(s) {
        return Some(d.with_timezone(&Utc));
    }
    NaiveDate::parse_from_str(s, "%Y-%m-%d")
        .ok()
        .and_then(|d| d.and_hms_opt(0, 0, 0))
        .map(|n| n.and_utc())
}

/// Jendela `[from, to)` terurut dari dua parameter query — urutan apa
/// pun diterima (frontend lama mengirim from/to terbalik secara historis).
pub fn parse_window(from: &str, to: &str) -> Option<(DateTime<Utc>, DateTime<Utc>)> {
    let a = parse_window_instant(from)?;
    let b = parse_window_instant(to)?;
    if a == b {
        return None;
    }
    Some(if a < b { (a, b) } else { (b, a) })
}

/// Ekspansi daftar event JSON (bentuk `event_json`) ke occurrence nyata
/// dalam jendela `[from, to)` — untuk tampilan web yang hanya bisa
/// me-render satu `startAt` per item.
///
/// - Event non-berulang: dipertahankan bila overlap jendela.
/// - Event berulang valid: diganti clone per occurrence (EXDATE dari
///   field temp `_exdates`/`_rdates` yang dilampirkan handler dari
///   ICS tersimpan); occurrence pertama = DTSTART itu sendiri.
/// - `recurring: true` + `occurrenceStart` disisipkan agar UI bisa
///   menandai occurrence seri (edit tetap ke event master).
/// - Field temp `_exdates`/`_rdates` selalu dibuang dari output.
pub fn expand_event_values(
    events: Vec<Value>,
    from: DateTime<Utc>,
    to: DateTime<Utc>,
) -> Vec<Value> {
    fn parse_instant(v: &Value) -> Option<DateTime<Utc>> {
        v.as_str()
            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
            .map(|d| d.with_timezone(&Utc))
    }
    fn parse_list(ev: &Value, key: &str) -> Vec<DateTime<Utc>> {
        ev.get(key)
            .and_then(|v| v.as_array())
            .map(|arr| arr.iter().filter_map(parse_instant).collect())
            .unwrap_or_default()
    }

    let mut out: Vec<Value> = Vec::new();
    for mut ev in events {
        let exdates = parse_list(&ev, "_exdates");
        let rdates = parse_list(&ev, "_rdates");
        if let Some(o) = ev.as_object_mut() {
            o.remove("_exdates");
            o.remove("_rdates");
        }
        let Some(start_off) = ev
            .get("startAt")
            .and_then(|v| v.as_str())
            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        else {
            continue;
        };
        let start_u = start_off.with_timezone(&Utc);
        let end_off = ev.get("endAt").and_then(|v| {
            v.as_str()
                .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        });
        let end_u = end_off.map(|d| d.with_timezone(&Utc)).unwrap_or(start_u);
        let dur = end_u - start_u;

        let rule = ev
            .get("rrule")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|r| !r.is_empty())
            .and_then(parse);
        match rule {
            Some(rule) => {
                for occ in expand_ex(
                    &rule,
                    start_off,
                    Some(from),
                    Some(to),
                    &exdates,
                    &rdates,
                    500,
                ) {
                    let mut clone = ev.clone();
                    if let Some(o) = clone.as_object_mut() {
                        o.insert("startAt".into(), json!(occ.to_rfc3339()));
                        if ev.get("endAt").and_then(|v| v.as_str()).is_some() {
                            o.insert("endAt".into(), json!((occ + dur).to_rfc3339()));
                        }
                        o.insert("recurring".into(), json!(true));
                        o.insert("occurrenceStart".into(), json!(occ.to_rfc3339()));
                    }
                    out.push(clone);
                }
            }
            None => {
                if start_u < to && end_u >= from {
                    out.push(ev);
                }
            }
        }
    }
    out.sort_by(|a, b| {
        let ka = a
            .get("startAt")
            .and_then(parse_instant)
            .unwrap_or(DateTime::<Utc>::MIN_UTC);
        let kb = b
            .get("startAt")
            .and_then(parse_instant)
            .unwrap_or(DateTime::<Utc>::MIN_UTC);
        ka.cmp(&kb)
    });
    out
}

// ── Test ──────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    /// `2026-01-05` = Senin, jam 10:00 WIB (+07:00) — anchor umum tes.
    fn dtstart() -> DateTime<FixedOffset> {
        DateTime::parse_from_rfc3339("2026-01-05T10:00:00+07:00").unwrap()
    }

    fn p(s: &str) -> RRule {
        parse(s).expect("parse valid")
    }

    fn occ(rule: &RRule, from: &str, to: &str, cap: usize) -> Vec<String> {
        let f = DateTime::parse_from_rfc3339(from)
            .unwrap()
            .with_timezone(&Utc);
        let t = DateTime::parse_from_rfc3339(to)
            .unwrap()
            .with_timezone(&Utc);
        expand(rule, dtstart(), Some(f), Some(t), cap)
            .iter()
            .map(|d| d.format("%Y-%m-%d %H:%M").to_string())
            .collect()
    }

    #[test]
    fn parse_valid_and_reject() {
        let r = p("FREQ=WEEKLY;BYDAY=MO,WE;INTERVAL=2;WKST=SU");
        assert_eq!(r.freq, Freq::Weekly);
        assert_eq!(r.interval, 2);
        assert_eq!(r.by_day.len(), 2);
        assert_eq!(r.wkst, Weekday::Sun);

        // prefix RRULE: juga diterima
        assert!(parse("RRULE:FREQ=DAILY;COUNT=3").is_some());
        // bagian tak didukung → tolak (bukan ekspansi salah)
        assert!(parse("FREQ=DAILY;BYSETPOS=1").is_none());
        assert!(parse("FREQ=HOURLY;COUNT=2").is_none());
        // COUNT + UNTIL bersamaan → tolak (RFC)
        assert!(parse("FREQ=DAILY;COUNT=3;UNTIL=20260201T000000Z").is_none());
        assert!(parse("FREQ=DAILY;INTERVAL=0").is_none());
        assert!(parse("BYDAY=MO").is_none()); // tanpa FREQ
        assert!(parse("bukan rrule").is_none());
    }

    #[test]
    fn exdate_skips_and_rdate_adds() {
        let rule = p("FREQ=WEEKLY;COUNT=4");
        // DTSTART Senin 2026-01-05 10:00 +07 → occurrence UTC 03:00.
        let ex = [DateTime::parse_from_rfc3339("2026-01-12T03:00:00+00:00")
            .unwrap()
            .with_timezone(&Utc)];
        let rd = [
            DateTime::parse_from_rfc3339("2026-01-14T03:00:00+00:00")
                .unwrap()
                .with_timezone(&Utc),
            // RDATE yang sama dengan EXDATE → EXDATE menang, tidak masuk.
            ex[0],
        ];
        let got = expand_ex(
            &rule,
            dtstart(),
            Some(
                DateTime::parse_from_rfc3339("2026-01-01T00:00:00+00:00")
                    .unwrap()
                    .with_timezone(&Utc),
            ),
            Some(
                DateTime::parse_from_rfc3339("2026-02-01T00:00:00+00:00")
                    .unwrap()
                    .with_timezone(&Utc),
            ),
            &ex,
            &rd,
            10,
        )
        .iter()
        .map(|d| d.format("%Y-%m-%d %H:%M").to_string())
        .collect::<Vec<_>>();
        assert_eq!(
            got,
            vec![
                "2026-01-05 03:00",
                "2026-01-14 03:00",
                "2026-01-19 03:00",
                "2026-01-26 03:00"
            ]
        );
        // overlaps_ex: jendela hanya berisi occurrence ter-EXDATE → false.
        assert!(!overlaps_ex(
            &rule,
            dtstart(),
            TimeDelta::minutes(30),
            Some(
                DateTime::parse_from_rfc3339("2026-01-12T00:00:00+00:00")
                    .unwrap()
                    .with_timezone(&Utc)
            ),
            Some(
                DateTime::parse_from_rfc3339("2026-01-13T00:00:00+00:00")
                    .unwrap()
                    .with_timezone(&Utc)
            ),
            &ex,
            &[],
        ));
    }

    #[test]
    fn expand_event_values_recurring_window() {
        let weekly = json!({
            "id": "e1", "title": "Standup",
            "startAt": "2026-01-05T10:00:00+07:00", "endAt": "2026-01-05T10:30:00+07:00",
            "rrule": "FREQ=WEEKLY;COUNT=4",
        });
        let once = json!({
            "id": "e2", "title": "Sekali",
            "startAt": "2026-01-20T09:00:00+07:00", "endAt": null, "rrule": null,
        });
        let outside = json!({
            "id": "e3", "title": "Luar jendela",
            "startAt": "2026-03-01T09:00:00+07:00", "endAt": null, "rrule": null,
        });
        let (from, to) =
            parse_window("2026-01-12T00:00:00Z", "2026-01-31T00:00:00Z").expect("window");
        let out = expand_event_values(vec![weekly, once, outside], from, to);
        // Occurrence Senin 12/19/26 (UTC 03:00) + event sekali 20 Jan; e3 gugur.
        assert_eq!(out.len(), 4, "{out:?}");
        assert_eq!(out[0]["recurring"], true);
        assert!(out[0]["startAt"]
            .as_str()
            .unwrap()
            .starts_with("2026-01-12"));
        assert!(out.iter().all(|e| e.get("_exdates").is_none()));
        // Urutan: 12 Jan (e1), 19 Jan (e1), 20 Jan (e2, sekali), 26 Jan (e1).
        assert_eq!(out[2]["id"], "e2");
        assert_eq!(out[3]["id"], "e1");
    }

    #[test]
    fn parse_until_forms() {
        let r = p("FREQ=DAILY;UNTIL=20260110T030000Z");
        assert_eq!(
            r.until,
            Some(Until::At(
                Utc.with_ymd_and_hms(2026, 1, 10, 3, 0, 0).unwrap()
            ))
        );
        let r = p("FREQ=DAILY;UNTIL=20260110");
        assert_eq!(
            r.until,
            Some(Until::Date(NaiveDate::from_ymd_opt(2026, 1, 10).unwrap()))
        );
    }

    #[test]
    fn daily_interval_count() {
        // Senin 5 Jan 10:00 WIB, tiap 2 hari, 3 occurrence → 5, 7, 9 Jan
        let r = p("FREQ=DAILY;INTERVAL=2;COUNT=3");
        let out = occ(&r, "2026-01-01T00:00:00Z", "2026-02-01T00:00:00Z", 100);
        assert_eq!(
            out,
            vec!["2026-01-05 03:00", "2026-01-07 03:00", "2026-01-09 03:00"]
        );
    }

    #[test]
    fn weekly_byday() {
        // Senin + Rabu, window Jan 11–25 → 12, 14, 19, 21 Jan
        let r = p("FREQ=WEEKLY;BYDAY=MO,WE");
        let out = occ(&r, "2026-01-11T00:00:00Z", "2026-01-25T00:00:00Z", 100);
        assert_eq!(
            out,
            vec![
                "2026-01-12 03:00",
                "2026-01-14 03:00",
                "2026-01-19 03:00",
                "2026-01-21 03:00",
            ]
        );
    }

    #[test]
    fn weekly_interval_alignment() {
        // DTSTART Rabu 7 Jan 10:00 WIB; minggu genap (2 mingguan, WKST=MO
        // default) → 7 Jan (minggu ke-0), 21 Jan (ke-2), 4 Feb (ke-4)
        let r = p("FREQ=WEEKLY;INTERVAL=2");
        let dt = DateTime::parse_from_rfc3339("2026-01-07T10:00:00+07:00").unwrap();
        let f = Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap();
        let t = Utc.with_ymd_and_hms(2026, 2, 10, 0, 0, 0).unwrap();
        let out: Vec<String> = expand(&r, dt, Some(f), Some(t), 100)
            .iter()
            .map(|d| d.format("%Y-%m-%d %H:%M").to_string())
            .collect();
        assert_eq!(
            out,
            vec!["2026-01-07 03:00", "2026-01-21 03:00", "2026-02-04 03:00",]
        );
    }

    #[test]
    fn monthly_second_tuesday() {
        // DTSTART = Selasa ke-2 Jan 2026 (13 Jan) → Feb 10, Mar 10
        let r = p("FREQ=MONTHLY;BYDAY=2TU");
        let out = occ(&r, "2026-02-01T00:00:00Z", "2026-04-01T00:00:00Z", 100);
        assert_eq!(out, vec!["2026-02-10 03:00", "2026-03-10 03:00"]);
    }

    #[test]
    fn monthly_default_skips_short_months() {
        // DTSTART 31 Jan 2026 → Feb & Apr tanpa hari-31 dilewati (RFC 5545),
        // hanya bulan yang punya hari-31 yang match.
        let r = p("FREQ=MONTHLY");
        let dt = DateTime::parse_from_rfc3339("2026-01-31T10:00:00+07:00").unwrap();
        let f = Utc.with_ymd_and_hms(2026, 2, 1, 0, 0, 0).unwrap();
        let t = Utc.with_ymd_and_hms(2026, 5, 1, 0, 0, 0).unwrap();
        let out: Vec<String> = expand(&r, dt, Some(f), Some(t), 100)
            .iter()
            .map(|d| d.format("%Y-%m-%d %H:%M").to_string())
            .collect();
        assert_eq!(out, vec!["2026-03-31 03:00"]);
    }

    #[test]
    fn monthly_bymonthday_negative() {
        // DTSTART 5 Jan; BYMONTHDAY=-1 → akhir bulan: 31 Jan, 28 Feb, 31 Mar
        let r = p("FREQ=MONTHLY;BYMONTHDAY=-1");
        let out = occ(&r, "2026-01-10T00:00:00Z", "2026-04-01T00:00:00Z", 100);
        assert_eq!(
            out,
            vec!["2026-01-31 03:00", "2026-02-28 03:00", "2026-03-31 03:00"]
        );
    }

    #[test]
    fn yearly_leap_day() {
        // DTSTART 29 Feb 2024 → hanya tahun kabisat (2028, 2032)
        let rule = p("FREQ=YEARLY");
        let dt = DateTime::parse_from_rfc3339("2024-02-29T10:00:00+07:00").unwrap();
        let f = Utc.with_ymd_and_hms(2025, 1, 1, 0, 0, 0).unwrap();
        let t = Utc.with_ymd_and_hms(2033, 1, 1, 0, 0, 0).unwrap();
        let out: Vec<String> = expand(&rule, dt, Some(f), Some(t), 10)
            .iter()
            .map(|d| d.format("%Y-%m-%d").to_string())
            .collect();
        assert_eq!(out, vec!["2028-02-29", "2032-02-29"]);
    }

    #[test]
    fn yearly_nth_weekday() {
        // Thanksgiving-style: BYDAY=4TH (Kamis ke-4), mulai 26 Nov 2026 →
        // 25 Nov 2027 (Kamis ke-4 Nov 2027)
        let r = p("FREQ=YEARLY;BYMONTH=11;BYDAY=4TH");
        let out = occ(&r, "2026-11-27T00:00:00Z", "2028-01-01T00:00:00Z", 10);
        assert_eq!(out, vec!["2027-11-25 03:00"]);
    }

    #[test]
    fn until_stops_expansion() {
        let r = p("FREQ=DAILY;UNTIL=20260108T030000Z"); // = 10:00 WIB 8 Jan
        let out = occ(&r, "2026-01-01T00:00:00Z", "2026-02-01T00:00:00Z", 100);
        // 5,6,7,8 Jan (8 Jan 03:00Z ≤ until 03:00Z ✓; 9 Jan lewat)
        assert_eq!(out.len(), 4);
        assert_eq!(out.last().unwrap(), "2026-01-08 03:00");
    }

    #[test]
    fn overlaps_rules() {
        let daily = p("FREQ=DAILY"); // tak berhingga
        let dt = dtstart(); // 5 Jan 2026 03:00Z

        // Jendela sebelum DTSTART → tidak ada occurrence
        assert!(!overlaps(
            &daily,
            dt,
            TimeDelta::zero(),
            Some(Utc.with_ymd_and_hms(2025, 1, 1, 0, 0, 0).unwrap()),
            Some(Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap())
        ));
        // Jendela jauh setelah DTSTART → aturan tak berhingga selalu cocok
        assert!(overlaps(
            &daily,
            dt,
            TimeDelta::zero(),
            Some(Utc.with_ymd_and_hms(2030, 6, 1, 0, 0, 0).unwrap()),
            Some(Utc.with_ymd_and_hms(2030, 6, 2, 0, 0, 0).unwrap())
        ));
        // Tanpa batas atas (to = None) → tak berhingga = selalu true
        assert!(overlaps(&daily, dt, TimeDelta::zero(), None, None));

        // COUNT=3 (5,6,7 Jan) — jendela setelah 7 Jan → false
        let c3 = p("FREQ=DAILY;COUNT=3");
        assert!(!overlaps(
            &c3,
            dt,
            TimeDelta::zero(),
            Some(Utc.with_ymd_and_hms(2026, 1, 10, 0, 0, 0).unwrap()),
            Some(Utc.with_ymd_and_hms(2026, 1, 20, 0, 0, 0).unwrap())
        ));
        // Jendela 6 Jan → occurrence ke-2 di dalamnya → true
        assert!(overlaps(
            &c3,
            dt,
            TimeDelta::zero(),
            Some(Utc.with_ymd_and_hms(2026, 1, 6, 0, 0, 0).unwrap()),
            Some(Utc.with_ymd_and_hms(2026, 1, 7, 0, 0, 0).unwrap())
        ));
        // Window mulai tepat di occurrence (03:00Z) dengan dur=0 → strict
        // `occ + dur > from` false (occ == from) → cek occurrence berikutnya
        assert!(!overlaps(
            &c3,
            dt,
            TimeDelta::zero(),
            Some(Utc.with_ymd_and_hms(2026, 1, 8, 3, 0, 0).unwrap()),
            Some(Utc.with_ymd_and_hms(2026, 1, 9, 0, 0, 0).unwrap())
        ));

        // Durasi 1 jam: jendela mulai 03:30Z (di dalam occurrence pertama)
        // → overlap berkat durasi
        assert!(overlaps(
            &c3,
            dt,
            TimeDelta::minutes(60),
            Some(Utc.with_ymd_and_hms(2026, 1, 5, 3, 30, 0).unwrap()),
            Some(Utc.with_ymd_and_hms(2026, 1, 5, 4, 0, 0).unwrap())
        ));
    }

    #[test]
    fn count_includes_occurrences_before_window() {
        // COUNT=2 (5,6 Jan) — jendela 7–10 Jan: kuota habis → false,
        // meski iterasi melewati occurrence di luar jendela.
        let r = p("FREQ=DAILY;COUNT=2");
        assert!(!overlaps(
            &r,
            dtstart(),
            TimeDelta::zero(),
            Some(Utc.with_ymd_and_hms(2026, 1, 7, 0, 0, 0).unwrap()),
            Some(Utc.with_ymd_and_hms(2026, 1, 10, 0, 0, 0).unwrap())
        ));
    }

    #[test]
    fn unsupported_parts_fall_back() {
        // EXDATE tidak didukung → parse None → caller perlakukan
        // non-berulang (perilaku lama), bukan ekspansi salah.
        assert!(parse("FREQ=WEEKLY;BYDAY=MO;EXDATE=20260112T030000Z").is_none());
    }
}
