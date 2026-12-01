//! Các kiểu lỗi của giao thức Body Link v1 và ranh giới hệ điều hành.

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Lỗi giải mã / kiểm hợp lệ khung nhị phân và payload ở tầng dây dẫn.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum CodecError {
    #[error("phiên bản giao thức không được hỗ trợ: {0} (chỉ nhận v1)")]
    UnsupportedVersion(u8),

    #[error("cờ khung không hợp lệ: 0x{0:04x} (v1 bắt buộc 0x0000)")]
    NonZeroFlags(u16),

    #[error("loại gói không xác định hoặc bị bảo lưu ở v1: 0x{0:02x}")]
    UnknownOpcode(u8),

    #[error("kích thước payload {len} vượt giới hạn {max} byte (frame_type={frame_type:?})")]
    PayloadTooLarge {
        frame_type: Option<u8>,
        len: usize,
        max: usize,
    },

    #[error(
        "độ dài payload không hợp lệ cho gói 0x{frame_type:02x}: cần {expected}, nhận {actual} byte"
    )]
    InvalidPayloadLength {
        frame_type: u8,
        expected: &'static str,
        actual: usize,
    },

    #[error("nội dung payload không hợp lệ cho gói 0x{frame_type:02x}: {reason}")]
    InvalidPayload { frame_type: u8, reason: String },

    #[error("JSON không hợp lệ cho gói 0x{frame_type:02x}: {reason}")]
    InvalidJson { frame_type: u8, reason: String },
}

/// Mã lỗi chuẩn trên dây trong khung `ERROR` (`0x14`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ErrorCode {
    ErrUnsupportedVersion,
    ErrInvalidFrame,
    ErrHandshakeRequired,
    ErrUnauthorized,
    ErrPairDisabled,
    ErrPairInvalid,
    ErrPairLocked,
    ErrDeviceBusy,
    ErrSessionSuperseded,
    ErrHeartbeatTimeout,
    ErrBackpressure,
    ErrInternal,
}

/// Lỗi tại ranh giới hệ điều hành (Luật 3 của kế hoạch `QD-CUP-P2`).
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum PlatformError {
    #[error("thao tác '{capability}' chưa hỗ trợ trên hệ điều hành '{os}'")]
    Unsupported {
        os: &'static str,
        capability: &'static str,
    },

    #[error("lỗi hệ điều hành: {0}")]
    Failed(String),
}
