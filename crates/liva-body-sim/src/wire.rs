//! Đọc/ghi bất đồng bộ khung Body Link v1 trên stream TCP/loopback.

use bytes::BytesMut;
use liva_body_link::{BodyLinkMessage, Envelope, decode_envelope, encode_envelope};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// Mã hoá và ghi một thông điệp kèm `seq_id` tăng đơn điệu.
pub async fn write_message<W: AsyncWrite + Unpin>(
    writer: &mut W,
    seq_id: &mut u32,
    msg: &BodyLinkMessage,
) -> Result<u32, String> {
    let used_seq = *seq_id;
    let raw = encode_envelope(used_seq, msg).map_err(|e| e.to_string())?;
    writer
        .write_all(&raw)
        .await
        .map_err(|e| format!("lỗi ghi khung Body Link: {e}"))?;
    writer
        .flush()
        .await
        .map_err(|e| format!("lỗi flush stream Body Link: {e}"))?;
    *seq_id = used_seq.wrapping_add(1);
    Ok(used_seq)
}

/// Đọc đúng một khung hoàn chỉnh từ stream; trả `Ok(None)` khi EOF sạch (buffer rỗng).
pub async fn read_envelope<R: AsyncRead + Unpin>(
    reader: &mut R,
    buf: &mut BytesMut,
) -> Result<Option<Envelope>, String> {
    loop {
        if let Some(env) = decode_envelope(buf).map_err(|e| e.to_string())? {
            return Ok(Some(env));
        }
        let n = reader
            .read_buf(buf)
            .await
            .map_err(|e| format!("lỗi đọc stream Body Link: {e}"))?;
        if n == 0 {
            if buf.is_empty() {
                return Ok(None);
            }
            return Err("kết nối đóng đột ngột khi khung Body Link chưa đủ byte".to_string());
        }
    }
}
