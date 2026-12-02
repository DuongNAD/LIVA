//! MCP Client chạy trên phiên Body Link v1 đã xác thực mTLS (M26 `B7`).
//!
//! Tuân thủ `QD-BODYLINK` Q7, `QD-M26-B7` & `QD-D21-CUP-MCP`:
//! - Server cố định tên `"cup"` chỉ xuất hiện khi cốc chủ động mở TLS + xác thực +
//!   khai capability `"mcp_2024_11_05"`.
//! - Chỉ chấp nhận các tool có tiền tố `"cup_"` (chống giả mạo tool nội bộ).
//! - Giới hạn cứng tối đa `MAX_CUP_MCP_IN_FLIGHT = 16` lời gọi đang bay (`try_acquire_owned`).
//! - Ngắt kết nối là huỷ toàn bộ `pending` qua [`fail_all`] dưới 100 ms.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use liva_body_link::{BodyLinkMessage, MAX_PAYLOAD_BYTES, McpMessage};
use serde_json::{Value, json};
use tokio::sync::{Mutex, Semaphore, mpsc, oneshot};
use tracing::{debug, info, warn};

use crate::mcp::client::{
    CLIENT_NAME, CLIENT_PROTOCOL_VERSION, DynamicMcpClient, HandshakeInfo, MAX_TOOL_PAGES,
    McpBoxFuture, Pending, fail_all, route_response,
};
use crate::mcp::protocol::{
    CallToolRequest, CallToolResult, JsonRpcNotification, JsonRpcRequest, Tool, ToolList,
};

pub const CUP_MCP_SERVER_NAME: &str = "cup";
pub const CUP_MCP_CAPABILITY: &str = "mcp_2024_11_05";
pub const MAX_CUP_MCP_IN_FLIGHT: usize = 16;
pub const CUP_MCP_TOOL_PREFIX: &str = "cup_";
pub const MAX_CUP_TOOL_NAME_LEN: usize = 64;
pub const CUP_MCP_AUTO_TOOLS: &[&str] = &["cup_set_expression", "cup_set_led", "cup_get_status"];
pub const CUP_MCP_TAKE_PHOTO_TOOL: &str = "cup_take_photo";

/// Kiểm tra tên tool đến từ Body Link: bắt buộc tiền tố `cup_`, dài 5..=64, `[a-z0-9_]`.
pub fn is_valid_cup_tool_name(name: &str) -> bool {
    name.starts_with(CUP_MCP_TOOL_PREFIX)
        && (5..=MAX_CUP_TOOL_NAME_LEN).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// Từ khoá gợi ý truy hồi semantic cho 3 tool cốc v1 (`DEFAULT_TOP_K = 11`, `QD-M26-B7` Q1).
pub fn cup_retrieval_examples() -> &'static [(&'static str, &'static str)] {
    &[
        (
            "cup_set_expression",
            "đổi vẻ mặt cốc, biểu cảm cốc, khuôn mặt vui buồn ngạc nhiên trên cốc, cup expression",
        ),
        (
            "cup_set_led",
            "đổi màu đèn LED cốc, bật tắt vòng LED WLED trên cốc, nháy đèn cốc, cup LED color",
        ),
        (
            "cup_get_status",
            "kiểm tra trạng thái cốc, nhiệt độ pin kết nối phần cứng cốc, cup hardware status",
        ),
    ]
}

/// Client MCP giao tiếp JSON-RPC 2.0 đơn qua khung `0x30 MCP_MESSAGE` của Body Link.
pub struct BodyLinkMcpClient {
    device_id: String,
    outbound_tx: mpsc::Sender<BodyLinkMessage>,
    pending: Pending,
    in_flight: Arc<Semaphore>,
    next_id: AtomicU64,
    timeout: Duration,
    closed: Arc<AtomicBool>,
    handshake: OnceLock<HandshakeInfo>,
}

impl BodyLinkMcpClient {
    pub fn new(
        device_id: String,
        outbound_tx: mpsc::Sender<BodyLinkMessage>,
        timeout: Duration,
    ) -> Self {
        Self {
            device_id,
            outbound_tx,
            pending: Arc::new(Mutex::new(HashMap::new())),
            in_flight: Arc::new(Semaphore::new(MAX_CUP_MCP_IN_FLIGHT)),
            next_id: AtomicU64::new(1),
            timeout,
            closed: Arc::new(AtomicBool::new(false)),
            handshake: OnceLock::new(),
        }
    }

