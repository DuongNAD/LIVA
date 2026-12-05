//! Các thông điệp có kiểu của Body Link v1 và hàm đóng/mở khung đầy đủ.

use std::fmt;

use bytes::{BufMut, Bytes, BytesMut};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::error::{CodecError, ErrorCode};
use crate::frame::{
    FrameType, MAX_MIC_IN_PAYLOAD_BYTES, MAX_SPEAKER_OUT_PAYLOAD_BYTES, PROTOCOL_VERSION_MAJOR,
    RawFrame,
};

/// Độ dài tối đa cho `device_id` trên dây dẫn và lưu trữ (ký tự/byte UTF-8).
pub const MAX_DEVICE_ID_LEN: usize = 64;

const PCM_I16_MAX_NEG: f32 = 32768.0;
const PCM_I16_MAX_POS: f32 = 32767.0;

fn is_valid_hex(raw: &str, exact_chars: Option<usize>) -> bool {
    if raw.is_empty() || !raw.len().is_multiple_of(2) {
        return false;
    }
    if let Some(expected) = exact_chars
        && raw.len() != expected
    {
        return false;
    }
    raw.bytes().all(|b| b.is_ascii_hexdigit())
}

fn validate_non_empty(op: FrameType, field: &str, val: &str) -> Result<(), CodecError> {
    if val.trim().is_empty() {
        return Err(CodecError::InvalidPayload {
            frame_type: op as u8,
            reason: format!("trường '{field}' không được rỗng"),
        });
    }
    Ok(())
}

/// Kiểm tra hợp lệ `device_id`: không rỗng, không vượt `MAX_DEVICE_ID_LEN` byte, không chứa ký tự điều khiển.
pub fn validate_device_id(val: &str) -> Result<(), &'static str> {
    if val.trim().is_empty() {
        return Err("trường 'device_id' không được rỗng");
    }
    if val.len() > MAX_DEVICE_ID_LEN {
        return Err("trường 'device_id' vượt quá độ dài tối đa 64 byte");
    }
    if val.chars().any(char::is_control) {
        return Err("trường 'device_id' không được chứa ký tự điều khiển");
    }
    Ok(())
}

fn validate_frame_device_id(op: FrameType, val: &str) -> Result<(), CodecError> {
    validate_device_id(val).map_err(|reason| CodecError::InvalidPayload {
        frame_type: op as u8,
        reason: reason.to_string(),
    })
}

/// Chuyển PCM `i16 LE` chuẩn Body Link v1 sang `f32` chuẩn `liva-native-core`.
pub fn pcm_i16_to_f32(samples: &[i16]) -> Vec<f32> {
    samples
        .iter()
        .map(|&s| f32::from(s) / PCM_I16_MAX_NEG)
        .collect()
}

/// Chuyển PCM `f32` `[-1.0, 1.0]` sang `i16 LE` có bão hoà an toàn.
pub fn pcm_f32_to_i16(samples: &[f32]) -> Vec<i16> {
    samples
        .iter()
        .map(|&s| {
            let clamped = if s.is_finite() {
                s.clamp(-1.0, 1.0)
            } else {
                0.0
            };
            if clamped < 0.0 {
                (clamped * PCM_I16_MAX_NEG).round() as i16
            } else {
                (clamped * PCM_I16_MAX_POS).round() as i16
            }
        })
        .collect()
}

/// `0x01 MIC_IN`: luồng micro 16 kHz mono `i16 LE` từ Cốc tới LIVA.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MicIn {
    pub timestamp_ms: u64,
    pub samples: Vec<i16>,
}

impl MicIn {
    pub fn validate(&self) -> Result<(), CodecError> {
        let op = FrameType::MicIn as u8;
        if self.samples.is_empty() {
            return Err(CodecError::InvalidPayloadLength {
                frame_type: op,
                expected: ">= 10 byte (>= 1 mẫu i16)",
                actual: 8,
            });
        }
        let byte_len = 8usize.saturating_add(self.samples.len().saturating_mul(2));
        if byte_len > MAX_MIC_IN_PAYLOAD_BYTES {
            return Err(CodecError::PayloadTooLarge {
                frame_type: Some(op),
                len: byte_len,
                max: MAX_MIC_IN_PAYLOAD_BYTES,
            });
        }
        Ok(())
    }

    fn encode_payload(&self) -> Result<Bytes, CodecError> {
        self.validate()?;
        let mut buf = BytesMut::with_capacity(8 + self.samples.len() * 2);
        buf.put_u64_le(self.timestamp_ms);
        for &sample in &self.samples {
            buf.put_i16_le(sample);
        }
        Ok(buf.freeze())
    }

