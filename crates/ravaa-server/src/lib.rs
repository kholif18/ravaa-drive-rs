//! ravaa-drive — server cloud file ringan (Axum + SQLite).
//! Library crate: semua modul + rakitan router (`build_app`), dipakai binary
//! `ravaa-drive` (main.rs) dan integration test.

pub mod activity;
pub mod auth;
pub mod config;
pub mod db;
pub mod error;
pub mod files;
pub mod state;
pub mod util;
pub mod web;

use axum::{
    middleware,
    routing::{any, get, post},
    Router,
};
use config::CorsOrigins;
use state::AppState;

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
        .route("/api/auth/mobile-login", post(auth::routes::mobile_login));

    let api_protected = Router::new()
        .route("/api/auth/me", get(auth::routes::me))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            auth::require_auth,
        ));

    let max_body_size = state.config.max_body_size;
    let static_dir = state.config.static_dir.clone();
    let cors = cors_layer(&state.config.cors_origins);

    api_public
        .merge(api_protected)
        // /api sisa yang tidak dikenal → 404 JSON (bukan index.html).
        .route("/api/{*rest}", any(web::api_not_found))
        // Selain itu → SPA React (fallback index.html).
        .fallback_service(web::spa_service(static_dir))
        .layer(cors)
        .layer(tower_http::limit::RequestBodyLimitLayer::new(max_body_size))
        .layer(tower_http::trace::TraceLayer::new_for_http())
        .with_state(state)
}

fn cors_layer(origins: &CorsOrigins) -> tower_http::cors::CorsLayer {
    use tower_http::cors::{AllowOrigin, CorsLayer};
    match origins {
        CorsOrigins::Any => CorsLayer::permissive(),
        CorsOrigins::List(list) => {
            let allowed: Vec<axum::http::HeaderValue> =
                list.iter().filter_map(|o| o.parse().ok()).collect();
            let mut layer = CorsLayer::new()
                .allow_methods(tower_http::cors::Any)
                .allow_headers(tower_http::cors::Any)
                .allow_origin(AllowOrigin::list(allowed));
            if !list.is_empty() {
                layer = layer.allow_credentials(true);
            }
            layer
        }
    }
}