    pub fn device_id(&self) -> &str {
        &self.device_id
    }

    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    pub fn mark_closed(&self) {
        self.closed.store(true, Ordering::SeqCst);
    }

    pub async fn close_now(&self, reason: &str) {
        self.mark_closed();
        fail_all(CUP_MCP_SERVER_NAME, &self.pending, reason).await;
    }

    /// Nhận khung `MCP_MESSAGE` từ cốc: kiểm khuôn `McpMessage::validate()`, định tuyến theo `id`.
    pub async fn handle_incoming(&self, msg: McpMessage) {
        if let Err(err) = msg.validate() {
            warn!(
                device_id = %self.device_id,
                "bỏ khung MCP_MESSAGE sai khuôn trên Body Link: {err}"
            );
            return;
        }
        if msg.payload.get("method").is_some() {
            debug!(
                device_id = %self.device_id,
                "bỏ qua notification/request từ phía cốc trên kênh MCP"
            );
            return;
        }
        route_response(CUP_MCP_SERVER_NAME, &self.pending, &msg.payload).await;
    }

    pub async fn request(&self, method: &str, params: Option<Value>) -> Result<Value, String> {
        if self.is_closed() {
            return Err("server MCP 'cup' đã đóng kết nối".to_string());
        }

        let _permit = Arc::clone(&self.in_flight)
            .try_acquire_owned()
            .map_err(|_| {
                format!(
                    "[cup] quá tải: tối đa {MAX_CUP_MCP_IN_FLIGHT} lời gọi MCP đang chạy (CUP_MCP_BUSY)"
                )
            })?;

        let id = self.next_id.fetch_add(1, Ordering::SeqCst).to_string();
        let req = JsonRpcRequest::new(id.clone(), method.to_string(), params);
        let payload = serde_json::to_value(&req)
            .map_err(|e| format!("[cup] không tuần tự hoá được JSON-RPC {method}: {e}"))?;
        let msg = McpMessage { payload };
        msg.validate().map_err(|e| format!("[cup] {e}"))?;

        let wire_bytes = serde_json::to_vec(&msg.payload)
            .map_err(|e| format!("[cup] lỗi đo kích thước payload {method}: {e}"))?;
        if wire_bytes.len() > MAX_PAYLOAD_BYTES {
            return Err(format!(
                "[cup] payload {method} vượt giới hạn {} bytes",
                MAX_PAYLOAD_BYTES
            ));
        }

        let (tx, rx) = oneshot::channel();
        self.pending.lock().await.insert(id.clone(), tx);

        if let Err(err) = self
            .outbound_tx
            .send(BodyLinkMessage::McpMessage(msg))
            .await
        {
            self.pending.lock().await.remove(&id);
            return Err(format!(
                "[cup] không gửi được {method} lên kênh Body Link: {err}"
            ));
        }

        match tokio::time::timeout(self.timeout, rx).await {
            Ok(Ok(resp)) => match resp.error {
                Some(err) => Err(format!("[cup] {method} lỗi {}: {}", err.code, err.message)),
                None => Ok(resp.result.unwrap_or(Value::Null)),
            },
            Ok(Err(_)) => Err(format!("[cup] {method}: kênh hồi âm đã đóng")),
            Err(_) => {
                self.pending.lock().await.remove(&id);
                Err(format!(
                    "[cup] {method}: quá {} ms không hồi âm",
                    self.timeout.as_millis()
                ))
            }
        }
    }

    pub async fn notify(&self, method: &str, params: Option<Value>) -> Result<(), String> {
        if self.is_closed() {
            return Err("server MCP 'cup' đã đóng kết nối".to_string());
        }
        let note = JsonRpcNotification {
            jsonrpc: "2.0".to_string(),
            method: method.to_string(),
            params,
        };
        let payload = serde_json::to_value(&note)
            .map_err(|e| format!("[cup] không dựng được notification {method}: {e}"))?;
        let msg = McpMessage { payload };
        msg.validate().map_err(|e| format!("[cup] {e}"))?;
        self.outbound_tx
            .send(BodyLinkMessage::McpMessage(msg))
            .await
            .map_err(|e| format!("[cup] không gửi được notification {method}: {e}"))
    }

