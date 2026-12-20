//! Parser/generator vCard 3.0 (RFC 6352) untuk CardDAV.
//!
//! Ditulis ringan di atas util `caldav::ics` (escape, fold, unfold —
//! aturan escape vCard identik dengan iCalendar). Cakupan MVP properti
//! yang dipakai aplikasi: UID, FN, N, EMAIL, TEL, ORG, TITLE, NOTE, REV.

use chrono::Utc;

use crate::caldav::ics::{fold, ics_escape, ics_unescape, unfold};

/// Satu kartu kontak siap serialize / hasil parse.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VCard {
    pub uid: String,
    pub first: Option<String>,
    pub last: Option<String>,
    /// FN (sudah difallback bila kosong saat parse).
    pub display_name: String,
    pub email: Option<String>,
    pub phone: Option<String>,
    pub organization: Option<String>,
    pub title: Option<String>,
    pub note: Option<String>,
}

/// Susun nama tampilan dari nama depan + belakang, dengan fallback.
pub fn display_name(first: &str, last: &str, fallback: &str) -> String {
    let full = format!("{first} {last}").trim().to_string();
    if !full.is_empty() {
        full
    } else if !fallback.trim().is_empty() {
        fallback.trim().to_string()
    } else {
        "(tanpa nama)".into()
    }
}

/// Baris properti bila nilainya tidak kosong.
fn push_prop(lines: &mut Vec<String>, name: &str, value: Option<&str>) {
    if let Some(v) = value {
        let v = v.trim();
        if !v.is_empty() {
            lines.push(format!("{name}:{}", ics_escape(v)));
        }
    }
}

/// Bangun dokumen vCard 3.0 dari struktur [`VCard`] (field terurai).
/// `FN` dihitung dari nama depan/belakang dengan fallback email.
pub fn build(card: &VCard) -> String {
    let first = card.first.as_deref().unwrap_or("");
    let last = card.last.as_deref().unwrap_or("");
    let fn_name = display_name(first, last, card.email.as_deref().unwrap_or(""));
    let mut lines = vec![
        "BEGIN:VCARD".into(),
        "VERSION:3.0".into(),
        format!("FN:{}", ics_escape(&fn_name)),
        // N: family;given;additional;prefix;suffix
        format!(
            "N:{};{};;;",
            ics_escape(last.trim()),
            ics_escape(first.trim())
        ),
        format!("UID:{}", ics_escape(&card.uid)),
        format!("REV:{}", Utc::now().format("%Y%m%dT%H%M%SZ")),
    ];
    push_prop(&mut lines, "EMAIL", card.email.as_deref());
    push_prop(&mut lines, "TEL;TYPE=CELL", card.phone.as_deref());
    push_prop(&mut lines, "ORG", card.organization.as_deref());
    push_prop(&mut lines, "TITLE", card.title.as_deref());
    push_prop(&mut lines, "NOTE", card.note.as_deref());
    lines.push("END:VCARD".into());

    lines.into_iter().map(fold).collect::<Vec<_>>().join("\r\n")
}

/// Ambil nilai properti pertama dari nama (tanpa parameter) — contoh:
/// `EMAIL;TYPE=INTERNET:x@y` dengan nama `EMAIL` → `x@y`.
fn prop_value<'a>(lines: &[&'a str], name: &str) -> Option<&'a str> {
    for line in lines {
        let Some(colon) = line.find(':') else {
            continue;
        };
        let head = &line[..colon];
        let prop_name = head.split(';').next().unwrap_or("").trim();
        if prop_name.eq_ignore_ascii_case(name) {
            let v = line[colon + 1..].trim();
            if !v.is_empty() {
                return Some(v);
            }
        }
    }
    None
}

