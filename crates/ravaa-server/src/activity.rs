//! Activity log — mirror `lib/activity.ts` + `GET /api/activity` route lama.
//!
//! Fire-and-forget: kegagalan menulis TIDAK pernah menggagalkan request
//! (lama: `logActivity` menelan semua error).

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::files::routes::list::js_parse_int;
#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
use crate::files::serialize::dt_to_iso;
#[cfg(feature = "postgres")]
use crate::files::serialize::pg_dt_str;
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
            if cfg!(feature = "postgres") {
                "INSERT INTO \"Activity\" (\"id\", \"userId\", \"action\", \"targetType\", \"targetId\", \"targetName\", \"details\", \"createdAt\") \
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8)"
            } else {
                "INSERT INTO Activity (id, userId, action, targetType, targetId, targetName, details, createdAt) \
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?)"
            },
        )
        .bind(crate::util::new_id())
        .bind(event.user_id)
        .bind(event.action)
        .bind(event.target_type)
        .bind(event.target_id)
        .bind(event.target_name)
        .bind(details)
        .bind(chrono::Utc::now())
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
#[utoipa::path(
    get,
    path = "/api/activity",
    tag = "activity",
    security(("ravaa_session" = [])),
    responses(
        (status = 200, description = "Daftar aktivitas terbaru", body = Value),
        (status = 401, description = "Tidak terautentikasi", body = Value)
    )
)]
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

    let (
        activity_table,
        user_table,
        id_col,
        user_id_col,
        action_col,
        target_type_col,
        target_id_col,
        target_name_col,
        details_col,
        created_at_col,
        email_col,
        full_name_col,
        id_alias,
        user_id_alias,
        action_alias,
        target_type_alias,
        target_id_alias,
        target_name_alias,
        details_alias,
        created_at_alias,
        email_alias,
        full_name_alias,
        email_alias_extract,
        full_name_alias_extract,
    ) = if cfg!(feature = "postgres") {
        (
            "\"Activity\"",
            "\"User\"",
            "\"id\"",
            "\"userId\"",
            "\"action\"",
            "\"targetType\"",
            "\"targetId\"",
            "\"targetName\"",
            "\"details\"",
            "\"createdAt\"",
            "\"email\"",
            "\"fullName\"",
            "\"id\"",
            "\"userId\"",
            "\"action\"",
            "\"targetType\"",
            "\"targetId\"",
            "\"targetName\"",
            "\"details\"",
            "\"createdAt\"",
            "\"u_email\"",
            "\"u_fullName\"",
            "u_email",
            "u_fullName",
        )
    } else {
        (
            "Activity",
            "User",
            "id",
            "userId",
            "action",
            "targetType",
            "targetId",
            "targetName",
            "details",
            "createdAt",
            "email",
            "fullName",
            "id",
            "userId",
            "action",
            "targetType",
            "targetId",
            "targetName",
            "details",
            "createdAt",
            "u_email",
            "u_fullName",
            "u_email",
            "u_fullName",
        )
    };

    let mut sql = format!(
        "SELECT a.{id_col} AS {id_alias}, a.{user_id_col} AS {user_id_alias}, a.{action_col} AS {action_alias}, a.{target_type_col} AS {target_type_alias}, a.{target_id_col} AS {target_id_alias}, a.{target_name_col} AS {target_name_alias}, \
                a.{details_col} AS {details_alias}, a.{created_at_col} AS {created_at_alias}, u.{email_col} AS {email_alias}, u.{full_name_col} AS {full_name_alias} \
         FROM {activity_table} a JOIN {user_table} u ON u.{id_col} = a.{user_id_col} WHERE 1 = 1",
        activity_table = activity_table,
        user_table = user_table,
        id_col = id_col,
        user_id_col = user_id_col,
        action_col = action_col,
        target_type_col = target_type_col,
        target_id_col = target_id_col,
        target_name_col = target_name_col,
        details_col = details_col,
        created_at_col = created_at_col,
        email_col = email_col,
        full_name_col = full_name_col,
        id_alias = id_alias,
        user_id_alias = user_id_alias,
        action_alias = action_alias,
        target_type_alias = target_type_alias,
        target_id_alias = target_id_alias,
        target_name_alias = target_name_alias,
        details_alias = details_alias,
        created_at_alias = created_at_alias,
        email_alias = email_alias,
        full_name_alias = full_name_alias,
    );
    let mut binds: Vec<String> = Vec::new();
    let placeholder = if cfg!(feature = "postgres") {
        format!("${}", binds.len() + 1)
    } else {
        "?".to_string()
    };
    // Non-admin hanya melihat activity sendiri.
    if user.role != "admin" {
        sql.push_str(&format!(" AND a.{user_id_col} = {}", placeholder));
        binds.push(user.id.clone());
    }
    if let Some(t) = q.target_id.filter(|s| !s.is_empty()) {
        let placeholder = if cfg!(feature = "postgres") {
            format!("${}", binds.len() + 1)
        } else {
            "?".to_string()
        };
        sql.push_str(&format!(" AND a.{target_id_col} = {}", placeholder));
        binds.push(t);
    }
    if let Some(t) = q.target_type.filter(|s| !s.is_empty()) {
        let placeholder = if cfg!(feature = "postgres") {
            format!("${}", binds.len() + 1)
        } else {
            "?".to_string()
        };
        sql.push_str(&format!(" AND a.{target_type_col} = {}", placeholder));
        binds.push(t);
    }
    let placeholder = if cfg!(feature = "postgres") {
        format!("${}", binds.len() + 1)
    } else {
        "?".to_string()
    };
    sql.push_str(&format!(
        " ORDER BY a.{created_at_col} DESC LIMIT {}",
        placeholder
    ));

    let mut query = sqlx::query(&sql);
    for b in &binds {
        query = query.bind(b);
    }
    query = query.bind(take);

    let rows = query.fetch_all(&state.db).await.map_err(|e| {
        tracing::error!(error = %e, "activity list");
        ApiError::internal_leaky("Internal server error")
    })?;

    let (
        id_col,
        user_id_col,
        action_col,
        target_type_col,
        target_id_col,
        target_name_col,
        details_col,
        created_at_col,
    ) = (
        "id",
        "userId",
        "action",
        "targetType",
        "targetId",
        "targetName",
        "details",
        "createdAt",
    );

    let activities: Vec<Value> = rows
        .iter()
        .map(|r| {
            let mut o = serde_json::Map::new();
            o.insert("id".into(), json!(r.get::<String, _>(id_col)));
            o.insert("userId".into(), json!(r.get::<String, _>(user_id_col)));
            o.insert("action".into(), json!(r.get::<String, _>(action_col)));
            o.insert(
                "targetType".into(),
                json!(r.get::<String, _>(target_type_col)),
            );
            o.insert(
                "targetId".into(),
                r.get::<Option<String>, _>(target_id_col)
                    .map_or(Value::Null, |v| json!(v)),
            );
            o.insert(
                "targetName".into(),
                r.get::<Option<String>, _>(target_name_col)
                    .map_or(Value::Null, |v| json!(v)),
            );
            o.insert(
                "details".into(),
                r.get::<Option<String>, _>(details_col)
                    .map_or(Value::Null, |v| json!(v)),
            );
            #[cfg(feature = "postgres")]
            let created_at_str = {
                let dt: chrono::DateTime<chrono::Utc> = r.get(created_at_col);
                pg_dt_str(dt)
            };
            #[cfg(all(feature = "sqlite", not(feature = "postgres")))]
            let created_at_str = dt_to_iso(&r.get::<String, _>(created_at_col));
            o.insert("createdAt".into(), json!(created_at_str));
            o.insert(
                "user".into(),
                json!({
                    "email": r.get::<String, _>(email_alias_extract),
                    "fullName": r.get::<Option<String>, _>(full_name_alias_extract),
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