    fn decode_payload(payload: &[u8]) -> Result<Self, CodecError> {
        let op = FrameType::MicIn as u8;
        if payload.len() < 10 || !(payload.len() - 8).is_multiple_of(2) {
            return Err(CodecError::InvalidPayloadLength {
                frame_type: op,
                expected: "8 + 2*N (N >= 1)",
                actual: payload.len(),
            });
        }
        if payload.len() > MAX_MIC_IN_PAYLOAD_BYTES {
            return Err(CodecError::PayloadTooLarge {
                frame_type: Some(op),
                len: payload.len(),
                max: MAX_MIC_IN_PAYLOAD_BYTES,
            });
        }
        let timestamp_ms = u64::from_le_bytes([
            payload[0], payload[1], payload[2], payload[3], payload[4], payload[5], payload[6],
            payload[7],
        ]);
        let samples = payload[8..]
            .chunks_exact(2)
            .map(|c| i16::from_le_bytes([c[0], c[1]]))
            .collect();
        Ok(Self {
            timestamp_ms,
            samples,
        })
    }
}

/// `0x02 SPEAKER_OUT`: âm thanh TTS mono `i16 LE` từ LIVA ra loa Cốc.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpeakerOut {
    pub turn_epoch: u32,
    pub chunk_seq: u32,
    pub sample_rate: u32,
    pub samples: Vec<i16>,
}

impl SpeakerOut {
    pub fn validate(&self) -> Result<(), CodecError> {
        let op = FrameType::SpeakerOut as u8;
        if self.sample_rate == 0 {
            return Err(CodecError::InvalidPayload {
                frame_type: op,
                reason: "sample_rate phải > 0".to_string(),
            });
        }
        if self.samples.is_empty() {
            return Err(CodecError::InvalidPayloadLength {
                frame_type: op,
                expected: ">= 14 byte (>= 1 mẫu i16)",
                actual: 12,
            });
        }
        let byte_len = 12usize.saturating_add(self.samples.len().saturating_mul(2));
        if byte_len > MAX_SPEAKER_OUT_PAYLOAD_BYTES {
            return Err(CodecError::PayloadTooLarge {
                frame_type: Some(op),
                len: byte_len,
                max: MAX_SPEAKER_OUT_PAYLOAD_BYTES,
            });
        }
        Ok(())
    }

    fn encode_payload(&self) -> Result<Bytes, CodecError> {
        self.validate()?;
        let mut buf = BytesMut::with_capacity(12 + self.samples.len() * 2);
        buf.put_u32_le(self.turn_epoch);
        buf.put_u32_le(self.chunk_seq);
        buf.put_u32_le(self.sample_rate);
        for &sample in &self.samples {
            buf.put_i16_le(sample);
        }
        Ok(buf.freeze())
    }

    fn decode_payload(payload: &[u8]) -> Result<Self, CodecError> {
        let op = FrameType::SpeakerOut as u8;
        if payload.len() < 14 || !(payload.len() - 12).is_multiple_of(2) {
            return Err(CodecError::InvalidPayloadLength {
                frame_type: op,
                expected: "12 + 2*N (N >= 1)",
                actual: payload.len(),
            });
        }
        if payload.len() > MAX_SPEAKER_OUT_PAYLOAD_BYTES {
            return Err(CodecError::PayloadTooLarge {
                frame_type: Some(op),
                len: payload.len(),
                max: MAX_SPEAKER_OUT_PAYLOAD_BYTES,
            });
        }
        let turn_epoch = u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]);
        let chunk_seq = u32::from_le_bytes([payload[4], payload[5], payload[6], payload[7]]);
        let sample_rate = u32::from_le_bytes([payload[8], payload[9], payload[10], payload[11]]);
        let samples = payload[12..]
            .chunks_exact(2)
            .map(|c| i16::from_le_bytes([c[0], c[1]]))
            .collect();
        let out = Self {
            turn_epoch,
            chunk_seq,
            sample_rate,
            samples,
        };
        out.validate()?;
        Ok(out)
    }
}

/// Lý do ngắt lời / huỷ phát trong khung `FLUSH`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum FlushReason {
    BargeIn = 0,
    UserStop = 1,
    TurnSuperseded = 2,
    Error = 3,
}

impl TryFrom<u8> for FlushReason {
    type Error = CodecError;

