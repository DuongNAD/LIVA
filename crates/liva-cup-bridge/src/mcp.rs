//! MCP JSON-RPC 2.0 Server chạy trong `liva-cup-bridge` trên khung `0x30 MCP_MESSAGE` (`QD-D21-CUP-MCP`).
//!
//! Phương án C:
//! - Cầu nối làm MCP Server JSON-RPC 2.0, đàm phán capability `mcp_2024_11_05` ở `HELLO`.
//! - `cup_set_led` và `cup_get_status` (phần WLED) chạy thẳng từ cầu nối bằng HTTP LAN chống SSRF.
//! - `cup_set_expression` và thông báo riêng tư camera (`camera_notice` / `capture_frame`) uỷ quyền
//!   xuống `cup.html` qua kênh WebSocket localhost (`mcp_ui_request` / `mcp_ui_response`).
//! - `cup_take_photo` tắt cứng ở v1 (`camera_tool_enabled = false`, trả `-32601 TOOL_DISABLED_IN_V1`).
//! - Giới hạn cứng 16 request in-flight (`-32001 CUP_MCP_BUSY`) và deadline từng tool dưới 30 s.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use bytes::Bytes;
use liva_body_link::{BodyLinkMessage, MAX_PAYLOAD_BYTES, McpMessage};
use serde_json::{Value, json};
use tokio::sync::{Semaphore, broadcast, mpsc, oneshot};
use tokio::task::JoinSet;
use tracing::{debug, warn};

use crate::mute::MicMuteState;
use crate::protocol::BridgeControlEvent;
use crate::upstream::DownstreamPacket;
use crate::wled::{WLED_ALLOWED_PRESETS, WledClient, WledConfig, build_wled_state_payload};

pub const CUP_MCP_CAPABILITY: &str = "mcp_2024_11_05";
pub const CUP_MCP_PROTOCOL_VERSION: &str = "2024-11-05";
pub const CUP_MCP_SERVER_NAME: &str = "liva-cup";
pub const MAX_CUP_MCP_IN_FLIGHT: usize = 16;

pub const DEFAULT_MCP_REQUEST_TIMEOUT: Duration = Duration::from_secs(25);
pub const DEFAULT_UI_EXPRESSION_TIMEOUT: Duration = Duration::from_secs(3);
pub const DEFAULT_UI_STATUS_TIMEOUT: Duration = Duration::from_secs(1);
pub const DEFAULT_PHOTO_TIMEOUT: Duration = Duration::from_secs(10);
pub const DEFAULT_PHOTO_PRE_NOTICE_DELAY: Duration = Duration::from_millis(500);
pub const DEFAULT_PHOTO_COOLDOWN: Duration = Duration::from_secs(10);
pub const MAX_PHOTO_RAW_BYTES: usize = 184_320; // 180 KiB -> base64 + JSON <= 246 KiB < 256 KiB

pub const JSONRPC_PARSE_ERROR: i64 = -32700;
pub const JSONRPC_INVALID_REQUEST: i64 = -32600;
pub const JSONRPC_METHOD_NOT_FOUND: i64 = -32601;
pub const JSONRPC_INVALID_PARAMS: i64 = -32602;
pub const JSONRPC_INTERNAL_ERROR: i64 = -32603;
pub const CUP_MCP_ERR_BUSY: i64 = -32001;
pub const CUP_MCP_ERR_TOO_LARGE: i64 = -32002;
pub const CUP_MCP_ERR_SHUTTER_CLOSED: i64 = -32003;
pub const CUP_MCP_ERR_TIMEOUT: i64 = -32004;

pub const EXPRESSION_ALLOWLIST: &[&str] =
    &["neutral", "happy", "angry", "sad", "relaxed", "surprised"];

/// Kết quả UI trả về từ `cup.html` qua `mcp_ui_response`.
#[derive(Debug, Clone)]
pub struct UiMcpResponse {
    pub req_id: String,
    pub ok: bool,
    pub result: Option<Value>,
    pub error: Option<String>,
    pub error_code: Option<String>,
}

/// Lỗi khi uỷ quyền MCP tới trang `cup.html` qua localhost WS.
#[derive(Debug, Clone)]
pub enum UiBrokerError {
    NoUiConnected,
    Timeout,
    ChannelClosed,
    UiRejected {
        code: Option<String>,
        message: String,
    },
}

/// Điều phối yêu cầu `mcp_ui_request` ↔ `mcp_ui_response` qua localhost WebSocket.
pub struct UiMcpBroker {
    connected_ui_clients: AtomicUsize,
    req_seq: AtomicU64,
    pending: Mutex<HashMap<String, oneshot::Sender<UiMcpResponse>>>,
    downstream_tx: broadcast::Sender<DownstreamPacket>,
}

