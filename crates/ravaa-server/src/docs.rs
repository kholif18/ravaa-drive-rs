//! Spesifikasi OpenAPI 3.1 yang di-generate dari anotasi `#[utoipa::path]`
//! pada tiap handler.
//!
//! Dua endpoint disajikan:
//! - `GET /api/docs/openapi.json` — spesifikasi mentah (bisa dipakai untuk
//!   generate client SDK: TypeScript, Python, Go, dll).
//! - `GET /api/docs` — Swagger UI (dimuat dari CDN, tanpa dependensi build
//!   agar binary tetap kecil dan build tidak butuh jaringan).
//!
//! Route baru di `lib.rs` **wajib** didaftarkan di `paths(...)` pada [`ApiDoc`]
//! agar muncul di dokumentasi.

use axum::response::{Html, IntoResponse};
use utoipa::OpenApi;

// Common paths (non-calendar) for both backends
#[allow(unused_macros)] // dipakai saat daftar path docs lengkap
macro_rules! common_paths {
    () => {
        // ── auth ────────────────────────────────────────────────────────
        crate::auth::routes::health,
        crate::auth::routes::login,
        crate::auth::routes::logout,
        crate::auth::routes::me,
        crate::auth::routes::validate_token,
        crate::auth::routes::mobile_login,
        crate::user::tokens_list,
        crate::user::tokens_revoke,
        // ── system ──────────────────────────────────────────────────────
        crate::docs::openapi_json,
        crate::docs::docs_page,
        crate::cron_trash_get,
        crate::cron_trash_post,
        crate::user::plugins,
        // ── profile ─────────────────────────────────────────────────────
        crate::profile::get,
        crate::profile::patch,
        crate::profile::avatar_get,
        crate::profile::avatar_post,
        crate::profile::avatar_delete,
        // ── activity ────────────────────────────────────────────────────
        crate::activity::list,
        // ── groups ──────────────────────────────────────────────────────
        crate::groups::list,
        crate::groups::create,
        // ── notes ───────────────────────────────────────────────────────
        crate::notes::notebooks_get,
        crate::notes::notebooks_post,
        crate::notes::notebooks_patch,
        crate::notes::notebook_patch,
        crate::notes::notebook_delete,
        crate::notes::notes_get,
        crate::notes::notes_post,
        crate::notes::note_get,
        crate::notes::note_patch,
        crate::notes::note_delete,
        crate::notes::note_permanent,
        crate::notes::note_restore,
        // ── todos ───────────────────────────────────────────────────────
        crate::todos::lists_get,
        crate::todos::lists_create,
        crate::todos::list_patch,
        crate::todos::list_delete,
        crate::todos::todos_get,
        crate::todos::todos_create,
        crate::todos::todo_patch,
        crate::todos::todo_delete,
        // ── files ───────────────────────────────────────────────────────
        crate::files::routes::list::list,
        crate::files::routes::trash::list,
        crate::files::routes::trash::patch,
        crate::files::routes::trash::delete,
        crate::files::routes::stats::storage_stats,
        crate::files::routes::search::search,
        crate::files::routes::recent::recent,
        crate::files::routes::duplicates::duplicates,
        crate::files::routes::starred::starred,
        crate::files::routes::bulk::bulk_delete,
        crate::files::routes::bulk::bulk_move,
        crate::files::routes::bulk::bulk_share,
        crate::files::routes::bulk_download::bulk_download,
        crate::files::routes::copy::copy,
        crate::files::routes::item::get,
        crate::files::routes::item::patch,
        crate::files::routes::item::delete,
        crate::files::routes::comments::list,
        crate::files::routes::comments::create,
        crate::files::routes::comments::delete,
        crate::files::routes::tags::list,
        crate::files::routes::tags::create,
        crate::files::routes::tags::delete,
        crate::files::routes::versions::list,
        crate::files::routes::versions::restore,
        crate::files::routes::versions::delete_version,
        crate::files::routes::versions::download,
        crate::files::routes::chunk::get,
        crate::files::routes::chunk::post,
        crate::files::routes::folders::get,
        crate::files::routes::folders::patch,
        crate::files::routes::folders::delete,
        crate::files::routes::folders::create,
        crate::files::routes::folder_download::get,
        crate::files::routes::share::list,
        crate::files::routes::share::create,
        crate::files::routes::share::remove,
        crate::files::routes::share::bulk_remove,
        crate::files::routes::share::shared_list,
        crate::files::routes::share::update,
        // ── vault E2E ───────────────────────────────────────────────
        crate::vault::get_key_package,
        crate::vault::create_key_package,
        crate::vault::update_key_package,
        crate::vault::create_file,
        crate::vault::list_files,
        crate::vault::put_blob,
        crate::vault::get_blob,
        crate::vault::delete_file,
        crate::vault::get_public_key,
        crate::vault::create_share,
        crate::vault::list_shares,
        crate::vault::delete_share,
        crate::vault::shared_with_me,
        crate::files::routes::photos::list,
        crate::files::routes::create::create,
        crate::files::routes::upload::upload,
        crate::files::routes::upload_folder::post,
        crate::files::routes::bytes::download,
        crate::files::routes::bytes::raw,
        crate::files::routes::thumb::get,
        crate::files::routes::content::put,
        crate::files::routes::shared::resolve,
        crate::office::launch,
        // ── WOPI (Collabora) ────────────────────────────────────────────
        crate::wopi::check_file_info,
        crate::wopi::check_file_info_unsupported,
        crate::wopi::get_contents,
        crate::wopi::put_contents,
        // ── admin ───────────────────────────────────────────────────────
        crate::admin::users::list,
        crate::admin::users::create,
        crate::admin::users::get,
        crate::admin::users::patch,
        crate::admin::users::delete,
        crate::admin::settings::get,
        crate::admin::settings::patch,
        crate::admin::stats::get,
        crate::admin::tokens::list,
        crate::admin::tokens::create,
        crate::admin::tokens::revoke,
        crate::admin::storage::list,
        crate::admin::storage::create,
        crate::admin::storage::patch,
        crate::admin::storage::remove,
        crate::admin::storage::move_loc,
        crate::admin::plugins::list,
        crate::admin::plugins::patch,
    };
}