    fn try_from(value: u8) -> Result<Self, CodecError> {
        match value {
            0 => Ok(Self::BargeIn),
            1 => Ok(Self::UserStop),
            2 => Ok(Self::TurnSuperseded),
            3 => Ok(Self::Error),
            other => Err(CodecError::InvalidPayload {
                frame_type: FrameType::Flush as u8,
                reason: format!("mã reason của FLUSH không hợp lệ: {other}"),
            }),
        }
    }
}

/// `0x03 FLUSH`: huỷ phát mọi gói có `turn_epoch < min_turn_epoch`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Flush {
    pub min_turn_epoch: u32,
    pub reason: FlushReason,
}

impl Flush {
    fn encode_payload(self) -> Bytes {
        let mut buf = BytesMut::with_capacity(5);
        buf.put_u32_le(self.min_turn_epoch);
        buf.put_u8(self.reason as u8);
        buf.freeze()
    }

    fn decode_payload(payload: &[u8]) -> Result<Self, CodecError> {
        let op = FrameType::Flush as u8;
        if payload.len() != 5 {
            return Err(CodecError::InvalidPayloadLength {
                frame_type: op,
                expected: "5",
                actual: payload.len(),
            });
        }
        let min_turn_epoch = u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]);
        let reason = FlushReason::try_from(payload[4])?;
        Ok(Self {
            min_turn_epoch,
            reason,
        })
    }
}

/// `0x04 ACK_PLAYING`: xác nhận phần cứng đã phát xong chunk `played_seq_id`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AckPlaying {
    pub turn_epoch: u32,
    pub played_seq_id: u32,
}

impl AckPlaying {
    fn encode_payload(self) -> Bytes {
        let mut buf = BytesMut::with_capacity(8);
        buf.put_u32_le(self.turn_epoch);
        buf.put_u32_le(self.played_seq_id);
        buf.freeze()
    }

    fn decode_payload(payload: &[u8]) -> Result<Self, CodecError> {
        let op = FrameType::AckPlaying as u8;
        if payload.len() != 8 {
            return Err(CodecError::InvalidPayloadLength {
                frame_type: op,
                expected: "8",
                actual: payload.len(),
            });
        }
        Ok(Self {
            turn_epoch: u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]),
            played_seq_id: u32::from_le_bytes([payload[4], payload[5], payload[6], payload[7]]),
        })
    }
}

/// 6 nhãn khẩu hình VRM chuẩn của LIVA; nhãn lạ tự rơi về `Nil`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum VisemeKind {
    Aa,
    Ee,
    Ih,
    Oh,
    Ou,
    Nil,
}

impl<'de> Deserialize<'de> for VisemeKind {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        Ok(match raw.as_str() {
            "aa" => Self::Aa,
            "ee" => Self::Ee,
            "ih" => Self::Ih,
            "oh" => Self::Oh,
            "ou" => Self::Ou,
            _ => Self::Nil,
        })
    }
}

/// Một mốc khẩu hình theo thời gian `t_ms` tính từ mẫu PCM đầu tiên của `base_seq_id`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct VisemeCue {
    pub v: VisemeKind,
    pub t_ms: u64,
}

/// `0x06 VISEME`: timeline khẩu hình đi trước `SPEAKER_OUT`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Viseme {
    pub turn_epoch: u32,
    pub base_seq_id: u32,
    pub visemes: Vec<VisemeCue>,
}

impl Viseme {
    pub fn validate(&self) -> Result<(), CodecError> {
        let op = FrameType::Viseme as u8;
        if self.visemes.is_empty() {
            return Err(CodecError::InvalidPayload {
                frame_type: op,
                reason: "danh sách visemes không được rỗng".to_string(),
            });
        }
        if self.visemes[0].t_ms != 0 {
            return Err(CodecError::InvalidPayload {
                frame_type: op,
                reason: "mốc đầu tiên trong visemes phải có t_ms = 0".to_string(),
            });
        }
        for pair in self.visemes.windows(2) {
            if pair[1].t_ms <= pair[0].t_ms {
                return Err(CodecError::InvalidPayload {
                    frame_type: op,
                    reason: format!(
                        "t_ms trong visemes phải tăng ngặt ({} <= {})",
                        pair[1].t_ms, pair[0].t_ms
                    ),
                });
            }
        }
        Ok(())
    }
}

/// `0x10 HELLO`: khung mở phiên đầu tiên sau TLS 1.3 (`Debug` che `auth_token` để chống rò log).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    pub protocol_major: u8,
    pub protocol_minor: u16,
    pub device_id: String,
    pub device_name: String,
    pub auth_token: String,
    #[serde(default)]
    pub capabilities: Vec<String>,
}