/// Parse dokumen vCard → struktur [`VCard`].
///
/// Mengembalikan `None` bila bukan vCard (tidak ada `BEGIN:VCARD` dan
/// tidak ada satu pun properti yang dikenal).
pub fn parse(body: &str) -> Option<VCard> {
    let flat = unfold(body);
    let is_vcard = flat.contains("BEGIN:VCARD");
    let lines: Vec<&str> = flat.lines().collect();
    if !is_vcard && prop_value(&lines, "FN").is_none() && prop_value(&lines, "EMAIL").is_none() {
        return None;
    }

    let mut card = VCard {
        uid: prop_value(&lines, "UID").unwrap_or("").to_string(),
        email: prop_value(&lines, "EMAIL").map(ics_unescape),
        phone: prop_value(&lines, "TEL").map(ics_unescape),
        organization: prop_value(&lines, "ORG").map(ics_unescape),
        title: prop_value(&lines, "TITLE").map(ics_unescape),
        note: prop_value(&lines, "NOTE").map(ics_unescape),
        ..Default::default()
    };

    // N: family;given;… → last;first
    if let Some(n) = prop_value(&lines, "N") {
        let mut parts = n.split(';');
        let last = parts.next().unwrap_or("").trim();
        let first = parts.next().unwrap_or("").trim();
        if !last.is_empty() {
            card.last = Some(ics_unescape(last));
        }
        if !first.is_empty() {
            card.first = Some(ics_unescape(first));
        }
    }

    let fn_raw = prop_value(&lines, "FN").map(ics_unescape);
    card.display_name = match fn_raw {
        Some(fn_name) if !fn_name.trim().is_empty() => fn_name,
        _ => display_name(
            card.first.as_deref().unwrap_or(""),
            card.last.as_deref().unwrap_or(""),
            card.email.as_deref().unwrap_or(""),
        ),
    };

    // minimal: ada FN atau salah satu field yang dikenal
    if !is_vcard
        && card.display_name == "(tanpa nama)"
        && card.email.is_none()
        && card.phone.is_none()
    {
        return None;
    }
    Some(card)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_build_parse() {
        let vcf = build(&VCard {
            uid: "ct-1@ravaa-drive".into(),
            first: Some("Rahmad".into()),
            last: Some("Kholif".into()),
            email: Some("rahmad@example.com".into()),
            phone: Some("+62 812-0000-0000".into()),
            organization: Some("Ravaa Corp".into()),
            title: Some("Engineer".into()),
            note: Some("Teman\nkantor".into()),
            ..Default::default()
        });
        let p = parse(&vcf).expect("parse balik");
        assert_eq!(p.uid, "ct-1@ravaa-drive");
        assert_eq!(p.display_name, "Rahmad Kholif");
        assert_eq!(p.first.as_deref(), Some("Rahmad"));
        assert_eq!(p.last.as_deref(), Some("Kholif"));
        assert_eq!(p.email.as_deref(), Some("rahmad@example.com"));
        assert_eq!(p.phone.as_deref(), Some("+62 812-0000-0000"));
        assert_eq!(p.organization.as_deref(), Some("Ravaa Corp"));
        assert_eq!(p.title.as_deref(), Some("Engineer"));
        assert_eq!(p.note.as_deref(), Some("Teman\nkantor"));
    }

    #[test]
    fn parse_fn_only_and_escapes() {
        let vcf = "BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Dewi\\, Sari\r\n\
                   EMAIL:dewi@example.com\r\nEND:VCARD";
        let p = parse(vcf).unwrap();
        assert_eq!(p.display_name, "Dewi, Sari");
        assert_eq!(p.email.as_deref(), Some("dewi@example.com"));
        assert_eq!(p.first, None); // tanpa N → kosong
    }

    #[test]
    fn parse_rejects_non_vcard() {
        assert!(parse("bukan vcard sama sekali").is_none());
        assert!(parse("").is_none());
    }

    #[test]
    fn fold_long_note() {
        let note = "n".repeat(200);
        let vcf = build(&VCard {
            uid: "u@x".into(),
            first: Some("A".into()),
            last: Some("B".into()),
            note: Some(note.clone()),
            ..Default::default()
        });
        assert!(vcf.lines().all(|l| l.len() <= 76), "harus ter-fold");
        let p = parse(&vcf).unwrap();
        assert_eq!(p.note.as_deref(), Some(note.as_str()));
    }
}
