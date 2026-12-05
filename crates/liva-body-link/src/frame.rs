//! Định dạng khung nhị phân 12 byte Little-Endian và hằng số dây dẫn Body Link v1.

use bytes::{Buf, BufMut, Bytes, BytesMut};

use crate::error::CodecError;

pub const PROTOCOL_VERSION_MAJOR: u8 = 1;
pub const PROTOCOL_VERSION_MINOR: u16 = 0;
pub const HEADER_BYTES: usize = 12;

pub const DEFAULT_PORT: u16 = 9443;
pub const DEFAULT_LOCAL_BRIDGE_PORT: u16 = 9444;
pub const DEFAULT_HEARTBEAT_INTERVAL_MS: u64 = 10_000;
pub const DEFAULT_PAIR_TTL_SECS: u64 = 120;
pub const MAX_PAIR_ATTEMPTS: u8 = 1;

pub const MAX_PAYLOAD_BYTES: usize = 262_144;
pub const MAX_MIC_IN_PAYLOAD_BYTES: usize = 65_536;
pub const MAX_SPEAKER_OUT_PAYLOAD_BYTES: usize = 131_072;

pub const ALPN_PROTOCOL: &[u8] = b"liva-body-link/1";

/// Khả năng mở rộng tương thích ngược trong `HELLO` / `HELLO_ACK` (đặc tả §3.3, M38):
/// khi cả hai phía đều quảng bá `"mic_status_v1"`, cầu nối gửi khung `0x22 MIC_STATUS`.
pub const CAPABILITY_MIC_STATUS: &str = "mic_status_v1";

/// Mã loại gói (`frame_type`) được Body Link v1 chấp nhận.
///
/// Giá trị `0x05` cố ý không nằm trong enum để đồng bộ vị trí với `OP_WAKE_PROBE`
/// trong `liva-native-core` nhưng vẫn bị từ chối ở v1 như opcode chưa dùng.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum FrameType {
    MicIn = 0x01,
    SpeakerOut = 0x02,
    Flush = 0x03,
    AckPlaying = 0x04,
    Viseme = 0x06,
    Hello = 0x10,
    HelloAck = 0x11,
    Ping = 0x12,
    Pong = 0x13,
    Error = 0x14,
    PairStart = 0x15,
    PairChallenge = 0x16,
    PairConfirm = 0x17,
    PairResult = 0x18,
    State = 0x20,
    Presence = 0x21,
    MicStatus = 0x22,
    McpMessage = 0x30,
}

impl FrameType {
    /// Mọi `FrameType` hợp lệ theo đúng thứ tự đặc tả.
    pub const ALL: [Self; 18] = [
        Self::MicIn,
        Self::SpeakerOut,
        Self::Flush,
        Self::AckPlaying,
        Self::Viseme,
        Self::Hello,
        Self::HelloAck,
        Self::Ping,
        Self::Pong,
        Self::Error,
        Self::PairStart,
        Self::PairChallenge,
        Self::PairConfirm,
        Self::PairResult,
        Self::State,
        Self::Presence,
        Self::MicStatus,
        Self::McpMessage,
    ];

    /// Tên chuẩn của opcode theo đặc tả để phục vụ log và fixture JSON.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::MicIn => "MIC_IN",
            Self::SpeakerOut => "SPEAKER_OUT",
            Self::Flush => "FLUSH",
            Self::AckPlaying => "ACK_PLAYING",
            Self::Viseme => "VISEME",
            Self::Hello => "HELLO",
            Self::HelloAck => "HELLO_ACK",
            Self::Ping => "PING",
            Self::Pong => "PONG",
            Self::Error => "ERROR",
            Self::PairStart => "PAIR_START",
            Self::PairChallenge => "PAIR_CHALLENGE",
            Self::PairConfirm => "PAIR_CONFIRM",
            Self::PairResult => "PAIR_RESULT",
            Self::State => "STATE",
            Self::Presence => "PRESENCE",
            Self::MicStatus => "MIC_STATUS",
            Self::McpMessage => "MCP_MESSAGE",
        }
    }

    /// Trần kích thước payload riêng cho từng loại gói (luôn `<= MAX_PAYLOAD_BYTES`).
    pub const fn max_payload_bytes(self) -> usize {
        match self {
            Self::MicIn => MAX_MIC_IN_PAYLOAD_BYTES,
            Self::SpeakerOut => MAX_SPEAKER_OUT_PAYLOAD_BYTES,
            Self::Flush => 5,
            Self::AckPlaying => 8,
            Self::Ping | Self::Pong => 16,
            _ => MAX_PAYLOAD_BYTES,
        }
    }
}

