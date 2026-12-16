//! Activity log — mirror `lib/activity.ts` lama.
//!
//! Fire-and-forget: kegagalan menulis TIDAK pernah menggagalkan request
//! (lama: `logActivity` menelan semua error).

use crate::state::AppState;
use serde_json::Value;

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
