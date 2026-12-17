//! Error API — bentuk JSON mengikuti rute Next.js lama:
//! `{ "success": false, "error": "..." }` (+ `field` pada beberapa rute auth).

use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;

pub type ApiResult<T> = std::result::Result<T, ApiError>;

#[derive(Debug, thiserror::Error)]
#[allow(dead_code)] // varian dipakai bertahap per rute tiap fase
pub enum ApiError {
    #[error("{0}")]
    BadRequest(String),
    #[error("{0}")]
    Unauthorized(String),
    #[error("{0}")]
    Forbidden(String),
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    Conflict(String),
    /// 409 dengan field JSON tambahan (409 upload: `conflict.name`).
    #[error("{0}")]
    ConflictExtra(String, serde_json::Value),
    /// 500 yang membocorkan pesan mentah ke klien (quirk rute `chunk`:
    /// `e.message || "Chunk upload failed"`).
    #[error("{0}")]
    InternalLeaky(String),
    /// 413 — konten teks melebihi 1 MB (route content).
    #[error("{0}")]
    PayloadTooLarge(String),
    /// 503 — link publik diblokir `maintenance_block_shares` (pengganti
    /// redirect server `app/shared/layout.tsx` ke `/maintenance`; kasus ini
    /// tak pernah ada di API lama karena ditangkap di level layout).
    #[error("{0}")]
    Maintenance(String),
    /// Respons bisnis rute launcher office (`GET /api/office/{fileId}`):
    /// status arbitrer + body `{success,error,code}`. Endpoint ini BARU
    /// (halaman office lama adalah server component yang redirect / render
    /// layar), sehingga `code` bebas dipakai FE memilih tujuan redirect
    /// atau layar error.
    #[error("{1}")]
    Coded(StatusCode, String, String),
    #[error("{0}")]
    Gone(String),
    #[error("{0}")]
    TooManyRequests(String),
    #[error(transparent)]
    Sqlx(#[from] sqlx::Error),
    #[error("{0}")]
    Internal(String),
}

#[allow(dead_code)] // konstruktor dipakai bertahap per rute tiap fase
impl ApiError {
    pub fn bad_request(msg: impl Into<String>) -> Self {
        Self::BadRequest(msg.into())
    }
    pub fn unauthorized(msg: impl Into<String>) -> Self {
        Self::Unauthorized(msg.into())
    }
    pub fn forbidden(msg: impl Into<String>) -> Self {
        Self::Forbidden(msg.into())
    }
    pub fn not_found(msg: impl Into<String>) -> Self {
        Self::NotFound(msg.into())
    }
    pub fn conflict(msg: impl Into<String>) -> Self {
        Self::Conflict(msg.into())
    }
    pub fn gone(msg: impl Into<String>) -> Self {
        Self::Gone(msg.into())
    }
    pub fn too_many_requests(msg: impl Into<String>) -> Self {
        Self::TooManyRequests(msg.into())
    }
    pub fn internal(msg: impl Into<String>) -> Self {
        Self::Internal(msg.into())
    }
    /// 500 yang membocorkan pesan mentah (quirk rute `chunk`).
    pub fn internal_leaky(msg: impl Into<String>) -> Self {
        Self::InternalLeaky(msg.into())
    }
    /// 413 payload teks > 1 MB (route content).
    pub fn payload_too_large(msg: impl Into<String>) -> Self {
        Self::PayloadTooLarge(msg.into())
    }
    /// 503 — maintenance memblokir share link (FE → /maintenance).
    pub fn maintenance(msg: impl Into<String>) -> Self {
        Self::Maintenance(msg.into())
    }
    /// Respons bisnis rute office-launcher: status + pesan + `code` FE.
    pub fn coded(status: StatusCode, msg: impl Into<String>, code: &str) -> Self {
        Self::Coded(status, msg.into(), code.to_string())
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let status = match &self {
            Self::BadRequest(_) => StatusCode::BAD_REQUEST,
            Self::Unauthorized(_) => StatusCode::UNAUTHORIZED,
            Self::Forbidden(_) => StatusCode::FORBIDDEN,
            Self::NotFound(_) => StatusCode::NOT_FOUND,
            Self::Conflict(_) => StatusCode::CONFLICT,
            Self::ConflictExtra(_, _) => StatusCode::CONFLICT,
            Self::Gone(_) => StatusCode::GONE,
            Self::TooManyRequests(_) => StatusCode::TOO_MANY_REQUESTS,
            Self::Sqlx(e) => {
                tracing::error!(error = %e, "database error");
                StatusCode::INTERNAL_SERVER_ERROR
            }
            Self::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
            Self::InternalLeaky(_) => StatusCode::INTERNAL_SERVER_ERROR,
            Self::PayloadTooLarge(_) => StatusCode::PAYLOAD_TOO_LARGE,
            Self::Maintenance(_) => StatusCode::SERVICE_UNAVAILABLE,
            Self::Coded(s, _, _) => *s,
        };
        // Jangan bocorkan detail error DB ke klien.
        let msg = match &self {
            Self::Sqlx(_) | Self::Internal(_) => "Kesalahan server".to_string(),
            Self::InternalLeaky(m) => m.clone(),
            Self::Coded(_, m, _) => m.clone(),
            other => other.to_string(),
        };
        if let Self::Coded(_, _, code) = &self {
            return (
                status,
                Json(json!({ "success": false, "error": msg, "code": code })),
            )
                .into_response();
        }
        if let Self::ConflictExtra(_, extra) = &self {
            let mut body = json!({ "success": false, "error": msg });
            if let (Some(obj), serde_json::Value::Object(extra)) = (body.as_object_mut(), extra) {
                for (k, v) in extra {
                    obj.insert(k.clone(), v.clone());
                }
            }
            return (status, Json(body)).into_response();
        }
        (status, Json(json!({ "success": false, "error": msg }))).into_response()
    }
}