pub struct UiClientGuard {
    broker: Arc<UiMcpBroker>,
}

impl Drop for UiClientGuard {
    fn drop(&mut self) {
        self.broker
            .connected_ui_clients
            .fetch_sub(1, Ordering::SeqCst);
    }
}

struct PendingUiGuard<'a> {
    broker: &'a UiMcpBroker,
    req_id: String,
}

impl Drop for PendingUiGuard<'_> {
    fn drop(&mut self) {
        if let Ok(mut map) = self.broker.pending.lock() {
            map.remove(&self.req_id);
        }
    }
}

impl UiMcpBroker {
    pub fn new(downstream_tx: broadcast::Sender<DownstreamPacket>) -> Self {
        Self {
            connected_ui_clients: AtomicUsize::new(0),
            req_seq: AtomicU64::new(1),
            pending: Mutex::new(HashMap::new()),
            downstream_tx,
        }
    }

    pub fn on_client_connected(self: &Arc<Self>) -> UiClientGuard {
        self.connected_ui_clients.fetch_add(1, Ordering::SeqCst);
        UiClientGuard {
            broker: Arc::clone(self),
        }
    }

    pub fn connected_ui_count(&self) -> usize {
        self.connected_ui_clients.load(Ordering::SeqCst)
    }

    /// Đẩy một `mcp_ui_request` xuống trang web và chờ `mcp_ui_response` theo `req_id` trong `wait`.
    pub async fn request_ui(
        &self,
        action: &str,
        params: Option<Value>,
        wait: Duration,
    ) -> Result<Value, UiBrokerError> {
        if self.connected_ui_count() == 0 {
            return Err(UiBrokerError::NoUiConnected);
        }

        let id_num = self.req_seq.fetch_add(1, Ordering::Relaxed);
        let req_id = format!("cup-ui-{id_num}");
        let (tx, rx) = oneshot::channel();
        {
            let mut map = self.pending.lock().expect("UiMcpBroker pending mutex");
            map.insert(req_id.clone(), tx);
        }
        let _cleanup = PendingUiGuard {
            broker: self,
            req_id: req_id.clone(),
        };

        let _ = self.downstream_tx.send(DownstreamPacket::Control(
            BridgeControlEvent::McpUiRequest {
                req_id,
                action: action.to_string(),
                params,
            },
        ));

        match tokio::time::timeout(wait, rx).await {
            Ok(Ok(resp)) => {
                if resp.ok {
                    Ok(resp.result.unwrap_or_else(|| json!({})))
                } else {
                    Err(UiBrokerError::UiRejected {
                        code: resp.error_code,
                        message: resp
                            .error
                            .unwrap_or_else(|| "trang web cốc từ chối lệnh MCP".to_string()),
                    })
                }
            }
            Ok(Err(_)) => Err(UiBrokerError::ChannelClosed),
            Err(_) => Err(UiBrokerError::Timeout),
        }
    }

    /// Định tuyến `mcp_ui_response` nhận từ WebSocket về người chờ tương ứng.
    pub fn handle_ui_response(&self, resp: UiMcpResponse) {
        let sender = {
            let mut map = self.pending.lock().expect("UiMcpBroker pending mutex");
            map.remove(&resp.req_id)
        };
        if let Some(tx) = sender {
            let _ = tx.send(resp);
        } else {
            debug!(req_id = %resp.req_id, "bỏ qua mcp_ui_response lạ hoặc đã hết hạn");
        }
    }
}

/// Cấu hình máy chủ MCP nhúng trong `liva-cup-bridge`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpServerConfig {
    pub wled: Option<WledConfig>,
    /// Bắt buộc tắt cứng ở v1 (`false`, đúng `QD-BODYLINK` Q7 & `QD-D21-CUP-MCP` §2).
    pub camera_tool_enabled: bool,
    /// Trạng thái nắp che vật lý cho GĐ5.
    pub shutter_closed: bool,
    pub max_in_flight: usize,
    pub request_timeout: Duration,
    pub ui_expression_timeout: Duration,
    pub ui_status_timeout: Duration,
    pub photo_timeout: Duration,
    pub photo_pre_notice_delay: Duration,
    pub photo_cooldown: Duration,
}

impl Default for McpServerConfig {
    fn default() -> Self {
        Self {
            wled: None,
            camera_tool_enabled: false,
            shutter_closed: true,
            max_in_flight: MAX_CUP_MCP_IN_FLIGHT,
            request_timeout: DEFAULT_MCP_REQUEST_TIMEOUT,
            ui_expression_timeout: DEFAULT_UI_EXPRESSION_TIMEOUT,
            ui_status_timeout: DEFAULT_UI_STATUS_TIMEOUT,
            photo_timeout: DEFAULT_PHOTO_TIMEOUT,
            photo_pre_notice_delay: DEFAULT_PHOTO_PRE_NOTICE_DELAY,
            photo_cooldown: DEFAULT_PHOTO_COOLDOWN,
        }
    }
}

