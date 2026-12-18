//! Modul WebDAV — implementasi RFC 4918 untuk integrasi OS file manager.
//!
//! Endpoint: `/webdav/` dan `/webdav/{*path}`
//! Auth: HTTP Basic Auth (email:password) atau Bearer token.
//! Metode: OPTIONS, PROPFIND, GET, HEAD, PUT, DELETE, MKCOL, MOVE, COPY,
//! LOCK, UNLOCK.

pub mod auth;
pub mod path;
pub mod routes;
pub mod xml;