impl fmt::Debug for Hello {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Hello")
            .field("protocol_major", &self.protocol_major)
            .field("protocol_minor", &self.protocol_minor)
            .field("device_id", &self.device_id)
            .field("device_name", &self.device_name)
            .field("auth_token", &"[REDACTED]")
            .field("capabilities", &self.capabilities)
            .finish()
    }
}

impl Hello {
    pub fn validate(&self) -> Result<(), CodecError> {
        let op = FrameType::Hello;
        if self.protocol_major != PROTOCOL_VERSION_MAJOR {
            return Err(CodecError::UnsupportedVersion(self.protocol_major));
        }
        validate_frame_device_id(op, &self.device_id)
    }
}

/// `0x11 HELLO_ACK`: LIVA xác nhận phiên làm việc và thông số vận hành.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HelloAck {
    pub protocol_major: u8,
    pub protocol_minor: u16,
    pub server_id: String,
    pub heartbeat_interval_ms: u64,
    pub max_payload_bytes: u32,
    #[serde(default)]
    pub capabilities: Vec<String>,
}

impl HelloAck {
    pub fn validate(&self) -> Result<(), CodecError> {
        let op = FrameType::HelloAck;
        if self.protocol_major != PROTOCOL_VERSION_MAJOR {
            return Err(CodecError::UnsupportedVersion(self.protocol_major));
        }
        validate_non_empty(op, "server_id", &self.server_id)?;
        if self.heartbeat_interval_ms == 0 || self.max_payload_bytes == 0 {
            return Err(CodecError::InvalidPayload {
                frame_type: op as u8,
                reason: "heartbeat_interval_ms và max_payload_bytes phải > 0".to_string(),
            });
        }
        Ok(())
    }
}

/// `0x12 PING` / `0x13 PONG`: khung 16 byte `[nonce: u64 LE][timestamp_ms: u64 LE]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeartbeatPacket {
    pub nonce: u64,
    pub timestamp_ms: u64,
}

impl HeartbeatPacket {
    fn encode_payload(self) -> Bytes {
        let mut buf = BytesMut::with_capacity(16);
        buf.put_u64_le(self.nonce);
        buf.put_u64_le(self.timestamp_ms);
        buf.freeze()
    }

    fn decode_payload(op: FrameType, payload: &[u8]) -> Result<Self, CodecError> {
        if payload.len() != 16 {
            return Err(CodecError::InvalidPayloadLength {
                frame_type: op as u8,
                expected: "16",
                actual: payload.len(),
            });
        }
        Ok(Self {
            nonce: u64::from_le_bytes([
                payload[0], payload[1], payload[2], payload[3], payload[4], payload[5], payload[6],
                payload[7],
            ]),
            timestamp_ms: u64::from_le_bytes([
                payload[8],
                payload[9],
                payload[10],
                payload[11],
                payload[12],
                payload[13],
                payload[14],
                payload[15],
            ]),
        })
    }
}

/// `0x14 ERROR`: thông báo lỗi có cấu trúc.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorPayload {
    pub code: ErrorCode,
    pub message: String,
    pub fatal: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ref_seq_id: Option<u32>,
}

/// `0x15 PAIR_START`: vòng 1 SPAKE2 (Cốc → LIVA).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairStart {
    pub protocol_major: u8,
    pub device_id: String,
    pub device_name: String,
    pub spake_msg_a: String,
}

impl PairStart {
    pub fn validate(&self) -> Result<(), CodecError> {
        let op = FrameType::PairStart;
        if self.protocol_major != PROTOCOL_VERSION_MAJOR {
            return Err(CodecError::UnsupportedVersion(self.protocol_major));
        }
        validate_frame_device_id(op, &self.device_id)?;
        if !is_valid_hex(&self.spake_msg_a, None) {
            return Err(CodecError::InvalidPayload {
                frame_type: op as u8,
                reason: "spake_msg_a phải là chuỗi hex chẵn khác rỗng".to_string(),
            });
        }
        Ok(())
    }
}

/// `0x16 PAIR_CHALLENGE`: phản hồi SPAKE2 vòng 1 (LIVA → Cốc).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairChallenge {
    pub spake_msg_b: String,
}

impl PairChallenge {
    pub fn validate(&self) -> Result<(), CodecError> {
        let op = FrameType::PairChallenge as u8;
        if !is_valid_hex(&self.spake_msg_b, None) {
            return Err(CodecError::InvalidPayload {
                frame_type: op,
                reason: "spake_msg_b phải là chuỗi hex chẵn khác rỗng".to_string(),
            });
        }
        Ok(())
    }
}

