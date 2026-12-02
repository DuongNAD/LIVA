//! Client giả lập bất đồng bộ dùng trong kiểm thử E2E cho `liva-sim`.

use std::net::SocketAddr;
use std::time::Duration;

use bytes::BytesMut;
use liva_body_link::{
    BodyLinkMessage, Envelope, Hello, HelloAck, PROTOCOL_VERSION_MAJOR, PROTOCOL_VERSION_MINOR,
    validate_plaintext_loopback_addr,
};
use tokio::net::TcpStream;
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::time::timeout;

use crate::wire::{read_envelope, write_message};

/// Client Body Link v1 chạy trên TCP loopback (chế độ dev B3 trước B5 TLS).
pub struct SimClient {
    reader: OwnedReadHalf,
    writer: OwnedWriteHalf,
    read_buf: BytesMut,
    next_seq: u32,
}

impl SimClient {
    /// Mở kết nối TCP thuần tới `liva-sim` trên loopback (`QD-BODYLINK` Q5).
    pub async fn connect_plaintext_loopback(
        addr: SocketAddr,
        allow_insecure_loopback_dev: bool,
    ) -> Result<Self, String> {
        if !allow_insecure_loopback_dev {
            return Err(
                "chế độ TCP không mã hoá bị tắt mặc định; phải bật cờ dev allow_insecure_loopback_dev (QD-BODYLINK Q5)"
                    .to_string(),
            );
        }
        validate_plaintext_loopback_addr(addr)?;

        let stream = TcpStream::connect(addr)
            .await
            .map_err(|e| format!("không kết nối được tới liva-sim tại {addr}: {e}"))?;
        stream
            .set_nodelay(true)
            .map_err(|e| format!("không đặt được TCP_NODELAY: {e}"))?;
        let (reader, writer) = stream.into_split();

        Ok(Self {
            reader,
            writer,
            read_buf: BytesMut::with_capacity(8192),
            next_seq: 0,
        })
    }

    /// Gửi một thông điệp Body Link lên server, trả về `seq_id` đã dùng.
    pub async fn send(&mut self, msg: &BodyLinkMessage) -> Result<u32, String> {
        write_message(&mut self.writer, &mut self.next_seq, msg).await
    }

    /// Đọc khung kế tiếp trong khoảng `wait`, lỗi nếu quá hạn hoặc EOF sớm.
    pub async fn recv_timeout(&mut self, wait: Duration) -> Result<Envelope, String> {
        let maybe = timeout(wait, read_envelope(&mut self.reader, &mut self.read_buf))
            .await
            .map_err(|_| format!("quá hạn {wait:?} chờ khung từ liva-sim"))??;
        maybe.ok_or_else(|| "liva-sim đã đóng kết nối (EOF)".to_string())
    }

    /// Thử đọc khung kế tiếp trong `wait`; trả `Ok(None)` nếu timeout hoặc EOF sạch.
    pub async fn try_recv_timeout(&mut self, wait: Duration) -> Result<Option<Envelope>, String> {
        match timeout(wait, read_envelope(&mut self.reader, &mut self.read_buf)).await {
            Ok(Ok(Some(env))) => Ok(Some(env)),
            Ok(Ok(None)) => Ok(None),
            Ok(Err(e)) => Err(e),
            Err(_) => Ok(None),
        }
    }

    /// Thực hiện bắt tay `HELLO` -> `HELLO_ACK`.
    pub async fn handshake(
        &mut self,
        device_id: &str,
        auth_token: &str,
    ) -> Result<HelloAck, String> {
        let hello = BodyLinkMessage::Hello(Hello {
            protocol_major: PROTOCOL_VERSION_MAJOR,
            protocol_minor: PROTOCOL_VERSION_MINOR,
            device_id: device_id.to_string(),
            device_name: "LIVA Sim Test Cup".to_string(),
            auth_token: auth_token.to_string(),
            capabilities: vec![
                "audio_s16le".to_string(),
                "viseme_v1".to_string(),
                "mcp_2024_11_05".to_string(),
                "presence_v1".to_string(),
            ],
        });
        self.send(&hello).await?;

        let env = self.recv_timeout(Duration::from_secs(3)).await?;
        match env.message {
            BodyLinkMessage::HelloAck(ack) => Ok(ack),
            BodyLinkMessage::Error(err) => Err(format!(
                "liva-sim từ chối handshake ({:?}): {}",
                err.code, err.message
            )),
            other => Err(format!("chờ HELLO_ACK nhưng nhận {:?}", other.frame_type())),
        }
    }
}