// SQLite-specific ApiDoc with calendar
#[cfg(not(feature = "postgres"))]
#[derive(OpenApi)]
#[openapi(
    info(
        title = "Ravaa-Drive API",
        version = "1.0.0",
        description = "API cloud file ringan ravaa-drive (Axum + SQLx).\n\n\
            Semua response memakai format `{ success, data | error }` kecuali \
            endpoint unduh/biner dan WebDAV (format HTTP/XML standar).\n\n\
            Autentikasi: cookie `ravaa_session` (JWT HS256) atau header \
            `Authorization: Bearer <token>`.",
        license(name = "MIT")
    ),
    tags(
        (name = "auth", description = "Autentikasi, sesi, dan token"),
        (name = "profile", description = "Profil pengguna dan avatar"),
        (name = "activity", description = "Riwayat aktivitas"),
        (name = "groups", description = "Grup berbagi"),
        (name = "notes", description = "Catatan dan notebook"),
        (name = "todos", description = "Daftar tugas dan item tugas"),
        (name = "calendar", description = "Kalender lokal, event, alarm, dan sinkronisasi provider"),
        (name = "files", description = "File, folder, upload, download, versi, sampah"),
        (name = "vault", description = "Vault E2E opt-in (key package + file terenkripsi client-side)"),
        (name = "share", description = "Bagikan file/folder via link dan grup"),
        (name = "admin", description = "Panel admin (khusus role admin)"),
        (name = "system", description = "Kesehatan sistem, cron, dan dokumentasi"),
    ),
    paths(
// ── auth ────────────────────────────────────────────────────────
        crate::auth::routes::health,
        crate::auth::routes::login,
        crate::auth::routes::logout,
        crate::auth::routes::me,
        crate::auth::routes::validate_token,
        crate::auth::routes::mobile_login,
        crate::user::tokens_list,
        crate::user::tokens_revoke,
        // ── system ──────────────────────────────────────────────────────
        crate::docs::openapi_json,
        crate::docs::docs_page,
        crate::cron_trash_get,
        crate::cron_trash_post,
        crate::user::plugins,
        // ── profile ─────────────────────────────────────────────────────
        crate::profile::get,
        crate::profile::patch,
        crate::profile::avatar_get,
        crate::profile::avatar_post,
        crate::profile::avatar_delete,
        // ── activity ────────────────────────────────────────────────────
        crate::activity::list,
        // ── groups ──────────────────────────────────────────────────────
        crate::groups::list,
        crate::groups::create,
        // ── notes ───────────────────────────────────────────────────────
        crate::notes::notebooks_get,
        crate::notes::notebooks_post,
        crate::notes::notebooks_patch,
        crate::notes::notebook_patch,
        crate::notes::notebook_delete,
        crate::notes::notes_get,
        crate::notes::notes_post,
        crate::notes::note_get,
        crate::notes::note_patch,
        crate::notes::note_delete,
        crate::notes::note_permanent,
        crate::notes::note_restore,
        // ── todos ───────────────────────────────────────────────────────
        crate::todos::lists_get,
        crate::todos::lists_create,
        crate::todos::list_patch,
        crate::todos::list_delete,
        crate::todos::todos_get,
        crate::todos::todos_create,
        crate::todos::todo_patch,
        crate::todos::todo_delete,
        // ── files ───────────────────────────────────────────────────────
        crate::files::routes::list::list,
        crate::files::routes::trash::list,
        crate::files::routes::trash::patch,
        crate::files::routes::trash::delete,
        crate::files::routes::stats::storage_stats,
        crate::files::routes::search::search,
        crate::files::routes::recent::recent,
        crate::files::routes::duplicates::duplicates,
        crate::files::routes::starred::starred,
        crate::files::routes::bulk::bulk_delete,
        crate::files::routes::bulk::bulk_move,
        crate::files::routes::bulk::bulk_share,
        crate::files::routes::bulk_download::bulk_download,
        crate::files::routes::copy::copy,
        crate::files::routes::item::get,
        crate::files::routes::item::patch,
        crate::files::routes::item::delete,
        crate::files::routes::comments::list,
        crate::files::routes::comments::create,
        crate::files::routes::comments::delete,
        crate::files::routes::tags::list,
        crate::files::routes::tags::create,
        crate::files::routes::tags::delete,
        crate::files::routes::versions::list,
        crate::files::routes::versions::restore,
        crate::files::routes::versions::delete_version,
        crate::files::routes::versions::download,
        crate::files::routes::chunk::get,
        crate::files::routes::chunk::post,
        crate::files::routes::folders::get,
        crate::files::routes::folders::patch,
        crate::files::routes::folders::delete,
        crate::files::routes::folders::create,
        crate::files::routes::folder_download::get,
        crate::files::routes::share::list,
        crate::files::routes::share::create,
        crate::files::routes::share::remove,
        crate::files::routes::share::bulk_remove,
        crate::files::routes::share::shared_list,
        crate::files::routes::share::update,
        // ── vault E2E ───────────────────────────────────────────────
        crate::vault::get_key_package,
        crate::vault::create_key_package,
        crate::vault::update_key_package,
        crate::vault::create_file,
        crate::vault::list_files,
        crate::vault::put_blob,
        crate::vault::get_blob,
        crate::vault::delete_file,
        crate::vault::get_public_key,
        crate::vault::create_share,
        crate::vault::list_shares,
        crate::vault::delete_share,
        crate::vault::shared_with_me,
        crate::files::routes::photos::list,
        crate::files::routes::create::create,
        crate::files::routes::upload::upload,
        crate::files::routes::upload_folder::post,
        crate::files::routes::bytes::download,
        crate::files::routes::bytes::raw,
        crate::files::routes::thumb::get,
        crate::files::routes::content::put,
        crate::files::routes::shared::resolve,
        crate::office::launch,
        // ── WOPI (Collabora) ────────────────────────────────────────────
        crate::wopi::check_file_info,
        crate::wopi::check_file_info_unsupported,
        crate::wopi::get_contents,
        crate::wopi::put_contents,
        // ── admin ───────────────────────────────────────────────────────
        crate::admin::users::list,
        crate::admin::users::create,
        crate::admin::users::get,
        crate::admin::users::patch,
        crate::admin::users::delete,
        crate::admin::settings::get,
        crate::admin::settings::patch,
        crate::admin::stats::get,
        crate::admin::tokens::list,
        crate::admin::tokens::create,
        crate::admin::tokens::revoke,
        crate::admin::storage::list,
        crate::admin::storage::create,
        crate::admin::storage::patch,
        crate::admin::storage::remove,
        crate::admin::storage::move_loc,
        crate::admin::plugins::list,
        crate::admin::plugins::patch,
        // ── calendar ────────────────────────────────────────────────────
        crate::calendar::calendars_get,
        crate::calendar::calendars_post,
        crate::calendar::calendars_patch,
        crate::calendar::calendars_delete,
        crate::contacts::contacts_get,
        crate::contacts::contacts_post,
        crate::contacts::contacts_patch,
        crate::contacts::contacts_delete,
        crate::calendar::events_get,
        crate::calendar::events_post,
        crate::calendar::events_patch,
        crate::calendar::events_delete,
        crate::google_calendar::google_status,
        crate::google_calendar::google_connect,
        crate::google_calendar::google_callback,
        crate::google_calendar::google_disconnect,
    ),
    modifiers(&SecurityAddon)
)]
pub struct ApiDoc;