/// `0x17 PAIR_CONFIRM`: chứng minh khoá phiên SPAKE2 từ phía Cốc.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairConfirm {
    pub client_confirm: String,
}

impl PairConfirm {
    pub fn validate(&self) -> Result<(), CodecError> {
        let op = FrameType::PairConfirm as u8;
        if !is_valid_hex(&self.client_confirm, Some(64)) {
            return Err(CodecError::InvalidPayload {
                frame_type: op,
                reason: "client_confirm phải là 64 ký tự hex (HMAC-SHA256)".to_string(),
            });
        }
        Ok(())
    }
}

/// `0x18 PAIR_RESULT`: kết quả ghép đôi & cấp `device_token` (`Debug` che `device_token` để chống rò log).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairResult {
    pub accepted: bool,
    pub device_id: String,
    pub device_token: String,
    pub pinned_cert_sha256: String,
    pub server_confirm: String,
}

impl fmt::Debug for PairResult {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PairResult")
            .field("accepted", &self.accepted)
            .field("device_id", &self.device_id)
            .field("device_token", &"[REDACTED]")
            .field("pinned_cert_sha256", &self.pinned_cert_sha256)
            .field("server_confirm", &self.server_confirm)
            .finish()
    }
}

impl PairResult {
    pub fn validate(&self) -> Result<(), CodecError> {
        let op = FrameType::PairResult;
        if !is_valid_hex(&self.pinned_cert_sha256, Some(64)) {
            return Err(CodecError::InvalidPayload {
                frame_type: op as u8,
                reason: "pinned_cert_sha256 phải là 64 ký tự hex (SHA-256)".to_string(),
            });
        }
        if !is_valid_hex(&self.server_confirm, Some(64)) {
            return Err(CodecError::InvalidPayload {
                frame_type: op as u8,
                reason: "server_confirm phải là 64 ký tự hex (HMAC-SHA256)".to_string(),
            });
        }
        if self.accepted {
            validate_frame_device_id(op, &self.device_id)?;
            if !is_valid_hex(&self.device_token, Some(64)) {
                return Err(CodecError::InvalidPayload {
                    frame_type: op as u8,
                    reason: "device_token phải là 64 ký tự hex (256-bit)".to_string(),
                });
            }
        }
        Ok(())
    }
}

/// Trạng thái pipeline nghe / nghĩ / nói ánh xạ từ `PipelineState`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BrainState {
    Idle,
    Listening,
    Thinking,
    Speaking,
    Interrupted,
}

/// `0x20 STATE`: cập nhật trạng thái hoạt động của LIVA tới Cốc.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatePayload {
    pub state: BrainState,
    pub turn_epoch: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// Trạng thái có người / rời đi từ cảm biến trên cốc.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PresenceState {
    Present,
    Away,
}

/// Nguồn cảm biến phát hiện hiện diện.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PresenceSource {
    Mmwave,
    Pir,
    Vision,
    Manual,
}

/// `0x21 PRESENCE`: sự kiện hiện diện (`QD-BODYLINK` Q3: không tự kích LLM).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PresencePayload {
    pub state: PresenceState,
    pub source: PresenceSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence: Option<f32>,
    pub timestamp_ms: u64,
}

impl PresencePayload {
    pub fn validate(&self) -> Result<(), CodecError> {
        let op = FrameType::Presence as u8;
        if let Some(c) = self.confidence
            && (!c.is_finite() || !(0.0..=1.0).contains(&c))
        {
            return Err(CodecError::InvalidPayload {
                frame_type: op,
                reason: "confidence phải nằm trong khoảng [0.0, 1.0]".to_string(),
            });
        }
        Ok(())
    }
}

/// `0x22 MIC_STATUS`: trạng thái tắt mic phần cứng từ Cốc báo về LIVA (chỉ 1 chiều Cốc → LIVA, M38).
///
/// Lõi chỉ hiển thị trạng thái này và không có bất kỳ lệnh nào điều khiển ngược mic của cốc.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MicStatusPayload {
    pub mic_muted: bool,
    /// Số thứ tự tăng đơn điệu (`>= 1`) để lõi loại bỏ bản tin cũ hoặc trùng lặp.
    pub seq: u64,
}