/// Thực thể xử lý MCP JSON-RPC 2.0 trên kênh `0x30 MCP_MESSAGE`.
pub struct CupMcpServer {
    config: McpServerConfig,
    wled: Option<WledClient>,
    ui_broker: Arc<UiMcpBroker>,
    mic_mute: Arc<MicMuteState>,
    in_flight: Arc<Semaphore>,
    photo_cooldown_state: Arc<tokio::sync::Mutex<Option<Instant>>>,
}

impl CupMcpServer {
    pub fn new(config: McpServerConfig, ui_broker: Arc<UiMcpBroker>) -> Result<Self, String> {
        Self::new_with_mute_state(config, ui_broker, Arc::new(MicMuteState::new(false)))
    }

    pub fn new_with_mute_state(
        config: McpServerConfig,
        ui_broker: Arc<UiMcpBroker>,
        mic_mute: Arc<MicMuteState>,
    ) -> Result<Self, String> {
        if config.max_in_flight == 0 || config.max_in_flight > MAX_CUP_MCP_IN_FLIGHT {
            return Err(format!(
                "max_in_flight phải trong 1..={MAX_CUP_MCP_IN_FLIGHT}, nhận {}",
                config.max_in_flight
            ));
        }
        if config.request_timeout >= Duration::from_secs(30) || config.request_timeout.is_zero() {
            return Err("request_timeout phải > 0 và < 30s (QD-D21-CUP-MCP)".to_string());
        }
        let wled = match &config.wled {
            Some(wcfg) => Some(WledClient::new(wcfg)?),
            None => None,
        };
        let permits = config.max_in_flight;
        Ok(Self {
            config,
            wled,
            ui_broker,
            mic_mute,
            in_flight: Arc::new(Semaphore::new(permits)),
            photo_cooldown_state: Arc::new(tokio::sync::Mutex::new(None)),
        })
    }

    pub fn wled_client(&self) -> Option<WledClient> {
        self.wled.clone()
    }

    pub fn ui_broker(&self) -> &Arc<UiMcpBroker> {
        &self.ui_broker
    }

    #[cfg(test)]
    pub(crate) fn available_permits(&self) -> usize {
        self.in_flight.available_permits()
    }

    /// Xử lý một payload thô từ khung `0x30 MCP_MESSAGE`, spawn tác vụ bất đồng bộ không chặn vòng TLS.
    pub fn handle_raw_frame(
        self: &Arc<Self>,
        raw_payload: Bytes,
        reply_tx: mpsc::Sender<BodyLinkMessage>,
        tasks: &mut JoinSet<()>,
    ) {
        let parsed: Value = match serde_json::from_slice(&raw_payload) {
            Ok(v) => v,
            Err(err) => {
                send_reply_sync(
                    &reply_tx,
                    jsonrpc_error(
                        Value::Null,
                        JSONRPC_PARSE_ERROR,
                        format!("JSON không hợp lệ: {err}"),
                    ),
                );
                return;
            }
        };

        let Some(obj) = parsed.as_object() else {
            // Từ chối JSON-RPC batch array `[...]` và giá trị không phải object (spec §4.11).
            send_reply_sync(
                &reply_tx,
                jsonrpc_error(
                    Value::Null,
                    JSONRPC_INVALID_REQUEST,
                    "chỉ chấp nhận JSON-RPC 2.0 đơn dạng object (không hỗ trợ batch)",
                ),
            );
            return;
        };

        let id_opt = obj.get("id").cloned();
        let req_id_for_err = id_opt.clone().unwrap_or(Value::Null);

        if obj.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
            send_reply_sync(
                &reply_tx,
                jsonrpc_error(
                    req_id_for_err,
                    JSONRPC_INVALID_REQUEST,
                    "thiếu hoặc sai trường jsonrpc=\"2.0\"",
                ),
            );
            return;
        }

        let Some(method) = obj.get("method").and_then(Value::as_str) else {
            send_reply_sync(
                &reply_tx,
                jsonrpc_error(
                    req_id_for_err,
                    JSONRPC_INVALID_REQUEST,
                    "thiếu trường method kiểu chuỗi",
                ),
            );
            return;
        };

        // Notification (không có trường `id` hoặc `id == null` cho notifications/*) -> không gửi response.
        let Some(req_id) = id_opt else {
            debug!(method, "nhận MCP notification");
            return;
        };
        if req_id.is_null() && method.starts_with("notifications/") {
            debug!(method, "nhận MCP notification có id=null");
            return;
        }
        if !req_id.is_string() && !req_id.is_number() {
            send_reply_sync(
                &reply_tx,
                jsonrpc_error(
                    Value::Null,
                    JSONRPC_INVALID_REQUEST,
                    "id JSON-RPC phải là chuỗi hoặc số",
                ),
            );
            return;
        }

