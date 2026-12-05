//! Trình xử lý miền lệnh IPC `"cup:*"` (`cup:status`, `cup:pair_start`, `cup:pair_cancel`, `cup:unpair`).
//!
//! Tuyệt đối không ghi payload phản hồi của `cup:pair_start` (`code`, `qrUri`) ra bất kỳ log nào.

use std::sync::Arc;

use serde_json::{Value, json};

use crate::AppState;
use crate::cup;

pub async fn handle(_state: Arc<AppState>, verb: &str, payload: Value) -> Result<Value, String> {
    handle_verb(verb, payload).await
}

/// Xử lý cho miền lệnh `"cup:*"` (tách khỏi `AppState` để dễ kiểm thử).
///
/// Bất biến bảo mật (`QD-BODYLINK-MUTED` #2): tuyệt đối không có lệnh bật/tắt mic của cốc từ lõi.
pub(crate) async fn handle_verb(verb: &str, payload: Value) -> Result<Value, String> {
    match verb {
        "status" => serde_json::to_value(cup::active_status_snapshot())
            .map_err(|e| format!("lỗi tuần tự hoá cup:status: {e}")),
        "pair_start" => {
            let handle = cup::active_handle_or_err()?;
            let host_override = payload.get("host").and_then(Value::as_str);
            let ticket = handle.pair_start(host_override)?;
            Ok(json!({
                "code": ticket.code.as_str(),
                "qrUri": ticket.qr_uri.as_str(),
                "expiresInSecs": ticket.expires_in_secs,
                "serverFingerprint": ticket.server_fingerprint,
                "bindAddr": ticket.bind_addr,
            }))
        }
        "pair_cancel" => {
            let handle = cup::active_handle_or_err()?;
            let was_open = handle.pair_cancel();
            Ok(json!({
                "cancelled": true,
                "wasOpen": was_open,
            }))
        }
        "unpair" => {
            let handle = cup::active_handle_or_err()?;
            let device_id = payload
                .get("deviceId")
                .or_else(|| payload.get("device_id"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let all = match payload.get("all") {
                None | Some(Value::Null) => false,
                Some(Value::Bool(b)) => *b,
                Some(_) => {
                    return Err("trường all của cup:unpair phải là boolean".to_string());
                }
            };
            if device_id.is_some() && all {
                return Err(
                    "cup:unpair không được truyền đồng thời cả deviceId và all: true".to_string(),
                );
            }
            if device_id.is_none() && !all {
                return Err(
                    "cup:unpair bắt buộc truyền deviceId hoặc all: true để gỡ toàn bộ".to_string(),
                );
            }
            let outcome = handle.unpair_async(device_id).await?;
            Ok(json!({
                "unpaired": !outcome.removed_device_ids.is_empty(),
                "removedDeviceIds": outcome.removed_device_ids,
                "disconnectedActive": outcome.disconnected_active,
            }))
        }
        other => Err(format!("Unknown cup command: cup:{other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::authorization::{CommandPrincipal, authorize_command};

    #[tokio::test]
    async fn core_has_no_remote_unmute_or_mic_control_command() {
        for forbidden_verb in [
            "unmute",
            "mute",
            "set_mic_muted",
            "mic_unmute",
            "mic_status",
            "toggle_mute",
        ] {
            let res = handle_verb(forbidden_verb, json!({ "muted": false })).await;
            assert!(
                res.is_err(),
                "lõi tuyệt đối không được phép cung cấp lệnh điều khiển mic cốc: cup:{forbidden_verb}"
            );
            assert!(
                res.unwrap_err().contains("Unknown cup command"),
                "lệnh bị từ chối phải trả Unknown cup command cho cup:{forbidden_verb}"
            );
            let full_cmd = format!("cup:{forbidden_verb}");
            assert!(
                authorize_command(CommandPrincipal::TauriDashboard, &full_cmd).is_err(),
                "bộ phân quyền IPC phải từ chối {full_cmd} từ Dashboard"
            );
        }
    }
}