// PostgreSQL-specific ApiDoc (without calendar paths)
#[cfg(feature = "postgres")]
#[derive(OpenApi)]
#[openapi(
    info(
        title = "Ravaa-Drive API",
        version = "1.0.0",
        description = "API cloud file ringan ravaa-drive (Axum + SQLx).\n\n\
            Semua response memakai format `{ success, data | error }` kecuali \
            endpoint unduh/biner dan WebDAV (format HTTP/XML standar).\n\n\
            Autentikasi: cookie `ravaa_session` (JWT HS256) atau header \
            `Authorization: Bearer <token>`.",
        license(name = "MIT")
    ),
    tags(
        (name = "auth", description = "Autentikasi, sesi, dan token"),
        (name = "profile", description = "Profil pengguna dan avatar"),
        (name = "activity", description = "Riwayat aktivitas"),
        (name = "groups", description = "Grup berbagi"),
        (name = "notes", description = "Catatan dan notebook"),
        (name = "todos", description = "Daftar tugas dan item tugas"),
        (name = "files", description = "File, folder, upload, download, versi, sampah"),
        (name = "vault", description = "Vault E2E opt-in (key package + file terenkripsi client-side)"),
        (name = "share", description = "Bagikan file/folder via link dan grup"),
        (name = "admin", description = "Panel admin (khusus role admin)"),
        (name = "system", description = "Kesehatan sistem, cron, dan dokumentasi"),
    ),
    paths(
// ── auth ────────────────────────────────────────────────────────
        crate::auth::routes::health,
        crate::auth::routes::login,
        crate::auth::routes::logout,
        crate::auth::routes::me,
        crate::auth::routes::validate_token,
        crate::auth::routes::mobile_login,
        crate::user::tokens_list,
        crate::user::tokens_revoke,
        // ── system ──────────────────────────────────────────────────────
        crate::docs::openapi_json,
        crate::docs::docs_page,
        crate::cron_trash_get,
        crate::cron_trash_post,
        crate::user::plugins,
        // ── profile ─────────────────────────────────────────────────────
        crate::profile::get,
        crate::profile::patch,
        crate::profile::avatar_get,
        crate::profile::avatar_post,
        crate::profile::avatar_delete,
        // ── activity ────────────────────────────────────────────────────
        crate::activity::list,
        // ── groups ──────────────────────────────────────────────────────
        crate::groups::list,
        crate::groups::create,
        // ── notes ───────────────────────────────────────────────────────
        crate::notes::notebooks_get,
        crate::notes::notebooks_post,
        crate::notes::notebooks_patch,
        crate::notes::notebook_patch,
        crate::notes::notebook_delete,
        crate::notes::notes_get,
        crate::notes::notes_post,
        crate::notes::note_get,
        crate::notes::note_patch,
        crate::notes::note_delete,
        crate::notes::note_permanent,
        crate::notes::note_restore,
        // ── todos ───────────────────────────────────────────────────────
        crate::todos::lists_get,
        crate::todos::lists_create,
        crate::todos::list_patch,
        crate::todos::list_delete,
        crate::todos::todos_get,
        crate::todos::todos_create,
        crate::todos::todo_patch,
        crate::todos::todo_delete,
        // ── files ───────────────────────────────────────────────────────
        crate::files::routes::list::list,
        crate::files::routes::trash::list,
        crate::files::routes::trash::patch,
        crate::files::routes::trash::delete,
        crate::files::routes::stats::storage_stats,
        crate::files::routes::search::search,
        crate::files::routes::recent::recent,
        crate::files::routes::duplicates::duplicates,
        crate::files::routes::starred::starred,
        crate::files::routes::bulk::bulk_delete,
        crate::files::routes::bulk::bulk_move,
        crate::files::routes::bulk::bulk_share,
        crate::files::routes::bulk_download::bulk_download,
        crate::files::routes::copy::copy,
        crate::files::routes::item::get,
        crate::files::routes::item::patch,
        crate::files::routes::item::delete,
        crate::files::routes::comments::list,
        crate::files::routes::comments::create,
        crate::files::routes::comments::delete,
        crate::files::routes::tags::list,
        crate::files::routes::tags::create,
        crate::files::routes::tags::delete,
        crate::files::routes::versions::list,
        crate::files::routes::versions::restore,
        crate::files::routes::versions::delete_version,
        crate::files::routes::versions::download,
        crate::files::routes::chunk::get,
        crate::files::routes::chunk::post,
        crate::files::routes::folders::get,
        crate::files::routes::folders::patch,
        crate::files::routes::folders::delete,
        crate::files::routes::folders::create,
        crate::files::routes::folder_download::get,
        crate::files::routes::share::list,
        crate::files::routes::share::create,
        crate::files::routes::share::remove,
        crate::files::routes::share::bulk_remove,
        crate::files::routes::share::shared_list,
        crate::files::routes::share::update,
        // ── vault E2E ───────────────────────────────────────────────
        crate::vault::get_key_package,
        crate::vault::create_key_package,
        crate::vault::update_key_package,
        crate::vault::create_file,
        crate::vault::list_files,
        crate::vault::put_blob,
        crate::vault::get_blob,
        crate::vault::delete_file,
        crate::vault::get_public_key,
        crate::vault::create_share,
        crate::vault::list_shares,
        crate::vault::delete_share,
        crate::vault::shared_with_me,
        crate::files::routes::photos::list,
        crate::files::routes::create::create,
        crate::files::routes::upload::upload,
        crate::files::routes::upload_folder::post,
        crate::files::routes::bytes::download,
        crate::files::routes::bytes::raw,
        crate::files::routes::thumb::get,
        crate::files::routes::content::put,
        crate::files::routes::shared::resolve,
        crate::office::launch,
        // ── WOPI (Collabora) ────────────────────────────────────────────
        crate::wopi::check_file_info,
        crate::wopi::check_file_info_unsupported,
        crate::wopi::get_contents,
        crate::wopi::put_contents,
        // ── admin ───────────────────────────────────────────────────────
        crate::admin::users::list,
        crate::admin::users::create,
        crate::admin::users::get,
        crate::admin::users::patch,
        crate::admin::users::delete,
        crate::admin::settings::get,
        crate::admin::settings::patch,
        crate::admin::stats::get,
        crate::admin::tokens::list,
        crate::admin::tokens::create,
        crate::admin::tokens::revoke,
        crate::admin::storage::list,
        crate::admin::storage::create,
        crate::admin::storage::patch,
        crate::admin::storage::remove,
        crate::admin::storage::move_loc,
        crate::admin::plugins::list,
        crate::admin::plugins::patch,
    ),
    modifiers(&SecurityAddon)
)]
pub struct ApiDoc;

