//! Hợp đồng khung nhị phân Body Link v1, kênh điều khiển JSON và hằng số WebSocket cục bộ.

use std::fmt;

use bytes::BytesMut;
use liva_body_link::{
    FrameType, HEADER_BYTES, MAX_PAYLOAD_BYTES, PROTOCOL_VERSION_MAJOR, RawFrame,
};
use serde::{Deserialize, Serialize};

use crate::error::BridgeError;

/// Subprotocol WebSocket chuẩn giữa `cup.html` và `liva-cup-bridge` (`QD-CUP-CLIENT`).
pub const WS_SUBPROTOCOL: &str = "liva-cup-v1";

/// Tiền tố subprotocol mang token phiên trong bắt tay WebSocket Phương án A.
///
/// Server chỉ được trả lại [`WS_SUBPROTOCOL`], tuyệt đối không phản hồi tiền tố này.
pub const WS_TOKEN_PREFIX: &str = "liva-token.";

/// Đường dẫn WebSocket chuẩn cho trang web trên cốc.
pub const WS_PATH: &str = "/ws";

/// Kích thước tối đa một khung nhị phân WebSocket (12 byte header + `MAX_PAYLOAD_BYTES`).
pub const MAX_WS_BINARY_FRAME_BYTES: usize = HEADER_BYTES + MAX_PAYLOAD_BYTES;

/// Kích thước tối đa một thông điệp điều khiển JSON trên WebSocket (16 KiB).
pub const MAX_CONTROL_TEXT_BYTES: usize = 16 * 1024;

/// Kích thước tối đa tệp tĩnh phục vụ cho bundle web trên cốc (64 MiB).
pub const MAX_STATIC_FILE_BYTES: u64 = 64 * 1024 * 1024;

/// Số client WebSocket cục bộ tối đa đồng thời theo mặc định.
pub const DEFAULT_MAX_LOCAL_CLIENTS: usize = 2;

/// Trạng thái kết nối chiều ra tới máy chủ LIVA.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionState {
    Unpaired,
    Connecting,
    Connected,
    Reconnecting,
    Pairing,
}

/// Thông điệp điều khiển JSON từ cầu nối gửi xuống trang web (`Bridge -> Web`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BridgeControlEvent {
    Status {
        connection: ConnectionState,
        paired: bool,
        server_host: Option<String>,
        server_port: Option<u16>,
        server_fp: Option<String>,
        attempt: u32,
        backoff_ms: u64,
        #[serde(default)]
        mic_muted: bool,
    },
    PairingResult {
        ok: bool,
        device_id: Option<String>,
        server_fp: Option<String>,
        error_code: Option<String>,
        message: Option<String>,
    },
    Error {
        code: String,
        message: String,
        fatal: bool,
    },
    /// Lệnh uỷ quyền MCP từ `liva-cup-bridge` xuống `cup.html` (`QD-D21-CUP-MCP` Phương án C).
    McpUiRequest {
        req_id: String,
        action: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        params: Option<serde_json::Value>,
    },
}

/// Lệnh điều khiển JSON từ trang web gửi lên cầu nối (`Web -> Bridge`).
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientControlCommand {
    GetStatus,
    PairBegin,
    PairSubmit {
        host: String,
        port: u16,
        code: String,
        #[serde(default)]
        server_fp: Option<String>,
    },
    PairCancel,
    Unpair,
    Reconnect,
    /// Hồi âm uỷ quyền MCP từ `cup.html` gửi trả `liva-cup-bridge` (`QD-D21-CUP-MCP` Phương án C).
    McpUiResponse {
        req_id: String,
        ok: bool,
        #[serde(default)]
        result: Option<serde_json::Value>,
        #[serde(default)]
        error: Option<String>,
        #[serde(default)]
        error_code: Option<String>,
    },
}