        let Ok(permit) = Arc::clone(&self.in_flight).try_acquire_owned() else {
            send_reply_sync(
                &reply_tx,
                jsonrpc_error(
                    req_id,
                    CUP_MCP_ERR_BUSY,
                    format!(
                        "CUP_MCP_BUSY: đạt trần {} lời gọi MCP đang chạy",
                        self.config.max_in_flight
                    ),
                ),
            );
            return;
        };

        let server = Arc::clone(self);
        let method_owned = method.to_string();
        let params = obj.get("params").cloned();
        tasks.spawn(async move {
            let _permit = permit;
            let deadline = server.config.request_timeout;
            let resp = match tokio::time::timeout(
                deadline,
                server.dispatch_request(&req_id, &method_owned, params),
            )
            .await
            {
                Ok(val) => val,
                Err(_) => jsonrpc_error(
                    req_id.clone(),
                    CUP_MCP_ERR_TIMEOUT,
                    format!("MCP_TOOL_TIMEOUT: vượt quá hạn {deadline:?} cho '{method_owned}'"),
                ),
            };

            let bounded = enforce_payload_cap(req_id, resp);
            let _ = reply_tx
                .send(BodyLinkMessage::McpMessage(McpMessage { payload: bounded }))
                .await;
        });
    }

    async fn dispatch_request(&self, id: &Value, method: &str, params: Option<Value>) -> Value {
        match method {
            "initialize" => jsonrpc_ok(
                id.clone(),
                json!({
                    "protocolVersion": CUP_MCP_PROTOCOL_VERSION,
                    "capabilities": { "tools": {} },
                    "serverInfo": {
                        "name": CUP_MCP_SERVER_NAME,
                        "version": env!("CARGO_PKG_VERSION"),
                    }
                }),
            ),
            "ping" => jsonrpc_ok(id.clone(), json!({})),
            "tools/list" => jsonrpc_ok(
                id.clone(),
                json!({ "tools": build_tools_list(self.config.camera_tool_enabled) }),
            ),
            "tools/call" => self.handle_tools_call(id, params).await,
            other => jsonrpc_error(
                id.clone(),
                JSONRPC_METHOD_NOT_FOUND,
                format!("phương thức MCP không hỗ trợ: '{other}'"),
            ),
        }
    }

    async fn handle_tools_call(&self, id: &Value, params: Option<Value>) -> Value {
        let Some(p_obj) = params.as_ref().and_then(Value::as_object) else {
            return jsonrpc_error(
                id.clone(),
                JSONRPC_INVALID_PARAMS,
                "tools/call bắt buộc params dạng object",
            );
        };
        let Some(tool_name) = p_obj.get("name").and_then(Value::as_str) else {
            return jsonrpc_error(
                id.clone(),
                JSONRPC_INVALID_PARAMS,
                "tools/call thiếu trường name kiểu chuỗi",
            );
        };
        let args = match p_obj.get("arguments") {
            None | Some(Value::Null) => serde_json::Map::new(),
            Some(Value::Object(m)) => m.clone(),
            Some(_) => {
                return jsonrpc_error(
                    id.clone(),
                    JSONRPC_INVALID_PARAMS,
                    "arguments phải là JSON object",
                );
            }
        };

        match tool_name {
            "cup_set_expression" => self.call_set_expression(id, &args).await,
            "cup_set_led" => self.call_set_led(id, &args).await,
            "cup_get_status" => self.call_get_status(id, &args).await,
            "cup_take_photo" => self.call_take_photo(id, &args).await,
            unknown => jsonrpc_error(
                id.clone(),
                JSONRPC_METHOD_NOT_FOUND,
                format!("không có tool cốc '{unknown}'"),
            ),
        }
    }

    async fn call_set_expression(
        &self,
        id: &Value,
        args: &serde_json::Map<String, Value>,
    ) -> Value {
        for key in args.keys() {
            if !matches!(key.as_str(), "emotion" | "intensity" | "hold_ms") {
                return jsonrpc_error(
                    id.clone(),
                    JSONRPC_INVALID_PARAMS,
                    format!("tham số không hợp lệ cho cup_set_expression: '{key}'"),
                );
            }
        }
        let Some(emotion_raw) = args.get("emotion").and_then(Value::as_str) else {
            return jsonrpc_error(
                id.clone(),
                JSONRPC_INVALID_PARAMS,
                "cup_set_expression thiếu tham số emotion",
            );
        };
        let emotion = emotion_raw.trim().to_ascii_lowercase();
        if !EXPRESSION_ALLOWLIST.contains(&emotion.as_str()) {
            return jsonrpc_error(
                id.clone(),
                JSONRPC_INVALID_PARAMS,
                format!(
                    "biểu cảm '{emotion_raw}' không nằm trong allowlist ({})",
                    EXPRESSION_ALLOWLIST.join(", ")
                ),
            );
        }

        let intensity = match args.get("intensity") {
            None => 0.8_f64,
            Some(v) => {
                let Some(num) = v.as_f64() else {
                    return jsonrpc_error(
                        id.clone(),
                        JSONRPC_INVALID_PARAMS,
                        "intensity phải là số trong [0.0, 1.0]",
                    );
                };
                if !num.is_finite() || !(0.0..=1.0).contains(&num) {
                    return jsonrpc_error(
                        id.clone(),
                        JSONRPC_INVALID_PARAMS,
                        "intensity phải nằm trong [0.0, 1.0]",
                    );
                }
                num
            }
        };

        let hold_ms = match args.get("hold_ms") {
            None => 4000_u64,
            Some(v) => {
                let Some(n) = v.as_u64() else {
                    return jsonrpc_error(
                        id.clone(),
                        JSONRPC_INVALID_PARAMS,
                        "hold_ms phải là số nguyên trong [500, 15000]",
                    );
                };
                if !(500..=15_000).contains(&n) {
                    return jsonrpc_error(
                        id.clone(),
                        JSONRPC_INVALID_PARAMS,
                        "hold_ms phải nằm trong [500, 15000]",
                    );
                }
                n
            }
        };

        let ui_params = json!({
            "emotion": emotion,
            "intensity": intensity,
            "hold_ms": hold_ms,
        });

        match self
            .ui_broker
            .request_ui(
                "set_expression",
                Some(ui_params),
                self.config.ui_expression_timeout,
            )
            .await
        {
            Ok(res) => tool_ok_json(id, &res),
            Err(UiBrokerError::Timeout) => jsonrpc_error(
                id.clone(),
                CUP_MCP_ERR_TIMEOUT,
                format!(
                    "MCP_TOOL_TIMEOUT: trang cốc không hồi âm sau {:?}",
                    self.config.ui_expression_timeout
                ),
            ),
            Err(UiBrokerError::NoUiConnected) => {
                tool_err_text(id, "trang giao diện cốc chưa kết nối qua WebSocket")
            }
            Err(UiBrokerError::ChannelClosed) => {
                tool_err_text(id, "kênh điều khiển tới trang cốc đã đóng")
            }
            Err(UiBrokerError::UiRejected { code, message }) => {
                let prefix = code.map(|c| format!("[{c}] ")).unwrap_or_default();
                tool_err_text(id, format!("{prefix}{message}"))
            }
        }
    }

    async fn call_set_led(&self, id: &Value, args: &serde_json::Map<String, Value>) -> Value {
        let max_bri = self
            .wled
            .as_ref()
            .map(WledClient::max_brightness)
            .unwrap_or(crate::wled::DEFAULT_WLED_MAX_BRIGHTNESS);
        let payload = match build_wled_state_payload(args, max_bri) {
            Ok(p) => p,
            Err(err) => return jsonrpc_error(id.clone(), JSONRPC_INVALID_PARAMS, err),
        };

        let Some(ref wled) = self.wled else {
            return tool_err_text(
                id,
                "chưa cấu hình địa chỉ WLED (--wled-url) trên liva-cup-bridge",
            );
        };

        match wled.post_state(&payload).await {
            Ok(wled_res) => {
                let mut filtered = serde_json::Map::new();
                filtered.insert("ok".to_string(), Value::Bool(true));
                filtered.insert("applied".to_string(), payload);
                if let Some(on) = wled_res.get("on").and_then(Value::as_bool) {
                    filtered.insert("wled_on".to_string(), Value::Bool(on));
                }
                if let Some(bri) = wled_res.get("bri").and_then(Value::as_u64) {
                    filtered.insert("wled_bri".to_string(), Value::from(bri.min(255)));
                }
                tool_ok_json(id, &Value::Object(filtered))
            }
            Err(err) => tool_err_text(id, err),
        }
    }

    async fn call_get_status(&self, id: &Value, args: &serde_json::Map<String, Value>) -> Value {
        if !args.is_empty() {
            return jsonrpc_error(
                id.clone(),
                JSONRPC_INVALID_PARAMS,
                "cup_get_status không nhận tham số ngoài {}",
            );
        }

        let ui_connected = self.ui_broker.connected_ui_count() > 0;
        let ui_snapshot = if ui_connected {
            self.ui_broker
                .request_ui("get_ui_status", None, self.config.ui_status_timeout)
                .await
                .ok()
        } else {
            None
        };

        let wled_reachable = match &self.wled {
            Some(client) => client.get_info().await.is_ok(),
            None => false,
        };

        let sleeping = ui_snapshot
            .as_ref()
            .and_then(|v| v.get("sleeping").and_then(Value::as_bool))
            .unwrap_or(!ui_connected);
        let raw_expression = ui_snapshot
            .as_ref()
            .and_then(|v| v.get("active_expression").and_then(Value::as_str))
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| EXPRESSION_ALLOWLIST.contains(&s.as_str()));
        let active_expression = raw_expression.as_deref().unwrap_or("neutral");

        tool_ok_json(
            id,
            &json!({
                "ui_connected": ui_connected,
                "sleeping": sleeping,
                "active_expression": active_expression,
                "mic_muted": self.mic_mute.is_muted(),
                "wled_configured": self.wled.is_some(),
                "wled_reachable": wled_reachable,
                "camera_tool_enabled": self.config.camera_tool_enabled,
                "shutter_closed": self.config.shutter_closed,
            }),
        )
    }

    async fn call_take_photo(&self, id: &Value, args: &serde_json::Map<String, Value>) -> Value {
        // QD-BODYLINK Q7 & QD-D21-CUP-MCP §2: tắt cứng ở v1.
        if !self.config.camera_tool_enabled {
            return jsonrpc_error(
                id.clone(),
                JSONRPC_METHOD_NOT_FOUND,
                "TOOL_DISABLED_IN_V1: cup_take_photo bị tắt cứng trong bản v1 (QD-BODYLINK Q7)",
            );
        }

        for key in args.keys() {
            if !matches!(key.as_str(), "max_width" | "quality") {
                return jsonrpc_error(
                    id.clone(),
                    JSONRPC_INVALID_PARAMS,
                    format!("tham số không hợp lệ cho cup_take_photo: '{key}'"),
                );
            }
        }
        let max_width = match args.get("max_width") {
            None => 640_u64,
            Some(v) => {
                let Some(n) = v.as_u64() else {
                    return jsonrpc_error(
                        id.clone(),
                        JSONRPC_INVALID_PARAMS,
                        "max_width phải là số nguyên 320..=640",
                    );
                };
                if !(320..=640).contains(&n) {
                    return jsonrpc_error(
                        id.clone(),
                        JSONRPC_INVALID_PARAMS,
                        "max_width phải trong 320..=640",
                    );
                }
                n
            }
        };
        let quality = match args.get("quality") {
            None => 75_u64,
            Some(v) => {
                let Some(n) = v.as_u64() else {
                    return jsonrpc_error(
                        id.clone(),
                        JSONRPC_INVALID_PARAMS,
                        "quality phải là số nguyên 40..=85",
                    );
                };
                if !(40..=85).contains(&n) {
                    return jsonrpc_error(
                        id.clone(),
                        JSONRPC_INVALID_PARAMS,
                        "quality phải trong 40..=85",
                    );
                }
                n
            }
        };

        if self.config.shutter_closed {
            return jsonrpc_error(
                id.clone(),
                CUP_MCP_ERR_SHUTTER_CLOSED,
                "CAMERA_SHUTTER_CLOSED: nắp che camera vật lý đang đóng",
            );
        }

        let Ok(mut cooldown_guard) = self.photo_cooldown_state.try_lock() else {
            return jsonrpc_error(
                id.clone(),
                CUP_MCP_ERR_BUSY,
                "CAMERA_BUSY: đang có lượt chụp khác chạy",
            );
        };
        if let Some(last) = *cooldown_guard {
            let elapsed = last.elapsed();
            if elapsed < self.config.photo_cooldown {
                let wait_ms = (self.config.photo_cooldown - elapsed).as_millis();
                return jsonrpc_error(
                    id.clone(),
                    CUP_MCP_ERR_BUSY,
                    format!("CAMERA_COOLDOWN: cần chờ thêm {wait_ms} ms trước khi chụp lại"),
                );
            }
        }

        // 1. Bật đèn WLED cảnh báo & hiện biểu ngữ màn hình trước khi kích màn trập.
        let led_alert_on = if let Some(ref wled) = self.wled {
            let alert = json!({
                "on": true,
                "bri": wled.max_brightness().min(160),
                "seg": [{ "col": [[255, 60, 20]], "fx": 0 }]
            });
            if let Err(err) = wled.post_state(&alert).await {
                return tool_err_text(id, format!("không bật được đèn báo camera WLED: {err}"));
            }
            true
        } else {
            false
        };

        let notice_res = self
            .ui_broker
            .request_ui(
                "camera_notice",
                Some(json!({
                    "visible": true,
                    "phase": "preparing",
                    "message": "Đang chụp ảnh theo yêu cầu…",
                })),
                self.config.ui_status_timeout,
            )
            .await;

        let response = if let Err(err) = notice_res {
            tool_err_text(
                id,
                format!("không hiện được biểu ngữ cảnh báo riêng tư trên màn hình: {err:?}"),
            )
        } else {
            if !self.config.photo_pre_notice_delay.is_zero() {
                tokio::time::sleep(self.config.photo_pre_notice_delay).await;
            }
            match self
                .ui_broker
                .request_ui(
                    "capture_frame",
                    Some(json!({ "max_width": max_width, "quality": quality })),
                    self.config.photo_timeout,
                )
                .await
            {
                Ok(cap) => {
                    let b64 = cap
                        .get("data")
                        .or_else(|| cap.get("base64"))
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let raw_bytes = cap
                        .get("bytes")
                        .and_then(Value::as_u64)
                        .unwrap_or_else(|| ((b64.len() as u64) * 3) / 4);
                    let width = cap
                        .get("width")
                        .and_then(Value::as_u64)
                        .unwrap_or(max_width);
                    let height = cap.get("height").and_then(Value::as_u64).unwrap_or(480);

                    if b64.is_empty() {
                        tool_err_text(id, "khung chụp trả về dữ liệu ảnh rỗng")
                    } else if raw_bytes as usize > MAX_PHOTO_RAW_BYTES {
                        jsonrpc_error(
                            id.clone(),
                            CUP_MCP_ERR_TOO_LARGE,
                            format!(
                                "PHOTO_TOO_LARGE: ảnh {raw_bytes} B vượt trần {MAX_PHOTO_RAW_BYTES} B"
                            ),
                        )
                    } else {
                        *cooldown_guard = Some(Instant::now());
                        let meta = json!({
                            "width": width,
                            "height": height,
                            "bytes": raw_bytes,
                            "captured_at_ms": now_ms(),
                        });
                        jsonrpc_ok(
                            id.clone(),
                            json!({
                                "content": [
                                    {
                                        "type": "image",
                                        "data": b64,
                                        "mimeType": "image/jpeg",
                                    },
                                    {
                                        "type": "text",
                                        "text": meta.to_string(),
                                    }
                                ],
                                "isError": false,
                            }),
                        )
                    }
                }
                Err(UiBrokerError::Timeout) => jsonrpc_error(
                    id.clone(),
                    CUP_MCP_ERR_TIMEOUT,
                    "MCP_TOOL_TIMEOUT: quá hạn chụp ảnh camera",
                ),
                Err(err) => tool_err_text(id, format!("chụp ảnh thất bại: {err:?}")),
            }
        };

        // 2. Luôn dọn biểu ngữ & đèn báo camera kể cả khi chụp thất bại.
        let _ = self
            .ui_broker
            .request_ui(
                "camera_notice",
                Some(json!({ "visible": false, "phase": "idle", "message": "" })),
                self.config.ui_status_timeout,
            )
            .await;
        if led_alert_on && let Some(ref wled) = self.wled {
            let off_payload = json!({ "on": false });
            if let Err(err) = wled.post_state(&off_payload).await {
                warn!(error = %err, "không tắt được đèn báo camera WLED khi dọn dẹp");
            }
        }

        response
    }
}

