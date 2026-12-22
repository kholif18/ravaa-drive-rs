//! ravaa-drive — server cloud file ringan (Axum + SQLite).
//! Library crate: semua modul + rakitan router (`build_app`), dipakai binary
//! `ravaa-drive` (main.rs) dan integration test.

pub mod activity;
pub mod admin;
pub mod auth;
pub mod backup;
pub mod caldav;
pub mod calendar;
#[cfg(feature = "postgres")]
pub mod calendar_postgres;
pub mod carddav;
pub mod config;
pub mod contacts;
pub mod db;
pub mod docs;
pub mod error;
pub mod files;
pub mod google_calendar;
pub mod groups;
pub mod js;
pub mod migrate;
pub mod notes;
pub mod office;
pub mod plugin;
pub mod profile;
pub mod state;
#[doc(hidden)]
pub mod test_support;
pub mod todos;
pub mod user;
pub mod util;
pub mod vault;
pub mod web;
pub mod webdav;
pub mod wopi;

use auth::AuthUser;
use axum::{
    extract::State,
    http::HeaderMap,
    middleware,
    routing::{any, delete, get, patch, post},
    Extension, Json, Router,
};
use config::CorsOrigins;
use error::ApiResult;
use serde_json::Value;
use state::AppState;

/// Handler untuk `/api/cron/trash` — versi GET.
#[utoipa::path(
    get,
    path = "/api/cron/trash",
    tag = "system",
    security(("ravaa_session" = [])),
    responses(
        (status = 200, description = "Purge sampah dijalankan", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
        (status = 403, description = "Secret cron salah", body = Value)
    )
)]
async fn cron_trash_get(
    State(state): State<AppState>,
    headers: HeaderMap,
    user: Option<Extension<AuthUser>>,
) -> ApiResult<Json<Value>> {
    files::routes::cron::handle(State(state), headers, user).await
}

/// Handler untuk `/api/cron/trash` — versi POST.
#[utoipa::path(
    post,
    path = "/api/cron/trash",
    tag = "system",
    security(("ravaa_session" = [])),
    responses(
        (status = 200, description = "Purge sampah dijalankan", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
        (status = 403, description = "Secret cron salah", body = Value)
    )
)]
async fn cron_trash_post(
    State(state): State<AppState>,
    headers: HeaderMap,
    user: Option<Extension<AuthUser>>,
) -> ApiResult<Json<Value>> {
    files::routes::cron::handle(State(state), headers, user).await
}