impl MicStatusPayload {
    pub fn validate(&self) -> Result<(), CodecError> {
        if self.seq == 0 {
            return Err(CodecError::InvalidPayload {
                frame_type: FrameType::MicStatus as u8,
                reason: "seq trong MIC_STATUS phải >= 1".to_string(),
            });
        }
        Ok(())
    }
}

/// `0x30 MCP_MESSAGE`: một bản tin JSON-RPC 2.0 đơn (không dùng batch array ở v1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpMessage {
    pub payload: Value,
}

impl McpMessage {
    pub fn validate(&self) -> Result<(), CodecError> {
        let op = FrameType::McpMessage as u8;
        if !self.payload.is_object() {
            return Err(CodecError::InvalidPayload {
                frame_type: op,
                reason: "MCP_MESSAGE v1 chỉ nhận JSON-RPC 2.0 object đơn (không nhận array)"
                    .to_string(),
            });
        }
        if self.payload.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
            return Err(CodecError::InvalidPayload {
                frame_type: op,
                reason: "thiếu trường jsonrpc=\"2.0\"".to_string(),
            });
        }
        Ok(())
    }
}

/// Toàn bộ thông điệp có kiểu của Body Link v1.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum BodyLinkMessage {
    MicIn(MicIn),
    SpeakerOut(SpeakerOut),
    Flush(Flush),
    AckPlaying(AckPlaying),
    Viseme(Viseme),
    Hello(Hello),
    HelloAck(HelloAck),
    Ping(HeartbeatPacket),
    Pong(HeartbeatPacket),
    Error(ErrorPayload),
    PairStart(PairStart),
    PairChallenge(PairChallenge),
    PairConfirm(PairConfirm),
    PairResult(PairResult),
    State(StatePayload),
    Presence(PresencePayload),
    MicStatus(MicStatusPayload),
    McpMessage(McpMessage),
}

/// Khung đã giải mã đầy đủ kèm `seq_id`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Envelope {
    pub seq_id: u32,
    pub message: BodyLinkMessage,
}

fn encode_json_payload<T: Serialize>(op: FrameType, value: &T) -> Result<Bytes, CodecError> {
    let bytes = serde_json::to_vec(value).map_err(|e| CodecError::InvalidJson {
        frame_type: op as u8,
        reason: e.to_string(),
    })?;
    Ok(Bytes::from(bytes))
}

fn decode_json_payload<T: for<'de> Deserialize<'de>>(
    op: FrameType,
    payload: &[u8],
) -> Result<T, CodecError> {
    serde_json::from_slice(payload).map_err(|e| CodecError::InvalidJson {
        frame_type: op as u8,
        reason: e.to_string(),
    })
}

impl BodyLinkMessage {
    /// Lấy opcode tương ứng.
    pub const fn frame_type(&self) -> FrameType {
        match self {
            Self::MicIn(_) => FrameType::MicIn,
            Self::SpeakerOut(_) => FrameType::SpeakerOut,
            Self::Flush(_) => FrameType::Flush,
            Self::AckPlaying(_) => FrameType::AckPlaying,
            Self::Viseme(_) => FrameType::Viseme,
            Self::Hello(_) => FrameType::Hello,
            Self::HelloAck(_) => FrameType::HelloAck,
            Self::Ping(_) => FrameType::Ping,
            Self::Pong(_) => FrameType::Pong,
            Self::Error(_) => FrameType::Error,
            Self::PairStart(_) => FrameType::PairStart,
            Self::PairChallenge(_) => FrameType::PairChallenge,
            Self::PairConfirm(_) => FrameType::PairConfirm,
            Self::PairResult(_) => FrameType::PairResult,
            Self::State(_) => FrameType::State,
            Self::Presence(_) => FrameType::Presence,
            Self::MicStatus(_) => FrameType::MicStatus,
            Self::McpMessage(_) => FrameType::McpMessage,
        }
    }

