//! Sajian SPA statis + 404 JSON untuk rute /api yang tidak dikenal.

use axum::{
    http::{StatusCode, Uri},
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;
use std::path::PathBuf;
use tower_http::services::{ServeDir, ServeFile};

/// Fallback SPA: file yang cocok dilayani apa adanya; selain itu index.html
/// (routing di sisi klien). Direktori belum ada saat frontend belum dibuild —
/// hasilnya 404 yang wajar.
pub fn spa_service(static_dir: PathBuf) -> ServeDir<ServeFile> {
    let index = static_dir.join("index.html");
    ServeDir::new(static_dir).fallback(ServeFile::new(index))
}

/// Semua `/api/*` yang tidak cocok dengan rute terdaftar → 404 JSON,
/// bukan index.html (mirror perilaku Next.js).
pub async fn api_not_found(uri: Uri) -> Response {
    (
        StatusCode::NOT_FOUND,
        Json(json!({ "success": false, "error": format!("Not found: {}", uri.path()) })),
    )
        .into_response()
}
