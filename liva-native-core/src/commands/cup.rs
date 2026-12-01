//! Trình xử lý miền lệnh IPC `"cup:*"` (`cup:status`, `cup:pair_start`, `cup:pair_cancel`, `cup:unpair`).
//!
//! Tuyệt đối không ghi payload phản hồi của `cup:pair_start` (`code`, `qrUri`) ra bất kỳ log nào.

use std::sync::Arc;

use serde_json::{Value, json};

use crate::AppState;
use crate::cup::{self, CupStatus};

pub async fn handle(_state: Arc<AppState>, verb: &str, payload: Value) -> Result<Value, String> {
    match verb {
        "status" => match cup::active_handle() {
            Some(handle) => serde_json::to_value(handle.status())
                .map_err(|e| format!("lỗi tuần tự hoá cup:status: {e}")),
            None => serde_json::to_value(CupStatus::disabled())
                .map_err(|e| format!("lỗi tuần tự hoá cup:status: {e}")),
        },
        "pair_start" => {
            let handle = cup::active_handle().ok_or_else(|| {
                "Body Link server chưa bật (đặt LIVA_CUP_ENABLE=1 để bật)".to_string()
            })?;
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
            let handle = cup::active_handle().ok_or_else(|| {
                "Body Link server chưa bật (đặt LIVA_CUP_ENABLE=1 để bật)".to_string()
            })?;
            let was_open = handle.pair_cancel();
            Ok(json!({
                "cancelled": true,
                "wasOpen": was_open,
            }))
        }
        "unpair" => {
            let handle = cup::active_handle().ok_or_else(|| {
                "Body Link server chưa bật (đặt LIVA_CUP_ENABLE=1 để bật)".to_string()
            })?;
            let device_id = payload
                .get("deviceId")
                .or_else(|| payload.get("device_id"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let outcome = handle.unpair(device_id)?;
            Ok(json!({
                "unpaired": !outcome.removed_device_ids.is_empty(),
                "removedDeviceIds": outcome.removed_device_ids,
                "disconnectedActive": outcome.disconnected_active,
            }))
        }
        other => Err(format!("Unknown cup command: cup:{other}")),
    }
}