/// Rakitan router lengkap:
/// - `/api/*` publik (health, login, logout) — mirror `publicPaths` middleware.ts
/// - `/api/*` terproteksi (guard cookie/Bearer/`ravaa_`)
/// - `/api/*` tak dikenal → 404 JSON
/// - selainnya → SPA React (fallback index.html)
pub fn build_app(state: AppState) -> Router {
    let api_public = Router::new()
        .route("/api/health", get(auth::routes::health))
        .route("/api/auth/login", post(auth::routes::login))
        .route("/api/auth/logout", post(auth::routes::logout))
        .route("/api/auth/token", post(auth::routes::validate_token))
        .route("/api/auth/mobile-login", post(auth::routes::mobile_login))
        // Resolve share link publik — mirror publicPaths `/api/shared`.
        .route("/api/shared/{token}", get(files::routes::shared::resolve))
        // Launcher office (sesi ATAU `?token=` share — guard di handler,
        // mirror halaman `/office` yang ada di publicPaths middleware).
        .route("/api/office/{fileId}", get(office::launch))
        // Cron trash purge — publik dengan guard `x-cron-secret` atau admin
        // (mirror `app/api/cron/trash/route.ts` lama).
        .route("/api/cron/trash", get(cron_trash_get).post(cron_trash_post))
        // Dokumentasi API — publik (tidak butuh sesi).
        .route("/api/docs", get(docs::docs_page))
        .route("/api/docs/openapi.json", get(docs::openapi_json))
        .route(
            "/api/calendar/google/callback",
            get(google_calendar::google_callback),
        )
        // WOPI host — dipanggil Collabora server-to-server dengan
        // `?access_token=`; mirror publicPaths `/api/wopi`.
        .route(
            "/api/wopi/files/{fileId}",
            get(wopi::check_file_info).post(wopi::check_file_info_unsupported),
        )
        .route(
            "/api/wopi/files/{fileId}/contents",
            get(wopi::get_contents).post(wopi::put_contents),
        );

    let api_protected = Router::new()
        .route("/api/auth/me", get(auth::routes::me))
        .route("/api/user/plugins", get(user::plugins))
        .route(
            "/api/user/tokens",
            get(user::tokens_list).delete(user::tokens_revoke),
        )
        .route("/api/profile", get(profile::get).patch(profile::patch))
        .route(
            "/api/calendar/google/status",
            get(google_calendar::google_status),
        )
        .route(
            "/api/calendar/google/connect",
            get(google_calendar::google_connect),
        )
        .route(
            "/api/calendar/google",
            delete(google_calendar::google_disconnect),
        )
        .route(
            "/api/calendar/google/sync",
            post(google_calendar::google_sync),
        )
        .route(
            "/api/profile/avatar",
            get(profile::avatar_get)
                .post(profile::avatar_post)
                .delete(profile::avatar_delete),
        )
        .route("/api/activity", get(activity::list))
        // Grup share (GET list milik user, POST buat — pembuat jadi admin).
        .route("/api/groups", get(groups::list).post(groups::create))
        // Notes & notebooks (gate plugin di dalam handler, mirror lama).
        .route(
            "/api/notebooks",
            get(notes::notebooks_get)
                .post(notes::notebooks_post)
                .patch(notes::notebooks_patch),
        )
        .route(
            "/api/notebooks/{id}",
            patch(notes::notebook_patch).delete(notes::notebook_delete),
        )
        .route("/api/notes", get(notes::notes_get).post(notes::notes_post))
        .route(
            "/api/notes/{id}",
            get(notes::note_get)
                .patch(notes::note_patch)
                .delete(notes::note_delete),
        )
        .route("/api/notes/{id}/permanent", delete(notes::note_permanent))
        .route("/api/notes/{id}/restore", post(notes::note_restore))
        // Todos & todo-lists.
        .route(
            "/api/todo-lists",
            get(todos::lists_get).post(todos::lists_create),
        )
        .route(
            "/api/todo-lists/{id}",
            patch(todos::list_patch).delete(todos::list_delete),
        )
        .route(
            "/api/todos",
            get(todos::todos_get).post(todos::todos_create),
        )
        .route(
            "/api/todos/{id}",
            patch(todos::todo_patch).delete(todos::todo_delete),
        );

    #[cfg(not(feature = "postgres"))]
    let api_protected = api_protected
        .route(
            "/api/calendars",
            get(calendar::calendars_get).post(calendar::calendars_post),
        )
        .route(
            "/api/calendars/{id}",
            patch(calendar::calendars_patch).delete(calendar::calendars_delete),
        )
        .route(
            "/api/calendar-events",
            get(calendar::events_get).post(calendar::events_post),
        )
        .route(
            "/api/calendar-events/{id}",
            patch(calendar::events_patch).delete(calendar::events_delete),
        )
        .route(
            "/api/contacts",
            get(contacts::contacts_get).post(contacts::contacts_post),
        )
        .route(
            "/api/contacts/{id}",
            patch(contacts::contacts_patch).delete(contacts::contacts_delete),
        );

    #[cfg(feature = "postgres")]
    let api_protected = api_protected
        .route(
            "/api/calendars",
            get(calendar_postgres::calendars_get).post(calendar_postgres::calendars_post),
        )
        .route(
            "/api/calendars/{id}",
            patch(calendar_postgres::calendars_patch).delete(calendar_postgres::calendars_delete),
        )
        .route(
            "/api/calendar-events",
            get(calendar_postgres::events_get).post(calendar_postgres::events_post),
        )
        .route(
            "/api/calendar-events/{id}",
            patch(calendar_postgres::events_patch).delete(calendar_postgres::events_delete),
        )
        .route(
            "/api/contacts",
            get(contacts::contacts_get).post(contacts::contacts_post),
        )
        .route(
            "/api/contacts/{id}",
            patch(contacts::contacts_patch).delete(contacts::contacts_delete),
        );

    // /api/files & /api/folders yang butuh sesi (guard) — mirror rute lama
    // yang memakai getServerAuth() atau diblokir middleware.
    let files_guarded = Router::new()
        .route("/api/files", get(files::routes::list::list))
        .route(
            "/api/files/trash",
            get(files::routes::trash::list)
                .patch(files::routes::trash::patch)
                .delete(files::routes::trash::delete),
        )
        .route(
            "/api/files/storage-stats",
            get(files::routes::stats::storage_stats),
        )
        .route("/api/search", get(files::routes::search::search))
        .route("/api/files/recent", get(files::routes::recent::recent))
        .route(
            "/api/files/duplicates",
            get(files::routes::duplicates::duplicates),
        )
        .route("/api/files/starred", get(files::routes::starred::starred))
        // Bulk ops + copy (sesi saja, mirror route lama).
        .route(
            "/api/files/bulk-delete",
            post(files::routes::bulk::bulk_delete),
        )
        .route("/api/files/bulk-move", post(files::routes::bulk::bulk_move))
        .route(
            "/api/files/bulk-share",
            post(files::routes::bulk::bulk_share),
        )
        .route(
            "/api/files/bulk-download",
            post(files::routes::bulk_download::bulk_download),
        )
        .route("/api/files/copy", post(files::routes::copy::copy))
        .route(
            "/api/files/{fileId}",
            get(files::routes::item::get)
                .patch(files::routes::item::patch)
                .delete(files::routes::item::delete),
        )
        // Komentar + tag file (pemilik saja, ikut route lama).
        .route(
            "/api/files/{fileId}/comments",
            get(files::routes::comments::list).post(files::routes::comments::create),
        )
        .route(
            "/api/files/{fileId}/comments/{commentId}",
            delete(files::routes::comments::delete),
        )
        .route(
            "/api/files/{fileId}/tags",
            get(files::routes::tags::list)
                .post(files::routes::tags::create)
                .delete(files::routes::tags::delete),
        )
        // Versi file (restore juga di path `/restore` — deviasi sadar,
        // lihat doc modul versions).
        .route(
            "/api/files/{fileId}/versions",
            get(files::routes::versions::list),
        )
        .route(
            "/api/files/{fileId}/versions/{versionId}",
            post(files::routes::versions::restore).delete(files::routes::versions::delete_version),
        )
        .route(
            "/api/files/{fileId}/versions/{versionId}/restore",
            post(files::routes::versions::restore),
        )
        .route(
            "/api/files/{fileId}/versions/{versionId}/download",
            get(files::routes::versions::download),
        )
        .route(
            "/api/files/chunk",
            get(files::routes::chunk::get).post(files::routes::chunk::post),
        )
        .route(
            "/api/folders/{folderId}",
            get(files::routes::folders::get)
                .patch(files::routes::folders::patch)
                .delete(files::routes::folders::delete),
        )
        // Unduh seluruh subpohon folder sebagai ZIP (sesi saja).
        .route(
            "/api/folders/{folderId}/download",
            get(files::routes::folder_download::get),
        )
        .route(
            "/api/share",
            get(files::routes::share::list).post(files::routes::share::create),
        )
        .route(
            "/api/share/{shareId}",
            delete(files::routes::share::remove).patch(files::routes::share::update),
        )
        .route(
            "/api/share/bulk-remove",
            post(files::routes::share::bulk_remove),
        )
        .route("/api/files/shared", get(files::routes::share::shared_list))
        // Vault E2E opt-in (pribadi): key-package + metadata + blob ciphertext.
        .route(
            "/api/vault/key-package",
            get(vault::get_key_package)
                .post(vault::create_key_package)
                .patch(vault::update_key_package),
        )
        .route(
            "/api/vault/files",
            get(vault::list_files).post(vault::create_file),
        )
        .route("/api/vault/files/{id}", delete(vault::delete_file))
        .route(
            "/api/vault/files/{id}/blob",
            get(vault::get_blob).put(vault::put_blob),
        )
        .route("/api/vault/public-key", get(vault::get_public_key))
        .route("/api/vault/shared-with-me", get(vault::shared_with_me))
        .route("/api/vault/files/{id}/share", post(vault::create_share))
        .route("/api/vault/files/{id}/shares", get(vault::list_shares))
        .route(
            "/api/vault/files/{id}/shares/{shareId}",
            delete(vault::delete_share),
        )
        // Photos — sesi saja (getServerAuth → 401; gate plugin di handler).
        .route("/api/files/photos", get(files::routes::photos::list))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            auth::require_auth,
        ));

    // Rute bersyarat: token share `?token=` ATAU sesi — guard diterapkan
    // di dalam handler (mirror `?token=` bypass pada middleware lama;
    // download/raw juga menerima sesi tanpa token).
    let files_conditional = Router::new()
        .route("/api/files/create", post(files::routes::create::create))
        .route("/api/files/upload", post(files::routes::upload::upload))
        // Upload batch folder drag — sesi ATAU `?token=` share edit
        // (guard di dalam handler, mirror route lama).
        .route(
            "/api/files/upload-folder",
            post(files::routes::upload_folder::post),
        )
        .route(
            "/api/files/{fileId}/download",
            get(files::routes::bytes::download),
        )
        .route("/api/files/{fileId}/raw", get(files::routes::bytes::raw))
        // Thumbnail (gambar + poster video) — sesi ATAU `?token=` share
        // (guard di dalam handler, mirror route lama).
        .route("/api/files/{fileId}/thumb", get(files::routes::thumb::get))
        // Simpan teks — sesi ATAU `?token=` share edit (guard di handler).
        .route(
            "/api/files/{fileId}/content",
            axum::routing::put(files::routes::content::put),
        )
        .route("/api/folders", post(files::routes::folders::create));

    // Admin — sesi saja; gate role (403/401 sesuai route lama) di handler.
    let admin_guarded = Router::new()
        .route(
            "/api/admin/users",
            get(admin::users::list).post(admin::users::create),
        )
        .route(
            "/api/admin/users/{userId}",
            get(admin::users::get)
                .patch(admin::users::patch)
                .delete(admin::users::delete),
        )
        .route(
            "/api/admin/settings",
            get(admin::settings::get).patch(admin::settings::patch),
        )
        .route("/api/admin/stats", get(admin::stats::get))
        .route(
            "/api/admin/tokens",
            get(admin::tokens::list).post(admin::tokens::create),
        )
        .route("/api/admin/tokens/{id}", delete(admin::tokens::revoke))
        .route(
            "/api/admin/storage-locations",
            get(admin::storage::list)
                .post(admin::storage::create)
                .patch(admin::storage::patch)
                .delete(admin::storage::remove),
        )
        .route(
            "/api/admin/storage-locations/move",
            post(admin::storage::move_loc),
        )
        .route(
            "/api/admin/plugins",
            get(admin::plugins::list).patch(admin::plugins::patch),
        )
        .layer(middleware::from_fn_with_state(
            state.clone(),
            auth::require_auth,
        ));

    // WebDAV — endpoint standar untuk integrasi OS file manager
    // (Finder, Explorer, rclone, Cyberduck, dll). Tidak butuh middleware
    // sesi — auth dilakukan di dalam handler via Basic/Bearer.
    // `.options()` wajib di-chain setelah `any()` agar override
    // built-in OPTIONS handler Axum (yang tidak mengirim header DAV).
    let webdav = Router::new()
        .route(
            "/webdav",
            any(webdav::routes::dispatch_root).options(webdav::routes::handle_options),
        )
        // Trailing slash: klien WebDAV (rclone, Finder, dsb.) selalu mengakses
        // `/webdav/` — tanpa route ini path jatuh ke fallback SPA dan PROPFIND
        // dibalas 405 (Allow: GET, HEAD). Matchit memperlakukan `/webdav` dan
        // `/webdav/` sebagai path berbeda.
        .route(
            "/webdav/",
            any(webdav::routes::dispatch_root).options(webdav::routes::handle_options),
        )
        .route(
            "/webdav/{*path}",
            any(webdav::routes::dispatch).options(webdav::routes::handle_options),
        );

    // CalDAV — sinkronisasi kalender (RFC 4791) untuk klien Thunderbird,
    // GNOME Calendar, DAVx5, Apple Calendar, Outlook. Berbagi auth Basic/
    // Bearer dan pola dispatch dengan WebDAV; tanpa CORS layer agar header
    // DAV di respons OPTIONS tidak ditimpa.
    let caldav = Router::new()
        // Discovery RFC 6764: klien menembak well-known dulu.
        .route(
            "/.well-known/caldav",
            any(caldav::routes::well_known).options(caldav::routes::handle_options),
        )
        .route(
            "/caldav",
            any(caldav::routes::dispatch_root).options(caldav::routes::handle_options),
        )
        .route(
            "/caldav/",
            any(caldav::routes::dispatch_root).options(caldav::routes::handle_options),
        )
        .route(
            "/caldav/{*path}",
            any(caldav::routes::dispatch).options(caldav::routes::handle_options),
        );

    // CardDAV — sinkronisasi buku alamat (RFC 6352) untuk Thunderbird,
    // GNOME Contacts, DAVx5, Apple Contacts. Satu buku virtual `contacts`
    // per user di tabel `Contact`; berbagi auth & pola dengan CalDAV.
    let carddav = Router::new()
        // Discovery RFC 6764: klien menembak well-known dulu.
        .route(
            "/.well-known/carddav",
            any(carddav::routes::well_known).options(carddav::routes::handle_options),
        )
        .route(
            "/carddav",
            any(carddav::routes::dispatch_root).options(carddav::routes::handle_options),
        )
        .route(
            "/carddav/",
            any(carddav::routes::dispatch_root).options(carddav::routes::handle_options),
        )
        .route(
            "/carddav/{*path}",
            any(carddav::routes::dispatch).options(carddav::routes::handle_options),
        );

    let max_body_size = state.config.max_body_size;
    let static_dir = state.config.static_dir.clone();
    let cors = cors_layer(&state.config.cors_origins);

    // Combine all protected routes and apply auth middleware once
    let protected_routes = api_protected
        .merge(files_guarded)
        .merge(admin_guarded)
        .layer(middleware::from_fn_with_state(
            state.clone(),
            auth::require_auth,
        ));

    // CORS hanya untuk route non-WebDAV — WebDAV butuh header DAV
    // di response OPTIONS yang tidak boleh ditimpa CORS layer.
    let non_webdav = api_public
        .merge(protected_routes)
        .merge(files_conditional)
        // /api sisa yang tidak dikenal → 404 JSON (bukan index.html).
        .route("/api/{*rest}", any(web::api_not_found))
        .layer(cors);

    non_webdav
        .merge(webdav)
        .merge(caldav)
        .merge(carddav)
        // Selain itu → SPA React (fallback index.html).
        .fallback_service(web::spa_service(static_dir))
        .layer(tower_http::limit::RequestBodyLimitLayer::new(max_body_size))
        // Axum membatasi body extractor (Multipart/Bytes/Json) ke 2 MB via
        // `with_limited_body` — terpisah dari RequestBodyLimitLayer di atas.
        // Tanpa ini upload > 2 MB gagal "Error parsing multipart/form-data
        // request" (l Next.js `proxyClientMaxBodySize: 10gb` tak berbatas).
        .layer(axum::extract::DefaultBodyLimit::max(max_body_size))
        .layer(tower_http::trace::TraceLayer::new_for_http())
        .with_state(state)
}