fn build_tools_list(camera_tool_enabled: bool) -> Vec<Value> {
    let mut tools = vec![
        json!({
            "name": "cup_set_expression",
            "description": "Đổi biểu cảm khuôn mặt VRM trên màn hình cốc (6 trạng thái chuẩn).",
            "inputSchema": {
                "type": "object",
                "additionalProperties": false,
                "required": ["emotion"],
                "properties": {
                    "emotion": { "type": "string", "enum": EXPRESSION_ALLOWLIST },
                    "intensity": { "type": "number", "minimum": 0.0, "maximum": 1.0 },
                    "hold_ms": { "type": "integer", "minimum": 500, "maximum": 15000 }
                }
            }
        }),
        json!({
            "name": "cup_set_led",
            "description": "Đổi màu hoặc hiệu ứng vòng LED WLED trên ESP32 của cốc qua cầu nối LAN.",
            "inputSchema": {
                "type": "object",
                "additionalProperties": false,
                "properties": {
                    "on": { "type": "boolean" },
                    "preset": {
                        "type": "string",
                        "enum": WLED_ALLOWED_PRESETS
                    },
                    "color": {
                        "type": "array",
                        "items": { "type": "integer", "minimum": 0, "maximum": 255 },
                        "minItems": 3,
                        "maxItems": 3
                    },
                    "brightness": { "type": "integer", "minimum": 0, "maximum": 255 },
                    "effect": { "type": "integer", "minimum": 0, "maximum": 186 }
                }
            }
        }),
        json!({
            "name": "cup_get_status",
            "description": "Đọc trạng thái hiện tại của cốc (kết nối UI, ngủ, biểu cảm, trạng thái tắt mic, WLED, camera).",
            "inputSchema": {
                "type": "object",
                "additionalProperties": false,
                "properties": {}
            }
        }),
    ];

    if camera_tool_enabled {
        tools.push(json!({
            "name": "cup_take_photo",
            "description": "Chụp một ảnh đơn theo yêu cầu rõ ràng của người dùng (GĐ5, bật đèn báo và cần xác nhận).",
            "inputSchema": {
                "type": "object",
                "additionalProperties": false,
                "properties": {
                    "max_width": { "type": "integer", "minimum": 320, "maximum": 640 },
                    "quality": { "type": "integer", "minimum": 40, "maximum": 85 }
                }
            }
        }));
    }

    tools
}

