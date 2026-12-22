//! `GET /api/office/{fileId}` — launcher editor office (mirror halaman
//! server `app/office/[fileId]/page.tsx` lama).
//!
//! Halaman lama adalah server component: validasi sesi/token → gate
//! plugin → cek file & izin → ambil dokumen discovery Collabora →
//! tanda-tangan WOPI token → `redirect()` ke URL editor. Di SPA semua
//! langkah itu terjadi di sini, lalu FE menavigasi ke `data.url` (atau
//! menampilkan layar error / redirect sesuai `code`).

use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use serde::Deserialize;
use serde_json::json;
use sqlx::Row;
use std::time::Duration;

use crate::auth;
use crate::error::{ApiError, ApiResult};
use crate::plugin;
use crate::state::AppState;
use crate::wopi;

#[derive(Debug, Deserialize)]
pub struct OfficeQuery {
    /// Token share publik (`?token=`) — tamu tanpa sesi.
    pub token: Option<String>,
}

#[utoipa::path(
    get,
    path = "/api/office/{fileId}",
    tag = "files",
    summary = "Launch editor office (Collabora)",
    params(("fileId" = String, Path, description = "ID file")),
    responses(
        (status = 200, description = "Data pembukaan editor", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value),
        (status = 403, description = "Tidak punya akses", body = Value),
        (status = 404, description = "File tidak ditemukan", body = Value)
    )
)]
pub async fn launch(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(file_id): Path<String>,
    Query(q): Query<OfficeQuery>,
) -> ApiResult<Json<serde_json::Value>> {
    let user = auth::user_from_headers(&state, &headers).await;
    let share_token = q.token.as_deref().filter(|t| !t.is_empty());

    // Tanpa sesi DAN tanpa token share → tujuan login (FE menangani
    // redirect dengan `from` ala `redirect(/login?from=...)` lama).
    if user.is_none() && share_token.is_none() {
        return Err(ApiError::coded(
            StatusCode::UNAUTHORIZED,
            "Unauthorized",
            "unauthenticated",
        ));
    }

    // Gate plugin: user wajib punya plugin office aktif; admin lolos.
    if let Some(u) = &user {
        if u.role != "admin"
            && !plugin::has_plugin(&state, u, "office")
                .await
                .map_err(ApiError::Sqlx)?
        {
            return Err(ApiError::coded(
                StatusCode::FORBIDDEN,
                "Plugin office not enabled for this user",
                "plugin",
            ));
        }
    }

    let row = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT * FROM \"File\" WHERE \"id\" = $1"
    } else {
        "SELECT * FROM File WHERE id = ?"
    })
    .bind(&file_id)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "office: file lookup");
        ApiError::internal("Kesalahan server")
    })?;
    let Some(row) = row else {
        return Err(ApiError::coded(
            StatusCode::NOT_FOUND,
            "File not found",
            "not_found",
        ));
    };
    if row.get::<bool, _>("isTrashed") {
        return Err(ApiError::coded(
            StatusCode::NOT_FOUND,
            "File not found",
            "not_found",
        ));
    }

    // Hanya format office yang bisa diedit; lain → ke preview (redirect
    // lama `user ? /preview/{id} : /login`).
    let name: String = row.get("name");
    if !wopi::is_office_file(&name) {
        return Err(ApiError::coded(
            StatusCode::NOT_FOUND,
            "Not an office file",
            "not_office",
        ));
    }

    let perm = wopi::resolve_wopi_permission(
        &state,
        &file_id,
        user.as_ref().map(|u| u.id.as_str()),
        share_token,
    )
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "office: permission");
        ApiError::internal("Kesalahan server")
    })?;
    if !perm.can_view {
        return Err(ApiError::coded(
            StatusCode::FORBIDDEN,
            "Access denied",
            "denied",
        ));
    }

    let collabora_url = wopi::get_collabora_url_for_request(&headers);
    if collabora_url.is_empty() {
        return Err(ApiError::coded(
            StatusCode::NOT_IMPLEMENTED,
            "Office editor belum dikonfigurasi",
            "not_configured",
        ));
    }

    // Dokumen discovery — `urlsrc` template berganti tiap rilis CODE, jadi
    // diambil saat runtime (fetch server-side ala `fetch()` Next lama;
    // browser tak perlu tahu CORS-nya). Fetch memakai URL internal bila
    // diset (COLLABORA_INTERNAL_URL, mis. http://collabora:9980 antar
    // container) — URL browser publik (tunnel) tak selalu terjangkau
    // dari LAN sendiri (hairpin NAT), sedangkan URL hasil akhir tetap
    // memakai URL browser di bawah.
    let fetch_url = {
        let internal = wopi::get_collabora_internal_url();
        if internal.is_empty() {
            collabora_url.clone()
        } else {
            internal
        }
    };
    let xml = fetch_discovery(&fetch_url).await.map_err(|()| {
        ApiError::coded(
            StatusCode::BAD_GATEWAY,
            format!(
                "Server office ({collabora_url}) tidak merespons. Periksa apakah container \
                 Collabora berjalan, lalu coba lagi."
            ),
            "discovery_failed",
        )
    })?;
    let action = if perm.can_edit { "edit" } else { "view" };
    let Some(template) = wopi::extract_action_url(&xml, action) else {
        tracing::error!("office: discovery tanpa aksi {action}");
        return Err(ApiError::coded(
            StatusCode::BAD_GATEWAY,
            format!(
                "Server office ({collabora_url}) tidak merespons. Periksa apakah container \
                 Collabora berjalan, lalu coba lagi."
            ),
            "discovery_failed",
        ));
    };

    // Normalisasi origin template ke URL Collabora menghadap browser:
    // Collabora dengan ssl.termination=true selalu mengembalikan https,
    // padahal akses LAN polos `http://<ip>:9980` → https akan
    // ERR_SSL_PROTOCOL_ERROR (mirror penanganan lama).
    let editor_template = match (url::Url::parse(&collabora_url), url::Url::parse(&template)) {
        (Ok(c), Ok(t)) if c.origin() != t.origin() => template.replace(
            &t.origin().ascii_serialization(),
            &c.origin().ascii_serialization(),
        ),
        _ => template,
    };

    let access_token = wopi::create_wopi_token(
        &state,
        &file_id,
        user.as_ref().map(|u| u.id.as_str()),
        share_token,
    )?;

    // `WOPISrc` cara Collabora tahu harus memanggil host WOPI mana
    // (server-to-server, memakai URL internal jaringan docker).
    let wopi_src = pct_encode(&format!(
        "{}/api/wopi/files/{}",
        wopi::get_wopi_internal_url(),
        file_id
    ));

    // Template Collabora modern berupa `cool.html?` polos — token dan
    // WOPISrc masuk query string. Template lama menanam placeholder
    // `[FILEID]`/`[ACCESS_TOKEN]`; keduanya ditangani.
    let has_placeholders =
        editor_template.contains("[FILEID]") || editor_template.contains("[ACCESS_TOKEN]");
    let base = editor_template
        .replace("[FILEID]", &file_id)
        .replace("[ACCESS_TOKEN]", &pct_encode(&access_token))
        .replace("[EDIT_LOCK_ID]", "");
    let sep = if base.ends_with('?') || base.ends_with('&') {
        ""
    } else if base.contains('?') {
        "&"
    } else {
        "?"
    };
    let url = if has_placeholders {
        format!("{base}{sep}WOPISrc={wopi_src}")
    } else {
        format!(
            "{base}{sep}access_token={}&WOPISrc={wopi_src}",
            pct_encode(&access_token)
        )
    };

    Ok(Json(json!({ "success": true, "data": { "url": url } })))
}

/// Fetch `/hosting/discovery` dari Collabora (timeout 8 dtk ala
/// `AbortSignal.timeout(8000)` lama).
async fn fetch_discovery(base: &str) -> Result<String, ()> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(8))
        .build()
        .map_err(|_| ())?;
    let res = client
        .get(format!("{base}/hosting/discovery"))
        .send()
        .await
        .map_err(|_| ())?;
    if !res.status().is_success() {
        return Err(());
    }
    res.text().await.map_err(|_| ())
}

/// Percent-encode ala `encodeURIComponent` (JWT & URL WOPI — karakter
/// aman tetap polos).
fn pct_encode(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}
