//! Modul CardDAV — implementasi RFC 6352 (addressbook) di atas fondasi
//! WebDAV (auth + path + XML), melengkapi [`crate::caldav`].
//!
//! Endpoint:
//! - `/.well-known/carddav` → 301 `/carddav/` (discovery RFC 6764)
//! - `OPTIONS|PROPFIND|REPORT|GET|HEAD|PUT|DELETE /carddav/…`
//!
//! Struktur resource (satu buku alamat virtual per user — tabel
//! `AddressBook` ditambahkan bila fitur multi-buku diminta):
//! - `/carddav/` — root, menunjuk `current-user-principal`
//! - `/carddav/principals/{userId}/` — principal user
//! - `/carddav/users/{userId}/` — addressbook-home
//! - `/carddav/users/{userId}/contacts/` — koleksi buku alamat
//! - `/carddav/users/{userId}/contacts/{contactId}.vcf` — satu kartu
//!
//! Data: tabel `Contact` (kolom terurai + `vcard` utuh). Auth: reuse
//! `webdav::auth` (HTTP Basic email:password / Bearer token).

pub mod routes;
pub mod vcard;