fn send_reply_sync(reply_tx: &mpsc::Sender<BodyLinkMessage>, payload: Value) {
    let id = payload.get("id").cloned().unwrap_or(Value::Null);
    let bounded = enforce_payload_cap(id, payload);
    let _ = reply_tx.try_send(BodyLinkMessage::McpMessage(McpMessage { payload: bounded }));
}

fn enforce_payload_cap(id: Value, payload: Value) -> Value {
    match serde_json::to_vec(&payload) {
        Ok(bytes) if bytes.len() <= MAX_PAYLOAD_BYTES => payload,
        Ok(bytes) => jsonrpc_error(
            id,
            CUP_MCP_ERR_TOO_LARGE,
            format!(
                "phản hồi MCP ({} B) vượt trần Body Link ({MAX_PAYLOAD_BYTES} B)",
                bytes.len()
            ),
        ),
        Err(err) => jsonrpc_error(
            id,
            JSONRPC_INTERNAL_ERROR,
            format!("lỗi tuần tự hoá JSON-RPC: {err}"),
        ),
    }
}

fn jsonrpc_ok(id: Value, result: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result,
    })
}

fn jsonrpc_error(id: Value, code: i64, message: impl Into<String>) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message.into(),
        },
    })
}

fn tool_ok_json(id: &Value, data: &Value) -> Value {
    jsonrpc_ok(
        id.clone(),
        json!({
            "content": [{ "type": "text", "text": data.to_string() }],
            "isError": false,
        }),
    )
}