/// Deklarasi skema keamanan (Bearer JWT + cookie) supaya muncul tombol
/// "Authorize" di Swagger UI.
struct SecurityAddon;

impl utoipa::Modify for SecurityAddon {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        use utoipa::openapi::security::{HttpAuthScheme, HttpBuilder, SecurityScheme};
        if let Some(components) = openapi.components.as_mut() {
            components.add_security_scheme(
                "ravaa_session",
                SecurityScheme::Http(
                    HttpBuilder::new()
                        .scheme(HttpAuthScheme::Bearer)
                        .bearer_format("JWT")
                        .description(Some(
                            "JWT dari `POST /api/auth/login` \
                             (juga dikirim sebagai cookie `ravaa_session`)",
                        ))
                        .build(),
                ),
            );
        }
    }
}

/// Endpoint OpenAPI JSON mentah.
#[utoipa::path(
    get,
    path = "/api/docs/openapi.json",
    tag = "system",
    responses((status = 200, description = "Spesifikasi OpenAPI 3.1", body = String))
)]
pub async fn openapi_json() -> impl IntoResponse {
    #[cfg(not(feature = "postgres"))]
    {
        axum::Json(ApiDoc::openapi())
    }
    #[cfg(feature = "postgres")]
    {
        axum::Json(ApiDoc::openapi())
    }
}