impl fmt::Debug for ClientControlCommand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::GetStatus => f.write_str("GetStatus"),
            Self::PairBegin => f.write_str("PairBegin"),
            Self::PairSubmit {
                host,
                port,
                code: _,
                server_fp,
            } => f
                .debug_struct("PairSubmit")
                .field("host", host)
                .field("port", port)
                .field("code", &"[REDACTED]")
                .field("server_fp", server_fp)
                .finish(),
            Self::PairCancel => f.write_str("PairCancel"),
            Self::Unpair => f.write_str("Unpair"),
            Self::Reconnect => f.write_str("Reconnect"),
            Self::McpUiResponse {
                req_id,
                ok,
                result,
                error: _,
                error_code,
            } => f
                .debug_struct("McpUiResponse")
                .field("req_id", req_id)
                .field("ok", ok)
                .field("error_code", error_code)
                .field("has_result", &result.is_some())
                .finish(),
        }
    }
}

/// Chỉ các loại khung mà trang web được phép gửi lên LIVA qua cầu nối (`QD-CUP-CLIENT`).
///
/// Kênh `McpMessage` (`0x30`) do chính `liva-cup-bridge` chủ quản (`QD-D21-CUP-MCP` Phương án C),
/// nên không cho phép trang web tự phát khung `MCP_MESSAGE` thô lên LIVA.
pub const fn is_allowed_web_to_liva(ft: FrameType) -> bool {
    matches!(
        ft,
        FrameType::MicIn | FrameType::AckPlaying | FrameType::Presence
    )
}

/// Chỉ các loại khung mà cầu nối chuyển tiếp từ LIVA xuống trang web.
///
/// `McpMessage` (`0x30`) được xử lý trực tiếp tại `CupMcpServer` của cầu nối.
pub const fn is_allowed_liva_to_web(ft: FrameType) -> bool {
    matches!(
        ft,
        FrameType::SpeakerOut
            | FrameType::Flush
            | FrameType::Viseme
            | FrameType::Error
            | FrameType::State
    )
}

/// Kiểm tra khung nhị phân Body Link v1 nguyên bản trước khi chuyển tiếp qua cầu nối.
///
/// Đảm bảo đúng `version = 1`, `flags = 0`, opcode nằm trong allowlist theo chiều tương ứng,
/// và độ dài buffer khớp chính xác `12 + payload_len` đồng thời không vượt trần của opcode.
pub fn validate_relay_frame(raw: &[u8], web_to_liva: bool) -> Result<FrameType, BridgeError> {
    if raw.len() < HEADER_BYTES {
        return Err(BridgeError::Codec(format!(
            "khung quá ngắn ({} byte < header {HEADER_BYTES} byte)",
            raw.len()
        )));
    }
    if raw.len() > MAX_WS_BINARY_FRAME_BYTES {
        return Err(BridgeError::Codec(format!(
            "khung vượt trần ({} > {MAX_WS_BINARY_FRAME_BYTES})",
            raw.len()
        )));
    }

    let version = raw[0];
    if version != PROTOCOL_VERSION_MAJOR {
        return Err(BridgeError::Codec(format!(
            "phiên bản Body Link không hỗ trợ: {version}"
        )));
    }
    let frame_type = FrameType::try_from(raw[1]).map_err(|e| BridgeError::Codec(e.to_string()))?;

    let allowed = if web_to_liva {
        is_allowed_web_to_liva(frame_type)
    } else {
        is_allowed_liva_to_web(frame_type)
    };
    if !allowed {
        return Err(BridgeError::Protocol(format!(
            "khung {:?} không được phép đi theo chiều {}",
            frame_type.as_str(),
            if web_to_liva {
                "web->liva"
            } else {
                "liva->web"
            }
        )));
    }

    let mut copy = BytesMut::from(raw);
    let decoded = RawFrame::decode(&mut copy)
        .map_err(|e| BridgeError::Codec(e.to_string()))?
        .ok_or_else(|| BridgeError::Codec("khung không đủ byte payload".to_string()))?;
    if !copy.is_empty() {
        return Err(BridgeError::Codec(format!(
            "dư {} byte sau kết thúc khung Body Link",
            copy.len()
        )));
    }
    Ok(decoded.frame_type)
}

#[cfg(test)]
mod tests {
    use bytes::Bytes;
    use liva_body_link::{BodyLinkMessage, HeartbeatPacket, encode_envelope};

    use super::*;

