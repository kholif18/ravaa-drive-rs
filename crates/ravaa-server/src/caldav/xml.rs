//! Generator & parser XML ringan untuk CalDAV (RFC 4791, 6764, 6578).
//!
//! Sisi server tidak memakai crate XML — request cukup diparse dengan
//! pencarian elemen berbasis string (properti yang dibaca: time-range,
//! sync-token, href, displayname), sedangkan respons disusun manual.
//! Reuse escape dari `webdav::xml`.

pub use crate::webdav::xml::escape_xml as esc;

/// Satu resource dalam respons 207 Multi-Status.
/// `props` = XML inner `<D:prop>…</D:prop>` yang sudah jadi.
pub struct CalResource {
    /// Path lengkap (sudah di-encode), mis. `/caldav/calendars/u1/c1/x.ics`
    pub href: String,
    /// Isi propstat — dibungkus `multistatus()` di sini
    pub props: String,
}

/// Susun dokumen 207 Multi-Status.
///
/// `extra` = elemen tambahan setelah semua `<D:response>` (mis.
/// `<D:sync-token>…</D:sync-token>` pada respons sync-collection).
pub fn multistatus(resources: &[CalResource], extra: &str) -> String {
    multistatus_inner(resources, &[], extra)
}

/// Seperti [`multistatus`], plus `<D:response>` 404 untuk href yang tidak
/// ditemukan (dipakai `calendar-multiget` — RFC 4791 §7.9).
pub fn multistatus_missing(resources: &[CalResource], missing: &[String], extra: &str) -> String {
    multistatus_inner(resources, missing, extra)
}

fn multistatus_inner(resources: &[CalResource], missing: &[String], extra: &str) -> String {
    let mut xml = String::from(
        r#"<?xml version="1.0" encoding="utf-8"?>
<D:multistatus xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:caldav" xmlns:CS="http://calendarserver.org/ns/" xmlns:A="http://apple.com/ns/ical/">"#,
    );
    for r in resources {
        xml.push_str(&format!(
            r#"
<D:response>
  <D:href>{}</D:href>
  <D:propstat>
    <D:prop>
{}
    </D:prop>
    <D:status>HTTP/1.1 200 OK</D:status>
  </D:propstat>
</D:response>"#,
            esc(&r.href),
            r.props
        ));
    }
    for href in missing {
        xml.push_str(&format!(
            r#"
<D:response>
  <D:href>{}</D:href>
  <D:propstat>
    <D:prop/>
    <D:status>HTTP/1.1 404 Not Found</D:status>
  </D:propstat>
</D:response>"#,
            esc(href)
        ));
    }
    if !extra.is_empty() {
        xml.push('\n');
        xml.push_str(extra);
    }
    xml.push_str("\n</D:multistatus>\n");
    xml
}

// ── Builder prop per jenis resource ───────────────────────────────────────

/// Props untuk `current-user-principal` di root `/caldav/`.
pub fn root_props(user_path: &str) -> String {
    format!(
        r#"<D:resourcetype><D:collection/></D:resourcetype>
    <D:current-user-principal><D:href>{}</D:href></D:current-user-principal>
    <D:principal-URL><D:href>{}</D:href></D:principal-URL>"#,
        esc(user_path),
        esc(user_path)
    )
}

/// Props untuk resource principal.
pub fn principal_props(
    display: &str,
    principal_path: &str,
    home_path: &str,
    email: &str,
) -> String {
    format!(
        r#"<D:resourcetype><D:principal/><D:collection/></D:resourcetype>
    <D:displayname>{}</D:displayname>
    <D:principal-URL><D:href>{}</D:href></D:principal-URL>
    <C:calendar-home-set><D:href>{}</D:href></C:calendar-home-set>
    <C:calendar-user-address-set><D:href>mailto:{}</D:href></C:calendar-user-address-set>"#,
        esc(display),
        esc(principal_path),
        esc(home_path),
        esc(email)
    )
}

