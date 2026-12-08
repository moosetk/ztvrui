use axum::{
    extract::{Path, State},
    Json,
};
use serde_json::{json, Map, Value};

use crate::error::{AppError, Result};
use crate::services::last_seen::{now_ms, ONLINE_THRESHOLD_MS};
use crate::state::AppState;

fn is_network_id(id: &str) -> bool {
    id.len() == 16 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Last seen time, online state and last known physical IP for every member of a
/// controller network. Members never heard from (or when ZeroTier is unreachable)
/// get `lastSeen: null`.
pub async fn get_network_last_seen(
    State(app_state): State<AppState>,
    Path(network_id): Path<String>,
) -> Result<Json<Value>> {
    if !is_network_id(&network_id) {
        return Err(AppError::BadRequest("Invalid network ID".to_string()));
    }

    app_state.last_seen.refresh().await;

    let member_ids: Vec<String> = match app_state
        .zerotier
        .get_json(&format!("/controller/network/{}/member", network_id))
        .await
    {
        Ok(Value::Object(members)) => members.keys().cloned().collect(),
        Ok(_) => Vec::new(),
        Err(e) => {
            tracing::debug!("Last seen: failed to list members of {}: {}", network_id, e);
            Vec::new()
        }
    };

    let now = now_ms();
    let members: Map<String, Value> = app_state
        .last_seen
        .lookup(&member_ids, now)
        .await
        .into_iter()
        .map(|(id, info)| {
            (
                id,
                json!({
                    "lastSeen": info.last_seen,
                    "online": info.online,
                    "physicalIp": info.physical_ip,
                }),
            )
        })
        .collect();

    Ok(Json(json!({
        "now": now,
        "onlineThresholdMs": ONLINE_THRESHOLD_MS,
        "members": members,
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_network_ids() {
        assert!(is_network_id("0123456789abcdef"));
        assert!(!is_network_id("0123456789abcde"));
        assert!(!is_network_id("0123456789abcdeg"));
        assert!(!is_network_id("../../status0000"));
    }
}