    /// Bắt tay MCP `initialize` -> `notifications/initialized` -> `tools/list` (lọc `cup_*`).
    pub async fn initialize_and_discover(&self) -> Result<Vec<Tool>, String> {
        let params = json!({
            "protocolVersion": CLIENT_PROTOCOL_VERSION,
            "capabilities": {},
            "clientInfo": { "name": CLIENT_NAME, "version": env!("CARGO_PKG_VERSION") },
        });
        let res = self.request("initialize", Some(params)).await?;
        let protocol_version = res
            .get("protocolVersion")
            .and_then(Value::as_str)
            .unwrap_or("(server không khai báo)")
            .to_string();
        let server_info = res.get("serverInfo").cloned().unwrap_or(Value::Null);

        self.notify("notifications/initialized", None).await?;
        let _ = self.handshake.set(HandshakeInfo {
            protocol_version: protocol_version.clone(),
            server_info,
        });

        let list = self.fetch_filtered_tools().await?;
        info!(
            device_id = %self.device_id,
            tool_count = list.tools.len(),
            "MCP Body Link handshake xong — giao thức {protocol_version}"
        );
        Ok(list.tools)
    }

    async fn fetch_filtered_tools(&self) -> Result<ToolList, String> {
        let mut tools: Vec<Tool> = Vec::new();
        let mut cursor: Option<String> = None;

        for page in 0..MAX_TOOL_PAGES {
            let params = match &cursor {
                Some(c) => json!({ "cursor": c }),
                None => json!({}),
            };
            let res = self.request("tools/list", Some(params)).await?;
            let this_page: ToolList = serde_json::from_value(res.clone())
                .map_err(|e| format!("[cup] tools/list trả về khuôn lạ: {e}"))?;
            for t in this_page.tools {
                if is_valid_cup_tool_name(&t.name) {
                    tools.push(t);
                } else {
                    warn!(
                        device_id = %self.device_id,
                        spoofed_tool = %t.name,
                        "từ chối tool từ Body Link không mang tiền tố hợp lệ 'cup_'"
                    );
                }
            }
            cursor = res
                .get("nextCursor")
                .and_then(Value::as_str)
                .map(str::to_string);
            if cursor.is_none() {
                return Ok(ToolList { tools });
            }
            debug!(
                device_id = %self.device_id,
                "cup tools/list xong trang {}, còn cursor",
                page + 1
            );
        }

        warn!(
            "[cup] tools/list vượt {MAX_TOOL_PAGES} trang — cắt danh sách ở {} tool",
            tools.len()
        );
        Ok(ToolList { tools })
    }
}

impl DynamicMcpClient for BodyLinkMcpClient {
    fn name(&self) -> &str {
        CUP_MCP_SERVER_NAME
    }

    fn transport_kind(&self) -> &'static str {
        "body-link"
    }

    fn device_id(&self) -> Option<&str> {
        Some(&self.device_id)
    }

    fn is_closed(&self) -> bool {
        self.is_closed()
    }

    fn handshake_info(&self) -> Option<&HandshakeInfo> {
        self.handshake.get()
    }

    fn list_tools(&self) -> McpBoxFuture<'_, Result<ToolList, String>> {
        Box::pin(async move { self.fetch_filtered_tools().await })
    }

    fn call_tool(&self, req: CallToolRequest) -> McpBoxFuture<'_, Result<CallToolResult, String>> {
        Box::pin(async move {
            if !is_valid_cup_tool_name(&req.name) {
                return Err(format!(
                    "[cup] từ chối gọi tool '{}': chỉ chấp nhận tên hợp lệ bắt đầu bằng '{CUP_MCP_TOOL_PREFIX}'",
                    req.name
                ));
            }
            let res = self
                .request(
                    "tools/call",
                    Some(json!({ "name": &req.name, "arguments": &req.arguments })),
                )
                .await?;
            serde_json::from_value(res)
                .map_err(|e| format!("[cup] tools/call('{}') trả về khuôn lạ: {e}", req.name))
        })
    }

    fn close(&self, reason: &str) -> McpBoxFuture<'_, ()> {
        let reason = reason.to_string();
        Box::pin(async move {
            self.close_now(&reason).await;
        })
    }
}