    /// Đóng thành [`RawFrame`] v1, kiểm tra đầy đủ ràng buộc hợp lệ.
    pub fn to_raw(&self, seq_id: u32) -> Result<RawFrame, CodecError> {
        let payload = match self {
            Self::MicIn(m) => m.encode_payload()?,
            Self::SpeakerOut(m) => m.encode_payload()?,
            Self::Flush(m) => m.encode_payload(),
            Self::AckPlaying(m) => m.encode_payload(),
            Self::Viseme(m) => {
                m.validate()?;
                encode_json_payload(FrameType::Viseme, m)?
            }
            Self::Hello(m) => {
                m.validate()?;
                encode_json_payload(FrameType::Hello, m)?
            }
            Self::HelloAck(m) => {
                m.validate()?;
                encode_json_payload(FrameType::HelloAck, m)?
            }
            Self::Ping(m) => m.encode_payload(),
            Self::Pong(m) => m.encode_payload(),
            Self::Error(m) => encode_json_payload(FrameType::Error, m)?,
            Self::PairStart(m) => {
                m.validate()?;
                encode_json_payload(FrameType::PairStart, m)?
            }
            Self::PairChallenge(m) => {
                m.validate()?;
                encode_json_payload(FrameType::PairChallenge, m)?
            }
            Self::PairConfirm(m) => {
                m.validate()?;
                encode_json_payload(FrameType::PairConfirm, m)?
            }
            Self::PairResult(m) => {
                m.validate()?;
                encode_json_payload(FrameType::PairResult, m)?
            }
            Self::State(m) => encode_json_payload(FrameType::State, m)?,
            Self::Presence(m) => {
                m.validate()?;
                encode_json_payload(FrameType::Presence, m)?
            }
            Self::MicStatus(m) => {
                m.validate()?;
                encode_json_payload(FrameType::MicStatus, m)?
            }
            Self::McpMessage(m) => {
                m.validate()?;
                encode_json_payload(FrameType::McpMessage, &m.payload)?
            }
        };
        Ok(RawFrame::new(self.frame_type(), seq_id, payload))
    }

    /// Giải mã từ một [`RawFrame`] đã qua kiểm tra header.
    pub fn from_raw(raw: &RawFrame) -> Result<Self, CodecError> {
        if raw.version != PROTOCOL_VERSION_MAJOR {
            return Err(CodecError::UnsupportedVersion(raw.version));
        }
        if raw.flags != 0 {
            return Err(CodecError::NonZeroFlags(raw.flags));
        }
        let payload = &raw.payload[..];
        match raw.frame_type {
            FrameType::MicIn => Ok(Self::MicIn(MicIn::decode_payload(payload)?)),
            FrameType::SpeakerOut => Ok(Self::SpeakerOut(SpeakerOut::decode_payload(payload)?)),
            FrameType::Flush => Ok(Self::Flush(Flush::decode_payload(payload)?)),
            FrameType::AckPlaying => Ok(Self::AckPlaying(AckPlaying::decode_payload(payload)?)),
            FrameType::Viseme => {
                let v: Viseme = decode_json_payload(FrameType::Viseme, payload)?;
                v.validate()?;
                Ok(Self::Viseme(v))
            }
            FrameType::Hello => {
                let h: Hello = decode_json_payload(FrameType::Hello, payload)?;
                h.validate()?;
                Ok(Self::Hello(h))
            }
            FrameType::HelloAck => {
                let h: HelloAck = decode_json_payload(FrameType::HelloAck, payload)?;
                h.validate()?;
                Ok(Self::HelloAck(h))
            }
            FrameType::Ping => Ok(Self::Ping(HeartbeatPacket::decode_payload(
                FrameType::Ping,
                payload,
            )?)),
            FrameType::Pong => Ok(Self::Pong(HeartbeatPacket::decode_payload(
                FrameType::Pong,
                payload,
            )?)),
            FrameType::Error => Ok(Self::Error(decode_json_payload(FrameType::Error, payload)?)),
            FrameType::PairStart => {
                let p: PairStart = decode_json_payload(FrameType::PairStart, payload)?;
                p.validate()?;
                Ok(Self::PairStart(p))
            }
            FrameType::PairChallenge => {
                let p: PairChallenge = decode_json_payload(FrameType::PairChallenge, payload)?;
                p.validate()?;
                Ok(Self::PairChallenge(p))
            }
            FrameType::PairConfirm => {
                let p: PairConfirm = decode_json_payload(FrameType::PairConfirm, payload)?;
                p.validate()?;
                Ok(Self::PairConfirm(p))
            }
            FrameType::PairResult => {
                let p: PairResult = decode_json_payload(FrameType::PairResult, payload)?;
                p.validate()?;
                Ok(Self::PairResult(p))
            }
            FrameType::State => Ok(Self::State(decode_json_payload(FrameType::State, payload)?)),
            FrameType::Presence => {
                let p: PresencePayload = decode_json_payload(FrameType::Presence, payload)?;
                p.validate()?;
                Ok(Self::Presence(p))
            }
            FrameType::MicStatus => {
                let m: MicStatusPayload = decode_json_payload(FrameType::MicStatus, payload)?;
                m.validate()?;
                Ok(Self::MicStatus(m))
            }
            FrameType::McpMessage => {
                let val: Value = decode_json_payload(FrameType::McpMessage, payload)?;
                let msg = McpMessage { payload: val };
                msg.validate()?;
                Ok(Self::McpMessage(msg))
            }
        }
    }
}