/// Props untuk calendar-home (folder daftar kalender).
pub fn home_props(display: &str, principal_path: &str) -> String {
    format!(
        r#"<D:resourcetype><D:collection/></D:resourcetype>
    <D:displayname>{}</D:displayname>
    <D:principal-URL><D:href>{}</D:href></D:principal-URL>"#,
        esc(display),
        esc(principal_path)
    )
}

/// Props untuk satu collection kalender.
pub fn calendar_props(
    name: &str,
    description: Option<&str>,
    color: &str,
    ctag: &str,
    owner_principal: &str,
) -> String {
    let desc = match description {
        Some(d) if !d.is_empty() => format!(
            "\n    <C:calendar-description>{}</C:calendar-description>",
            esc(d)
        ),
        _ => String::new(),
    };
    format!(
        r#"<D:resourcetype><D:collection/><C:calendar/></D:resourcetype>
    <D:displayname>{}</D:displayname>{}
    <A:calendar-color>{}</A:calendar-color>
    <CS:getctag>{}</CS:getctag>
    <C:supported-calendar-component-set><C:comp name="VEVENT"/></C:supported-calendar-component-set>
    <C:supported-calendar-data><C:calendar-data content-type="text/calendar" version="2.0"/></C:supported-calendar-data>
    <D:owner><D:href>{}</D:href></D:owner>"#,
        esc(name),
        desc,
        esc(color),
        esc(ctag),
        esc(owner_principal)
    )
}

/// Props untuk satu event (resource biasa, bukan collection).
///
/// `calendar_data` diisi bila klien memintanya (dibungkus escape).
pub fn event_props(
    display: &str,
    etag: &str,
    last_modified: &str,
    calendar_data: Option<&str>,
) -> String {
    let data = match calendar_data {
        Some(d) => format!("\n    <C:calendar-data>{}</C:calendar-data>", esc(d)),
        None => String::new(),
    };
    format!(
        r#"<D:resourcetype/>
    <D:displayname>{}</D:displayname>
    <D:getcontenttype>text/calendar; charset=utf-8</D:getcontenttype>
    <D:getetag>{}</D:getetag>
    <D:getlastmodified>{}</D:getlastmodified>{}"#,
        esc(display),
        esc(etag),
        esc(last_modified),
        data
    )
}

// ── Parser request (string-based, tanpa crate XML) ────────────────────────