fn cors_layer(origins: &CorsOrigins) -> tower_http::cors::CorsLayer {
    use axum::http::HeaderName;
    use tower_http::cors::{AllowHeaders, AllowMethods, AllowOrigin, CorsLayer};
    match origins {
        CorsOrigins::Any => CorsLayer::permissive(),
        CorsOrigins::List(list) => {
            let allowed: Vec<axum::http::HeaderValue> =
                list.iter().filter_map(|o| o.parse().ok()).collect();
            // PERBAIKI (panic production): `allow_credentials(true)` tak boleh
            // digabung `allow_headers/allow_methods(Any)` — tower-http
            // assert-panic saat layer dipasang. Daftarkan eksplisit semua
            // verb/header yang dipakai SPA & klien API.
            let mut layer = CorsLayer::new()
                .allow_methods(AllowMethods::list([
                    axum::http::Method::GET,
                    axum::http::Method::POST,
                    axum::http::Method::PUT,
                    axum::http::Method::PATCH,
                    axum::http::Method::DELETE,
                    axum::http::Method::HEAD,
                    axum::http::Method::OPTIONS,
                ]))
                .allow_headers(AllowHeaders::list([
                    HeaderName::from_static("accept"),
                    HeaderName::from_static("authorization"),
                    HeaderName::from_static("content-type"),
                    HeaderName::from_static("if-none-match"),
                    HeaderName::from_static("range"),
                    HeaderName::from_static("x-cron-secret"),
                ]))
                .expose_headers([
                    HeaderName::from_static("accept-ranges"),
                    HeaderName::from_static("content-disposition"),
                    HeaderName::from_static("content-length"),
                    HeaderName::from_static("content-range"),
                    HeaderName::from_static("etag"),
                ])
                .allow_origin(AllowOrigin::list(allowed));
            if !list.is_empty() {
                layer = layer.allow_credentials(true);
            }
            layer
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::{header, Request, StatusCode};
    use tower::ServiceExt;

    /// Regresi panic production: CORS List + credentials harus bisa
    /// dipasang dan menjawab preflight (sebelumnya panic di
    /// `ensure_usable_cors_rules` tower-http saat start).
    #[tokio::test]
    async fn cors_list_with_credentials_does_not_panic() {
        let app = Router::new()
            .route("/", axum::routing::get(|| async { "ok" }))
            .layer(cors_layer(&CorsOrigins::List(vec![
                "http://192.168.10.21:2713".to_string(),
            ])));
        let res = app
            .oneshot(
                Request::builder()
                    .method("OPTIONS")
                    .uri("/")
                    .header(header::ORIGIN, "http://192.168.10.21:2713")
                    .header(header::ACCESS_CONTROL_REQUEST_METHOD, "POST")
                    .header(
                        header::ACCESS_CONTROL_REQUEST_HEADERS,
                        "content-type, authorization",
                    )
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(
            res.headers().get(header::ACCESS_CONTROL_ALLOW_ORIGIN),
            Some(&"http://192.168.10.21:2713".parse().unwrap())
        );
        assert_eq!(
            res.headers().get(header::ACCESS_CONTROL_ALLOW_CREDENTIALS),
            Some(&"true".parse().unwrap())
        );
    }
}
