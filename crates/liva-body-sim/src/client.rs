//! Client giả lập bất đồng bộ dùng trong kiểm thử E2E cho `liva-sim`.

use std::net::SocketAddr;
use std::time::Duration;

use bytes::BytesMut;
use liva_body_link::{
    BodyLinkMessage, CertFingerprint, ClientPairingSession, Envelope, Hello, HelloAck,
    PROTOCOL_VERSION_MAJOR, PROTOCOL_VERSION_MINOR, PairedCredentials, SelfSignedIdentity,
    ServerCertPolicy, body_link_server_name, build_client_config, extract_peer_fingerprint,
    validate_plaintext_loopback_addr,
};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_rustls::TlsConnector;

use crate::wire::{read_envelope, write_message};

/// Client Body Link v1 chạy trên TCP loopback (B3) hoặc TLS 1.3 mTLS ghim vân tay (B5).
pub struct SimClient {
    reader: Box<dyn AsyncRead + Unpin + Send>,
    writer: Box<dyn AsyncWrite + Unpin + Send>,
    read_buf: BytesMut,
    next_seq: u32,
}

impl SimClient {
    fn from_stream<S>(stream: S) -> Self
    where
        S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        let (reader, writer) = tokio::io::split(stream);
        Self {
            reader: Box::new(reader),
            writer: Box::new(writer),
            read_buf: BytesMut::with_capacity(8192),
            next_seq: 0,
        }
    }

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
        Ok(Self::from_stream(stream))
    }

    /// Mở kết nối TLS 1.3 mTLS tới `liva-sim` và bắt buộc khớp vân tay chứng chỉ máy chủ đã ghim.
    pub async fn connect_tls_pinned(
        addr: SocketAddr,
        identity: &SelfSignedIdentity,
        pinned_server_fp: CertFingerprint,
    ) -> Result<Self, String> {
        let cfg = build_client_config(identity, ServerCertPolicy::Pinned(pinned_server_fp))
            .map_err(|e| e.to_string())?;
        let connector = TlsConnector::from(cfg);

        let tcp = TcpStream::connect(addr)
            .await
            .map_err(|e| format!("không kết nối TCP tới liva-sim tại {addr}: {e}"))?;
        tcp.set_nodelay(true)
            .map_err(|e| format!("không đặt được TCP_NODELAY: {e}"))?;

        let tls = connector
            .connect(body_link_server_name(), tcp)
            .await
            .map_err(|e| format!("bắt tay TLS 1.3 thất bại: {e}"))?;
        Ok(Self::from_stream(tls))
    }

    /// Thực hiện luồng ghép đôi SPAKE2 2 vòng qua TLS 1.3 (`PAIR_START` -> `PAIR_CHALLENGE` -> `PAIR_CONFIRM` -> `PAIR_RESULT`).
    pub async fn pair_tls(
        addr: SocketAddr,
        identity: &SelfSignedIdentity,
        pinned_server_fp: Option<CertFingerprint>,
        device_id: &str,
        device_name: &str,
        code: &str,
    ) -> Result<PairedCredentials, String> {
        let policy = match pinned_server_fp {
            Some(fp) => ServerCertPolicy::Pinned(fp),
            None => ServerCertPolicy::TrustOnFirstUseForPairing,
        };
        let cfg = build_client_config(identity, policy).map_err(|e| e.to_string())?;
        let connector = TlsConnector::from(cfg);

        let tcp = TcpStream::connect(addr)
            .await
            .map_err(|e| format!("không kết nối TCP tới liva-sim tại {addr}: {e}"))?;
        tcp.set_nodelay(true)
            .map_err(|e| format!("không đặt được TCP_NODELAY: {e}"))?;

        let tls = connector
            .connect(body_link_server_name(), tcp)
            .await
            .map_err(|e| format!("bắt tay TLS 1.3 ghép đôi thất bại: {e}"))?;
        let fp_liva = extract_peer_fingerprint(tls.get_ref().1.peer_certificates())
            .map_err(|e| e.to_string())?;

        let mut client = Self::from_stream(tls);
        let (mut session, pair_start) = ClientPairingSession::start(
            code,
            identity.fingerprint(),
            fp_liva,
            device_id.to_string(),
            device_name.to_string(),
        )
        .map_err(|e| e.to_string())?;

        client.send(&BodyLinkMessage::PairStart(pair_start)).await?;

        let challenge_env = client.recv_timeout(Duration::from_secs(5)).await?;
        let challenge = match challenge_env.message {
            BodyLinkMessage::PairChallenge(ch) => ch,
            BodyLinkMessage::Error(err) => {
                return Err(format!(
                    "liva-sim từ chối ghép đôi ({:?}): {}",
                    err.code, err.message
                ));
            }
            other => {
                return Err(format!(
                    "chờ PAIR_CHALLENGE nhưng nhận {:?}",
                    other.frame_type()
                ));
            }
        };

        let confirm = session
            .handle_challenge(&challenge)
            .map_err(|e| e.to_string())?;
        client.send(&BodyLinkMessage::PairConfirm(confirm)).await?;

        let result_env = client.recv_timeout(Duration::from_secs(5)).await?;
        let result = match result_env.message {
            BodyLinkMessage::PairResult(res) => res,
            BodyLinkMessage::Error(err) => {
                return Err(format!(
                    "liva-sim khoá/từ chối ghép đôi ({:?}): {}",
                    err.code, err.message
                ));
            }
            other => {
                return Err(format!(
                    "chờ PAIR_RESULT nhưng nhận {:?}",
                    other.frame_type()
                ));
            }
        };

        session.verify_result(&result).map_err(|e| e.to_string())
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
        self.handshake_with_capabilities(
            device_id,
            auth_token,
            vec![
                "audio_s16le".to_string(),
                "viseme_v1".to_string(),
                "presence_v1".to_string(),
            ],
        )
        .await
    }

    /// Thực hiện bắt tay `HELLO` -> `HELLO_ACK` với danh sách capabilities tuỳ chỉnh.
    pub async fn handshake_with_capabilities(
        &mut self,
        device_id: &str,
        auth_token: &str,
        capabilities: Vec<String>,
    ) -> Result<HelloAck, String> {
        let hello = BodyLinkMessage::Hello(Hello {
            protocol_major: PROTOCOL_VERSION_MAJOR,
            protocol_minor: PROTOCOL_VERSION_MINOR,
            device_id: device_id.to_string(),
            device_name: "LIVA Sim Test Cup".to_string(),
            auth_token: auth_token.to_string(),
            capabilities,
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

    /// Tách `SimClient` thành các phần I/O thô để vòng lặp responder chạy song song đọc/ghi.
    #[allow(clippy::type_complexity)]
    pub fn into_parts(
        self,
    ) -> (
        Box<dyn AsyncRead + Unpin + Send>,
        Box<dyn AsyncWrite + Unpin + Send>,
        BytesMut,
        u32,
    ) {
        (self.reader, self.writer, self.read_buf, self.next_seq)
    }
}
