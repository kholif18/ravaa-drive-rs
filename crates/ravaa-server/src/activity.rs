//! Activity log — mirror `lib/activity.ts` + `GET /api/activity` route lama.
//!
//! Fire-and-forget: kegagalan menulis TIDAK pernah menggagalkan request
//! (lama: `logActivity` menelan semua error).

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::files::routes::list::js_parse_int;
use crate::files::serialize::dt_to_iso;
use crate::state::AppState;
use axum::{
    extract::{Extension, Query, State},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::Row;

#[derive(Debug, Clone)]
pub struct ActivityEvent {
    pub user_id: String,
    /// Contoh: "create" | "upload" | "update" | "delete" | "trash" |
    /// "restore" | "share" | "download" | "rename" | "move" | "star"
    pub action: String,
    /// "file" | "folder" | "note" | "user"
    pub target_type: String,
    pub target_id: Option<String>,
    pub target_name: Option<String>,
    pub details: Option<Value>,
}

/// Tulis baris `Activity`; hasil diabaikan (log saja bila gagal).
pub fn log(state: &AppState, event: ActivityEvent) {
    let db = state.db.clone();
    let details = event
        .details
        .map(|d| serde_json::to_string(&d).unwrap_or_default());

    tokio::spawn(async move {
        let res = sqlx::query(
            "INSERT INTO Activity (id, userId, action, targetType, targetId, targetName, details, createdAt) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(crate::util::new_id())
        .bind(event.user_id)
        .bind(event.action)
        .bind(event.target_type)
        .bind(event.target_id)
        .bind(event.target_name)
        .bind(details)
        .bind(crate::db::prisma_now())
        .execute(&db)
        .await;

        if let Err(e) = res {
            tracing::warn!("[activity] log failed: {e}");
        }
    });
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivityQuery {
    pub limit: Option<String>,
    pub target_id: Option<String>,
    pub target_type: Option<String>,
}

/// `GET /api/activity` — mirror `app/api/activity/route.ts`.
///
/// Quirk yang dipertahankan (empiris app lama):
/// - `limit`: `Math.min(parseInt(limit || "50"), 100)` — default 50, cap 100;
///   NaN → 500 `"Internal server error"`; `0` → 0 baris; negatif → engine
///   Prisma memakai `|n|` sebagai LIMIT (tanpa cap: `-200` → semua baris);
///   `parseInt` tanpa radix (`0x10` → 16).
/// - non-admin hanya melihat activity miliknya sendiri; admin melihat semua.
/// - `targetId`/`targetType` hanya difilter bila non-kosong (truthiness JS).
/// - include relasi `user { email, fullName }` — urutan kunci per baris =
///   urutan kolom schema.prisma + `user` di akhir.
pub async fn list(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Query(q): Query<ActivityQuery>,
) -> ApiResult<Json<Value>> {
    // `searchParams.get("limit") || "50"` — absent/kosong → "50".
    let raw = q.limit.unwrap_or_default();
    let src: &str = if raw.is_empty() { "50" } else { &raw };
    // NaN → Prisma take NaN → error → 500.
    let n = js_parse_int(src).ok_or_else(|| ApiError::internal_leaky("Internal server error"))?;
    // Math.min(n, 100); negatif → |n| (lihat doc comment).
    let take = {
        let m = n.min(100);
        if m < 0 {
            m.unsigned_abs() as i64
        } else {
            m
        }
    };

    let mut sql = String::from(
        "SELECT a.id, a.userId, a.action, a.targetType, a.targetId, a.targetName, \
                a.details, a.createdAt, u.email AS u_email, u.fullName AS u_fullName \
         FROM Activity a JOIN User u ON u.id = a.userId WHERE 1 = 1",
    );
    let mut binds: Vec<String> = Vec::new();
    // Non-admin hanya melihat activity sendiri.
    if user.role != "admin" {
        sql.push_str(" AND a.userId = ?");
        binds.push(user.id.clone());
    }
    if let Some(t) = q.target_id.filter(|s| !s.is_empty()) {
        sql.push_str(" AND a.targetId = ?");
        binds.push(t);
    }
    if let Some(t) = q.target_type.filter(|s| !s.is_empty()) {
        sql.push_str(" AND a.targetType = ?");
        binds.push(t);
    }
    sql.push_str(" ORDER BY a.createdAt DESC LIMIT ?");

    let mut query = sqlx::query(&sql);
    for b in &binds {
        query = query.bind(b);
    }
    query = query.bind(take);

    let rows = query.fetch_all(&state.db).await.map_err(|e| {
        tracing::error!(error = %e, "activity list");
        ApiError::internal_leaky("Internal server error")
    })?;

    let activities: Vec<Value> = rows
        .iter()
        .map(|r| {
            let mut o = serde_json::Map::new();
            o.insert("id".into(), json!(r.get::<String, _>("id")));
            o.insert("userId".into(), json!(r.get::<String, _>("userId")));
            o.insert("action".into(), json!(r.get::<String, _>("action")));
            o.insert("targetType".into(), json!(r.get::<String, _>("targetType")));
            o.insert(
                "targetId".into(),
                r.get::<Option<String>, _>("targetId")
                    .map_or(Value::Null, |v| json!(v)),
            );
            o.insert(
                "targetName".into(),
                r.get::<Option<String>, _>("targetName")
                    .map_or(Value::Null, |v| json!(v)),
            );
            o.insert(
                "details".into(),
                r.get::<Option<String>, _>("details")
                    .map_or(Value::Null, |v| json!(v)),
            );
            o.insert(
                "createdAt".into(),
                json!(dt_to_iso(&r.get::<String, _>("createdAt"))),
            );
            o.insert(
                "user".into(),
                json!({
                    "email": r.get::<String, _>("u_email"),
                    "fullName": r.get::<Option<String>, _>("u_fullName"),
                }),
            );
            Value::Object(o)
        })
        .collect();

    // sanitizeBigInt — Activity tanpa kolom BigInt (details sudah string).
    Ok(Json(
        json!({ "success": true, "data": { "activities": activities } }),
    ))
}
