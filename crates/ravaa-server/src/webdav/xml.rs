//! Generator XML untuk respons WebDAV (PROPFIND 207 Multi-Status, LOCK).

/// Resource untuk respons PROPFIND.
pub struct DavResource {
    /// URL path yang sudah di-encode (mis. `/webdav/my%20file.txt`).
    pub href: String,
    pub is_collection: bool,
    pub display_name: String,
    pub content_length: Option<i64>,
    /// Tanggal RFC 7231 (mis. `Mon, 18 Dec 2026 00:00:00 GMT`).
    pub last_modified: String,
    pub etag: String,
    pub content_type: Option<String>,
}

/// Escape karakter XML khusus.
pub fn escape_xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// Encode path untuk href — percent-encoding per segmen.
/// Karakter unreserved (RFC 3986) dipertahankan, sisanya di-encode.
pub fn encode_href(path: &str) -> String {
    path.split('/')
        .map(|segment| {
            segment
                .bytes()
                .map(|b| match b {
                    b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                        (b as char).to_string()
                    }
                    _ => format!("%{b:02X}"),
                })
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// Format tanggal ISO 8601 → RFC 7231 (`Mon, 18 Dec 2026 00:00:00 GMT`).
pub fn format_http_date(iso: &str) -> String {
    chrono::DateTime::parse_from_rfc3339(iso)
        .map(|dt| {
            dt.with_timezone(&chrono::Utc)
                .format("%a, %d %b %Y %H:%M:%S GMT")
                .to_string()
        })
        .unwrap_or_else(|_| {
            // Fallback: waktu sekarang (format yang sama)
            chrono::Utc::now()
                .format("%a, %d %b %Y %H:%M:%S GMT")
                .to_string()
        })
}

/// Generate XML respons PROPFIND (207 Multi-Status).
///
/// Format mengikuti RFC 4918 Section 14:
/// ```xml
/// <D:multistatus xmlns:D="DAV:">
///   <D:response>
///     <D:href>/webdav/path</D:href>
///     <D:propstat>
///       <D:prop>...</D:prop>
///       <D:status>HTTP/1.1 200 OK</D:status>
///     </D:propstat>
///   </D:response>
/// </D:multistatus>
/// ```
pub fn multistatus_xml(resources: &[DavResource]) -> String {
    let mut xml = String::from(
        r#"<?xml version="1.0" encoding="utf-8"?>
<D:multistatus xmlns:D="DAV:">"#,
    );

    for r in resources {
        xml.push_str(&format!(
            r#"
<D:response>
  <D:href>{}</D:href>
  <D:propstat>
    <D:prop>"#,
            escape_xml(&r.href)
        ));

        // resourcetype
        if r.is_collection {
            xml.push_str("\n    <D:resourcetype><D:collection/></D:resourcetype>");
        } else {
            xml.push_str("\n    <D:resourcetype/>");
            // getcontenttype + getcontentlength hanya untuk file
            if let Some(ct) = &r.content_type {
                xml.push_str(&format!(
                    "\n    <D:getcontenttype>{}</D:getcontenttype>",
                    escape_xml(ct)
                ));
            }
            if let Some(len) = r.content_length {
                xml.push_str(&format!(
                    "\n    <D:getcontentlength>{len}</D:getcontentlength>"
                ));
            }
        }

        // displayname
        xml.push_str(&format!(
            "\n    <D:displayname>{}</D:displayname>",
            escape_xml(&r.display_name)
        ));
        // getlastmodified
        xml.push_str(&format!(
            "\n    <D:getlastmodified>{}</D:getlastmodified>",
            escape_xml(&r.last_modified)
        ));
        // getetag
        xml.push_str(&format!(
            "\n    <D:getetag>{}</D:getetag>",
            escape_xml(&r.etag)
        ));

        xml.push_str(
            r#"
    </D:prop>
    <D:status>HTTP/1.1 200 OK</D:status>
  </D:propstat>
</D:response>"#,
        );
    }

    xml.push_str("\n</D:multistatus>");
    xml
}

/// Generate XML respons LOCK — lock token palsu (kompatibilitas klien).
///
/// Sebagian besar klien (Windows Explorer, macOS Finder, davfs2)
/// memerlukan respons LOCK yang valid untuk membuka file. Lock ini
/// tidak disimpan di server (fire-and-forget) — cukup untuk
/// kompatibilitas. `<D:lockroot>` wajib ada menurut RFC 4918 §9.10.6
/// dan parser davfs2 menolak respons tanpa elemen itu (tulis via
/// mount davfs2 gagal `Input/output error`).
pub fn lock_xml(token: &str, lockroot_href: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<D:prop xmlns:D="DAV:">
  <D:lockdiscovery>
    <D:activelock>
      <D:locktype><D:write/></D:locktype>
      <D:lockscope><D:exclusive/></D:lockscope>
      <D:depth>infinity</D:depth>
      <D:owner>
        <D:href>ravaa-drive</D:href>
      </D:owner>
      <D:timeout>Second-604800</D:timeout>
      <D:locktoken>
        <D:href>opaquelocktoken:{token}</D:href>
      </D:locktoken>
      <D:lockroot>
        <D:href>{}</D:href>
      </D:lockroot>
    </D:activelock>
  </D:lockdiscovery>
</D:prop>"#,
        escape_xml(lockroot_href)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_handles_special_chars() {
        assert_eq!(
            escape_xml("a & b < c > d \" e' f"),
            "a &amp; b &lt; c &gt; d &quot; e&apos; f"
        );
    }

    #[test]
    fn encode_href_preserves_unreserved() {
        assert_eq!(encode_href("Documents/report.pdf"), "Documents/report.pdf");
        assert_eq!(encode_href("my file.txt"), "my%20file.txt");
        assert_eq!(encode_href("a&b"), "a%26b");
    }

    #[test]
    fn http_date_format() {
        let d = format_http_date("2026-12-18T00:00:00Z");
        assert!(d.contains("2026"), "{d}");
        assert!(d.ends_with("GMT"), "{d}");
    }

    #[test]
    fn multistatus_contains_required_elements() {
        let xml = multistatus_xml(&[DavResource {
            href: "/webdav/".into(),
            is_collection: true,
            display_name: "/".into(),
            content_length: None,
            last_modified: "Mon, 18 Dec 2026 00:00:00 GMT".into(),
            etag: "\"abc\"".into(),
            content_type: None,
        }]);
        assert!(xml.contains("<D:multistatus"));
        assert!(xml.contains("<D:collection/>"));
        assert!(xml.contains("<D:displayname>/</D:displayname>"));
        assert!(xml.contains("<D:status>HTTP/1.1 200 OK</D:status>"));
    }
}