/// Mã hoá trọn gói một thông điệp thành byte trên dây (`12 + N` byte).
pub fn encode_envelope(seq_id: u32, message: &BodyLinkMessage) -> Result<Bytes, CodecError> {
    message.to_raw(seq_id)?.encode()
}

/// Giải mã trọn gói một thông điệp từ dòng byte `BytesMut`.
///
/// Trả `Ok(None)` và **không tiêu thụ buffer** nếu khung chưa đủ.
pub fn decode_envelope(src: &mut BytesMut) -> Result<Option<Envelope>, CodecError> {
    let Some(raw) = RawFrame::decode(src)? else {
        return Ok(None);
    };
    let seq_id = raw.seq_id;
    let message = BodyLinkMessage::from_raw(&raw)?;
    Ok(Some(Envelope { seq_id, message }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hello_and_pair_result_debug_redact_tokens() {
        let secret_auth = "ab".repeat(32);
        let secret_device = "cd".repeat(32);

        let hello = Hello {
            protocol_major: PROTOCOL_VERSION_MAJOR,
            protocol_minor: 0,
            device_id: "cup-debug-1".to_string(),
            device_name: "Debug Cup".to_string(),
            auth_token: secret_auth.clone(),
            capabilities: vec!["audio_v1".to_string()],
        };
        let hello_dbg = format!("{hello:?}");
        assert!(hello_dbg.contains("[REDACTED]"), "{hello_dbg}");
        assert!(!hello_dbg.contains(&secret_auth), "{hello_dbg}");

        let msg_hello_dbg = format!("{:?}", BodyLinkMessage::Hello(hello));
        assert!(msg_hello_dbg.contains("[REDACTED]"), "{msg_hello_dbg}");
        assert!(!msg_hello_dbg.contains(&secret_auth), "{msg_hello_dbg}");

        let pair_res = PairResult {
            accepted: true,
            device_id: "cup-debug-1".to_string(),
            device_token: secret_device.clone(),
            pinned_cert_sha256: "11".repeat(32),
            server_confirm: "22".repeat(32),
        };
        let pair_dbg = format!("{pair_res:?}");
        assert!(pair_dbg.contains("[REDACTED]"), "{pair_dbg}");
        assert!(!pair_dbg.contains(&secret_device), "{pair_dbg}");

        let msg_pair_dbg = format!("{:?}", BodyLinkMessage::PairResult(pair_res));
        assert!(msg_pair_dbg.contains("[REDACTED]"), "{msg_pair_dbg}");
        assert!(!msg_pair_dbg.contains(&secret_device), "{msg_pair_dbg}");
    }

    #[test]
    fn device_id_length_boundary_enforced() {
        let max_id = "c".repeat(MAX_DEVICE_ID_LEN);
        let over_id = "c".repeat(MAX_DEVICE_ID_LEN + 1);
        let ctrl_id = "cup-ctrl\n1".to_string();

        let hello_ok = Hello {
            protocol_major: PROTOCOL_VERSION_MAJOR,
            protocol_minor: 0,
            device_id: max_id.clone(),
            device_name: "Cup".to_string(),
            auth_token: "aa".repeat(32),
            capabilities: Vec::new(),
        };
        assert!(hello_ok.validate().is_ok());

        for bad_id in [&over_id, &ctrl_id, &"   ".to_string()] {
            let hello_bad = Hello {
                device_id: bad_id.clone(),
                ..hello_ok.clone()
            };
            assert!(matches!(
                hello_bad.validate(),
                Err(CodecError::InvalidPayload { .. })
            ));

            let start_bad = PairStart {
                protocol_major: PROTOCOL_VERSION_MAJOR,
                device_id: bad_id.clone(),
                device_name: "Cup".to_string(),
                spake_msg_a: "aa".repeat(32),
            };
            assert!(matches!(
                start_bad.validate(),
                Err(CodecError::InvalidPayload { .. })
            ));

            let res_bad = PairResult {
                accepted: true,
                device_id: bad_id.clone(),
                device_token: "bb".repeat(32),
                pinned_cert_sha256: "11".repeat(32),
                server_confirm: "22".repeat(32),
            };
            assert!(matches!(
                res_bad.validate(),
                Err(CodecError::InvalidPayload { .. })
            ));
        }
    }
}
