//! Gate plugin — mirror `lib/plugin.ts` (`hasPlugin`/`requirePlugin`).
//!
//! - admin → selalu lolos;
//! - user → wajib baris `UserPlugin (userId, pluginId, enabled = 1)`;
//! - gagal → 403 `{success:false, error:"Plugin {id} not enabled for this user"}`.

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

/// `hasPlugin(userId, pluginId)` — admin tanpa query, user cek UserPlugin.
pub async fn has_plugin(
    state: &AppState,
    user: &AuthUser,
    plugin_id: &str,
) -> Result<bool, sqlx::Error> {
    if user.role == "admin" {
        return Ok(true);
    }
    let row = sqlx::query(if cfg!(feature = "postgres") {
        "SELECT \"id\" FROM \"UserPlugin\" WHERE \"userId\" = $1 AND \"pluginId\" = $2 AND \"enabled\" = true LIMIT 1"
    } else {
        "SELECT id FROM UserPlugin WHERE userId = ? AND pluginId = ? AND enabled = 1 LIMIT 1"
    })
    .bind(&user.id)
    .bind(plugin_id)
    .fetch_optional(&state.db)
    .await?;
    Ok(row.is_some())
}

/// `requirePlugin(userId, pluginId)` — lempar 403 bila tidak aktif.
pub async fn require_plugin(state: &AppState, user: &AuthUser, plugin_id: &str) -> ApiResult<()> {
    if has_plugin(state, user, plugin_id).await? {
        Ok(())
    } else {
        Err(ApiError::forbidden(format!(
            "Plugin {plugin_id} not enabled for this user"
        )))
    }
}