    #[test]
    fn allowlist_blocks_hello_and_pairing_from_web() {
        let hello_raw = RawFrame::new(FrameType::Hello, 1, Bytes::from_static(b"{}"))
            .encode()
            .expect("encode hello");
        let err = validate_relay_frame(&hello_raw, true).expect_err("Hello must be blocked");
        assert!(matches!(err, BridgeError::Protocol(_)));

        let pair_raw = RawFrame::new(FrameType::PairStart, 2, Bytes::from_static(b"{}"))
            .encode()
            .expect("encode pair_start");
        let err = validate_relay_frame(&pair_raw, true).expect_err("PairStart must be blocked");
        assert!(matches!(err, BridgeError::Protocol(_)));

        let ping_raw = encode_envelope(
            3,
            &BodyLinkMessage::Ping(HeartbeatPacket {
                nonce: 1,
                timestamp_ms: 10,
            }),
        )
        .expect("encode ping");
        let err = validate_relay_frame(&ping_raw, true).expect_err("Ping must be blocked");
        assert!(matches!(err, BridgeError::Protocol(_)));
    }

    #[test]
    fn allowlist_permits_mic_and_presence_from_web() {
        let mic_raw = RawFrame::new(FrameType::MicIn, 1, Bytes::from_static(&[0u8; 32]))
            .encode()
            .expect("encode mic");
        assert_eq!(
            validate_relay_frame(&mic_raw, true).expect("MicIn allowed"),
            FrameType::MicIn
        );

        let speaker_raw = RawFrame::new(FrameType::SpeakerOut, 4, Bytes::from_static(&[0u8; 32]))
            .encode()
            .expect("encode speaker");
        assert_eq!(
            validate_relay_frame(&speaker_raw, false).expect("SpeakerOut allowed downstream"),
            FrameType::SpeakerOut
        );
        assert!(validate_relay_frame(&speaker_raw, true).is_err());
    }

    #[test]
    fn client_command_debug_redacts_pairing_code() {
        let cmd = ClientControlCommand::PairSubmit {
            host: "192.168.1.50".to_string(),
            port: 9443,
            code: "482-915".to_string(),
            server_fp: None,
        };
        let rendered = format!("{cmd:?}");
        assert!(!rendered.contains("482-915"));
        assert!(!rendered.contains("482915"));
        assert!(rendered.contains("[REDACTED]"));
    }

    #[test]
    fn mcp_message_blocked_from_raw_relay_and_ui_control_roundtrips() {
        let mcp_raw = RawFrame::new(
            FrameType::McpMessage,
            9,
            Bytes::from_static(br#"{"jsonrpc":"2.0","id":"1","method":"ping"}"#),
        )
        .encode()
        .expect("encode mcp");
        assert!(validate_relay_frame(&mcp_raw, true).is_err());
        assert!(validate_relay_frame(&mcp_raw, false).is_err());

        let req = BridgeControlEvent::McpUiRequest {
            req_id: "r1".into(),
            action: "set_expression".into(),
            params: Some(serde_json::json!({ "emotion": "happy" })),
        };
        let req_json = serde_json::to_string(&req).unwrap();
        assert!(req_json.contains(r#""type":"mcp_ui_request""#));

        let resp_json = r#"{"type":"mcp_ui_response","req_id":"r1","ok":true,"result":{"data":"SECRET_BASE64"}}"#;
        let parsed: ClientControlCommand = serde_json::from_str(resp_json).unwrap();
        let dbg = format!("{parsed:?}");
        assert!(!dbg.contains("SECRET_BASE64"));
        assert!(dbg.contains("has_result: true"));
    }

    #[test]
    fn mic_status_blocked_from_web_relay_in_both_directions() {
        let mic_status_raw = RawFrame::new(
            FrameType::MicStatus,
            10,
            Bytes::from_static(br#"{"mic_muted":false,"seq":1}"#),
        )
        .encode()
        .expect("encode mic_status");
        assert!(
            validate_relay_frame(&mic_status_raw, true).is_err(),
            "trang web tuyệt đối không được tự phát khung MIC_STATUS giả mạo trạng thái phần cứng"
        );
        assert!(validate_relay_frame(&mic_status_raw, false).is_err());
    }
}