impl TryFrom<u8> for FrameType {
    type Error = CodecError;

    fn try_from(value: u8) -> Result<Self, CodecError> {
        match value {
            0x01 => Ok(Self::MicIn),
            0x02 => Ok(Self::SpeakerOut),
            0x03 => Ok(Self::Flush),
            0x04 => Ok(Self::AckPlaying),
            0x06 => Ok(Self::Viseme),
            0x10 => Ok(Self::Hello),
            0x11 => Ok(Self::HelloAck),
            0x12 => Ok(Self::Ping),
            0x13 => Ok(Self::Pong),
            0x14 => Ok(Self::Error),
            0x15 => Ok(Self::PairStart),
            0x16 => Ok(Self::PairChallenge),
            0x17 => Ok(Self::PairConfirm),
            0x18 => Ok(Self::PairResult),
            0x20 => Ok(Self::State),
            0x21 => Ok(Self::Presence),
            0x22 => Ok(Self::MicStatus),
            0x30 => Ok(Self::McpMessage),
            other => Err(CodecError::UnknownOpcode(other)),
        }
    }
}

/// Khung dây dẫn thô đã tách khỏi dòng byte TCP/TLS.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawFrame {
    pub version: u8,
    pub frame_type: FrameType,
    pub flags: u16,
    pub seq_id: u32,
    pub payload: Bytes,
}

impl RawFrame {
    /// Tạo `RawFrame` v1 (`version = 1`, `flags = 0`).
    pub fn new(frame_type: FrameType, seq_id: u32, payload: Bytes) -> Self {
        Self {
            version: PROTOCOL_VERSION_MAJOR,
            frame_type,
            flags: 0,
            seq_id,
            payload,
        }
    }

    /// Tuần tự hoá thành khối byte `12 + payload.len()`, kiểm header và trần trước khi ghi.
    pub fn encode(&self) -> Result<Bytes, CodecError> {
        if self.version != PROTOCOL_VERSION_MAJOR {
            return Err(CodecError::UnsupportedVersion(self.version));
        }
        if self.flags != 0 {
            return Err(CodecError::NonZeroFlags(self.flags));
        }
        let max = self.frame_type.max_payload_bytes();
        if self.payload.len() > max {
            return Err(CodecError::PayloadTooLarge {
                frame_type: Some(self.frame_type as u8),
                len: self.payload.len(),
                max,
            });
        }

        let mut buf = BytesMut::with_capacity(HEADER_BYTES + self.payload.len());
        buf.put_u8(self.version);
        buf.put_u8(self.frame_type as u8);
        buf.put_u16_le(self.flags);
        buf.put_u32_le(self.seq_id);
        buf.put_u32_le(self.payload.len() as u32);
        buf.put_slice(&self.payload);
        Ok(buf.freeze())
    }

    /// Giải mã một khung từ đầu `src`.
    ///
    /// Trả `Ok(None)` và **không tiêu thụ buffer** nếu chưa đủ header hoặc payload.
    /// Từ chối phiên bản, cờ lạ, opcode lạ và `payload_len` vượt trần trước khi cấp phát.
    pub fn decode(src: &mut BytesMut) -> Result<Option<Self>, CodecError> {
        if src.len() < HEADER_BYTES {
            return Ok(None);
        }

        let version = src[0];
        if version != PROTOCOL_VERSION_MAJOR {
            return Err(CodecError::UnsupportedVersion(version));
        }

        let frame_type = FrameType::try_from(src[1])?;

        let flags = u16::from_le_bytes([src[2], src[3]]);
        if flags != 0 {
            return Err(CodecError::NonZeroFlags(flags));
        }

        let seq_id = u32::from_le_bytes([src[4], src[5], src[6], src[7]]);
        let payload_len = u32::from_le_bytes([src[8], src[9], src[10], src[11]]) as usize;

        if payload_len > MAX_PAYLOAD_BYTES {
            return Err(CodecError::PayloadTooLarge {
                frame_type: Some(frame_type as u8),
                len: payload_len,
                max: MAX_PAYLOAD_BYTES,
            });
        }
        let max_for_type = frame_type.max_payload_bytes();
        if payload_len > max_for_type {
            return Err(CodecError::PayloadTooLarge {
                frame_type: Some(frame_type as u8),
                len: payload_len,
                max: max_for_type,
            });
        }

        if src.len() < HEADER_BYTES + payload_len {
            return Ok(None);
        }

        src.advance(HEADER_BYTES);
        let payload = src.split_to(payload_len).freeze();

        Ok(Some(Self {
            version,
            frame_type,
            flags,
            seq_id,
            payload,
        }))
    }
}