/// Halaman Swagger UI (CDN) — tanpa dependensi build tambahan.
#[utoipa::path(
    get,
    path = "/api/docs",
    tag = "system",
    responses((status = 200, description = "Halaman Swagger UI", body = String))
)]
pub async fn docs_page() -> impl IntoResponse {
    Html(SWAGGER_HTML)
}

/// Spesifikasi OpenAPI sebagai JSON string.
pub fn spec_json() -> String {
    #[cfg(not(feature = "postgres"))]
    {
        ApiDoc::openapi()
            .to_pretty_json()
            .unwrap_or_else(|_| ApiDoc::openapi().to_json().unwrap_or_default())
    }
    #[cfg(feature = "postgres")]
    {
        ApiDoc::openapi()
            .to_pretty_json()
            .unwrap_or_else(|_| ApiDoc::openapi().to_json().unwrap_or_default())
    }
}

/// Halaman Swagger UI (CDN) — tanpa dependensi build tambahan.
pub const SWAGGER_HTML: &str = r#"<!DOCTYPE html>
<html lang="id">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Ravaa-Drive — API Docs</title>
<link rel="stylesheet" href="https://unpkg.com/swagger-ui-dist@5/swagger-ui.css">
<style>
  body { margin: 0; background: #fafafa; }
  #topbar { background:#1b1b1f; color:#fff; padding:10px 16px;
            font:600 14px/1.4 system-ui,sans-serif; }
  #topbar a { color:#8ab4f8; text-decoration:none; margin-left:14px; font-weight:500; }
  #swagger-ui { max-width: 1100px; margin: 0 auto; }
</style>
</head>
<body>
<div id="topbar">Ravaa-Drive API <a href="/api/docs/openapi.json">Download spec</a></div>
<div id="swagger-ui"></div>
<script src="https://unpkg.com/swagger-ui-dist@5/swagger-ui-bundle.js"></script>
<script src="https://unpkg.com/swagger-ui-dist@5/swagger-ui-standalone-preset.js"></script>
<script>
  window.onload = () => {
    SwaggerUIBundle({
      url: '/api/docs/openapi.json',
      dom_id: '#swagger-ui',
      deepLinking: true,
      presets: [SwaggerUIBundle.presets.apis, SwaggerUIStandalonePreset],
      layout: "StandaloneLayout",
      tryItOutEnabled: true,
    });
  };
</script>
</body>
</html>"#;