fn tool_err_text(id: &Value, msg: impl Into<String>) -> Value {
    jsonrpc_ok(
        id.clone(),
        json!({
            "content": [{ "type": "text", "text": msg.into() }],
            "isError": true,
        }),
    )
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn mcp_outer_request_timeout_25s_returns_timeout_and_releases_permit() {
        let (downstream_tx, _downstream_rx) = broadcast::channel(8);
        let broker = Arc::new(UiMcpBroker::new(downstream_tx));
        let _ui_guard = broker.on_client_connected();

        let cfg = McpServerConfig {
            ui_expression_timeout: Duration::from_secs(60),
            ..McpServerConfig::default()
        };
        let server = Arc::new(CupMcpServer::new(cfg, Arc::clone(&broker)).expect("mcp server"));
        assert_eq!(server.available_permits(), MAX_CUP_MCP_IN_FLIGHT);

        let (reply_tx, mut reply_rx) = mpsc::channel(4);
        let mut tasks = JoinSet::new();
        let req = json!({
            "jsonrpc": "2.0",
            "id": "timeout-25s",
            "method": "tools/call",
            "params": {
                "name": "cup_set_expression",
                "arguments": { "emotion": "happy" }
            }
        });
        server.handle_raw_frame(
            Bytes::from(serde_json::to_vec(&req).unwrap()),
            reply_tx,
            &mut tasks,
        );
        assert_eq!(server.available_permits(), MAX_CUP_MCP_IN_FLIGHT - 1);

        tokio::time::advance(Duration::from_secs(26)).await;
        let reply = reply_rx.recv().await.expect("timeout response");
        let BodyLinkMessage::McpMessage(msg) = reply else {
            panic!("expected McpMessage");
        };
        assert_eq!(msg.payload["id"], "timeout-25s");
        assert_eq!(msg.payload["error"]["code"], CUP_MCP_ERR_TIMEOUT);
        assert!(
            msg.payload["error"]["message"]
                .as_str()
                .unwrap_or("")
                .contains("MCP_TOOL_TIMEOUT")
        );

        while let Some(res) = tasks.join_next().await {
            res.expect("task clean");
        }
        assert_eq!(server.available_permits(), MAX_CUP_MCP_IN_FLIGHT);
    }
}