/// Balik escape XML.
pub fn unescape(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// Cari `<prefix:local …>text</prefix:local>` pertama — prefix namespace
/// bebas (`D:`, `C:`, tanpa prefix). Return `None` bila tidak ada /
/// self-closing.
pub fn extract_tag_text(body: &str, local: &str) -> Option<String> {
    let mut search = 0usize;
    while let Some(rel) = body[search..].find('<') {
        let lt = search + rel;
        let rest = &body[lt + 1..];
        let gt = rest.find('>')?;
        let head = &rest[..gt];
        if head.starts_with('/') || head.starts_with('?') {
            search = lt + 1;
            continue;
        }
        let patname = head.split_whitespace().next().unwrap_or("");
        let name_local = patname.rsplit(':').next().unwrap_or(patname);
        if name_local != local {
            search = lt + 1;
            continue;
        }
        if head.ends_with('/') {
            return None; // self-closing
        }
        let content_start = lt + 1 + gt + 1;
        let close = format!("</{patname}>");
        let close_at = body[content_start..].find(&close)?;
        return Some(unescape(&body[content_start..content_start + close_at]));
    }
    None
}

/// Cari atribut pertama dari elemen `<prefix:local … attr="value">`.
pub fn extract_attr(body: &str, local: &str, attr: &str) -> Option<String> {
    let mut search = 0usize;
    while let Some(rel) = body[search..].find('<') {
        let lt = search + rel;
        let rest = &body[lt + 1..];
        let gt = rest.find('>')?;
        let head = &rest[..gt];
        if head.starts_with('/') || head.starts_with('?') {
            search = lt + 1;
            continue;
        }
        let patname = head.split_whitespace().next().unwrap_or("");
        let name_local = patname.rsplit(':').next().unwrap_or(patname);
        if name_local != local {
            search = lt + 1;
            continue;
        }
        // segmen atribut setelah nama elemen
        let after = &head[patname.len()..];
        let needle = format!("{attr}=");
        if let Some(p) = after.find(&needle) {
            let mut v = &after[p + needle.len()..];
            if let Some(stripped) = v.strip_prefix('"') {
                let end = stripped.find('"')?;
                return Some(unescape(&stripped[..end]));
            } else {
                let end = v.find(' ').unwrap_or(v.len());
                v = &v[..end];
                return Some(unescape(v));
            }
        }
        // elemen cocok tapi atribut tidak ada — lanjut cari elemen berikutnya
        search = lt + 1;
    }
    None
}

/// Kumpulkan semua `<…href>isi</…href>` (untuk `calendar-multiget`).
pub fn extract_hrefs(body: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut search = 0usize;
    while let Some(rel) = body[search..].find("<") {
        let lt = search + rel;
        let rest = &body[lt + 1..];
        let Some(gt) = rest.find('>') else { break };
        let head = &rest[..gt];
        if head.starts_with('/') || head.starts_with('?') {
            search = lt + 1;
            continue;
        }
        let patname = head.split_whitespace().next().unwrap_or("");
        let name_local = patname.rsplit(':').next().unwrap_or(patname);
        if name_local != "href" {
            search = lt + 1;
            continue;
        }
        let content_start = lt + 1 + gt + 1;
        let close = format!("</{patname}>");
        if let Some(close_at) = body[content_start..].find(&close) {
            out.push(unescape(&body[content_start..content_start + close_at]));
            search = content_start + close_at + close.len();
        } else {
            search = lt + 1;
        }
    }
    out
}

/// Jenis REPORT yang diminta klien.
#[derive(Debug, PartialEq, Eq)]
pub enum ReportKind {
    CalendarQuery,
    SyncCollection,
    CalendarMultiget,
    Unknown,
}

/// Deteksi jenis REPORT dari isi body.
pub fn report_kind(body: &str) -> ReportKind {
    if body.contains("sync-collection") {
        ReportKind::SyncCollection
    } else if body.contains("calendar-multiget") {
        ReportKind::CalendarMultiget
    } else if body.contains("calendar-query") {
        ReportKind::CalendarQuery
    } else {
        ReportKind::Unknown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_tag_text_variates_prefix() {
        let body = r#"<D:multistatus><C:calendar-home-set><D:href>/caldav/calendars/u1/</D:href></C:calendar-home-set></D:multistatus>"#;
        assert_eq!(
            extract_tag_text(body, "calendar-home-set").unwrap(),
            "<D:href>/caldav/calendars/u1/</D:href>"
        );
        assert_eq!(
            extract_tag_text(body, "href").unwrap(),
            "/caldav/calendars/u1/"
        );
        assert_eq!(extract_tag_text(body, "tidak-ada"), None);
    }

    #[test]
    fn extract_time_range_and_sync_token() {
        let q = r#"<C:filter><C:comp-filter name="VCALENDAR"><C:comp-filter name="VEVENT"><C:time-range start="20261201T000000Z" end="20270101T000000Z"/></C:comp-filter></C:comp-filter></C:filter>"#;
        assert_eq!(
            extract_attr(q, "time-range", "start").as_deref(),
            Some("20261201T000000Z")
        );
        assert_eq!(
            extract_attr(q, "time-range", "end").as_deref(),
            Some("20270101T000000Z")
        );

        let s = r#"<D:sync-collection><D:sync-token>token-lama</D:sync-token><D:sync-level>1</D:sync-level></D:sync-collection>"#;
        assert_eq!(
            extract_tag_text(s, "sync-token").as_deref(),
            Some("token-lama")
        );
    }

    #[test]
    fn href_collection() {
        let body = r#"<C:calendar-multiget><D:href>/caldav/calendars/u/c/a.ics</D:href><D:href>/caldav/calendars/u/c/b.ics</D:href></C:calendar-multiget>"#;
        assert_eq!(extract_hrefs(body).len(), 2);
    }

    #[test]
    fn unescape_roundtrip() {
        assert_eq!(unescape(&esc("a<b & \"c\"")), "a<b & \"c\"");
    }
}
