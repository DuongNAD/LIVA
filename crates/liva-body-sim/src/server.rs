//! Server giả lập LIVA (`liva-sim`) xây trực tiếp trên `crates/liva-body-link`.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bytes::BytesMut;
use liva_body_link::{
    BodyLinkMessage, BrainState, CertFingerprint, ClientCertPolicy, ErrorCode, ErrorPayload, Flush,
    FrameType, HelloAck, McpMessage, PROTOCOL_VERSION_MAJOR, PROTOCOL_VERSION_MINOR,
    PairedDeviceRecord, PairingError, PairingWindow, PresenceState, SelfSignedIdentity,
    ServerPairingSession, SpeakerOut, StatePayload, Viseme, VisemeCue, build_server_config,
    ct_eq_32, extract_peer_fingerprint, validate_plaintext_loopback_addr, verify_auth_token,
};
use serde_json::Value;
use tokio::io::{AsyncRead, AsyncWrite, WriteHalf};
use tokio::net::TcpListener;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;
use tokio_rustls::TlsAcceptor;
use tracing::{info, warn};

use crate::wav::{WavAudio, parse_wav_pcm16_mono, synthesize_demo_reply_wav};
use crate::wire::{read_envelope, write_message};

const EMBEDDED_VISEMES_JSON: &str = include_str!("../testdata/sample_reply.visemes.json");

/// Cấu hình chạy của `SimServer`.
#[derive(Debug, Clone)]
pub struct SimConfig {
    /// Cờ phát triển Q5: tắt mặc định (fail-closed), bắt buộc `true` cho TCP thuần B3.
    pub allow_insecure_loopback_dev: bool,
    pub expected_auth_token: String,
    pub wav: WavAudio,
    pub visemes: Vec<VisemeCue>,
    pub mic_trigger_frames: usize,
    pub chunk_duration_ms: u64,
    pub chunk_pace: Duration,
    pub think_delay: Duration,
}

impl Default for SimConfig {
    fn default() -> Self {
        let visemes = serde_json::from_str(EMBEDDED_VISEMES_JSON)
            .expect("embedded sample_reply.visemes.json hợp lệ");
        Self {
            allow_insecure_loopback_dev: false,
            expected_auth_token: "dev-sim-token".to_string(),
            wav: synthesize_demo_reply_wav(),
            visemes,
            mic_trigger_frames: 3,
            chunk_duration_ms: 100,
            chunk_pace: Duration::from_millis(100),
            think_delay: Duration::from_millis(120),
        }
    }
}

impl SimConfig {
    /// Nạp clip WAV + visemes từ đường dẫn đĩa nếu có.
    pub fn load_clip_from_files(
        &mut self,
        wav_path: &Path,
        visemes_path: &Path,
    ) -> Result<(), String> {
        let wav_bytes = std::fs::read(wav_path)
            .map_err(|e| format!("không đọc được WAV {}: {e}", wav_path.display()))?;
        let wav = parse_wav_pcm16_mono(&wav_bytes)?;

        let vis_text = std::fs::read_to_string(visemes_path)
            .map_err(|e| format!("không đọc được visemes {}: {e}", visemes_path.display()))?;
        let visemes: Vec<VisemeCue> = serde_json::from_str(&vis_text)
            .map_err(|e| format!("visemes JSON không hợp lệ {}: {e}", visemes_path.display()))?;

        // Dùng validator của chính `liva-body-link` để kiểm timeline ngay lúc nạp.
        Viseme {
            turn_epoch: 1,
            base_seq_id: 0,
            visemes: visemes.clone(),
        }
        .validate()
        .map_err(|e| format!("timeline viseme không hợp lệ: {e}"))?;

        self.wav = wav;
        self.visemes = visemes;
        Ok(())
    }
}

/// Thống kê quan sát được trên `SimServer` (phục vụ log và assertion E2E).
#[derive(Debug, Default, Clone)]
pub struct SimStats {
    pub active_device_id: Option<String>,
    pub mic_frames_received: u64,
    pub last_ack_playing: Option<(u32, u32)>,
    pub last_presence: Option<PresenceState>,
    pub turns_started: u32,
    pub flushes_handled: u32,
    pub mcp_responses: Vec<Value>,
}

struct ActiveSessionHandle {
    session_id: u64,
    device_id: String,
    lo_tx: mpsc::Sender<BodyLinkMessage>,
    disconnect_tx: watch::Sender<Option<(ErrorCode, &'static str)>>,
}

struct ServerShared {
    config: SimConfig,
    server_fingerprint: Option<CertFingerprint>,
    pairing_window: Mutex<PairingWindow>,
    paired_devices: Mutex<HashMap<String, PairedDeviceRecord>>,
    stats: Mutex<SimStats>,
    active_session: Mutex<Option<ActiveSessionHandle>>,
    next_session_id: AtomicU64,
    pending_mcp: Mutex<HashMap<String, oneshot::Sender<Value>>>,
    conn_handles: Mutex<Vec<tokio::task::AbortHandle>>,
}

/// Server giả lập LIVA lắng nghe trên một cổng TCP duy nhất (loopback dev hoặc TLS 1.3 mTLS).
pub struct SimServer {
    local_addr: SocketAddr,
    shared: Arc<ServerShared>,
    accept_handle: Option<JoinHandle<()>>,
}

impl SimServer {
    fn new_shared(
        config: SimConfig,
        server_fingerprint: Option<CertFingerprint>,
    ) -> Arc<ServerShared> {
        Arc::new(ServerShared {
            config,
            server_fingerprint,
            pairing_window: Mutex::new(PairingWindow::new()),
            paired_devices: Mutex::new(HashMap::new()),
            stats: Mutex::new(SimStats::default()),
            active_session: Mutex::new(None),
            next_session_id: AtomicU64::new(1),
            pending_mcp: Mutex::new(HashMap::new()),
            conn_handles: Mutex::new(Vec::new()),
        })
    }

    /// Mở listener TCP thuần trên loopback cho phát triển B3 (`QD-BODYLINK` Q5).
    ///
    /// Từ chối mặc định nếu `!config.allow_insecure_loopback_dev` hoặc địa chỉ
    /// ngoài loopback (`127.0.0.1` / `::1`).
    pub async fn bind_plaintext_loopback(
        addr: SocketAddr,
        config: SimConfig,
    ) -> Result<Self, String> {
        if !config.allow_insecure_loopback_dev {
            return Err(
                "chế độ TCP không mã hoá bị tắt mặc định; bật --insecure-loopback-dev để chạy giả lập B3 (QD-BODYLINK Q5)"
                    .to_string(),
            );
        }
        validate_plaintext_loopback_addr(addr)?;

        let listener = TcpListener::bind(addr)
            .await
            .map_err(|e| format!("không bind được liva-sim tại {addr}: {e}"))?;
        let local_addr = listener
            .local_addr()
            .map_err(|e| format!("không lấy được local_addr: {e}"))?;

        let shared = Self::new_shared(config, None);
        let accept_shared = Arc::clone(&shared);
        let accept_handle = tokio::spawn(async move {
            loop {
                match listener.accept().await {
                    Ok((stream, peer_addr)) => {
                        let _ = stream.set_nodelay(true);
                        let conn_shared = Arc::clone(&accept_shared);
                        let h = tokio::spawn(async move {
                            if let Err(err) =
                                handle_connection(stream, peer_addr, None, conn_shared).await
                            {
                                warn!(%peer_addr, "phiên liva-sim kết thúc: {err}");
                            }
                        });
                        let mut guard = accept_shared
                            .conn_handles
                            .lock()
                            .expect("conn_handles mutex");
                        guard.retain(|existing| !existing.is_finished());
                        guard.push(h.abort_handle());
                    }
                    Err(e) => {
                        warn!("accept loop liva-sim lỗi: {e}");
                        break;
                    }
                }
            }
        });

        info!(%local_addr, "liva-sim đang lắng nghe (loopback-only dev mode)");
        Ok(Self {
            local_addr,
            shared,
            accept_handle: Some(accept_handle),
        })
    }

    /// Mở listener TLS 1.3 mTLS + SPAKE2 trên một cổng duy nhất (B5).
    pub async fn bind_tls(
        addr: SocketAddr,
        identity: SelfSignedIdentity,
        config: SimConfig,
    ) -> Result<Self, String> {
        let server_fp = identity.fingerprint();
        let tls_cfg = build_server_config(&identity, ClientCertPolicy::AnySelfSignedWithKeyProof)
            .map_err(|e| e.to_string())?;
        let acceptor = TlsAcceptor::from(tls_cfg);

        let listener = TcpListener::bind(addr)
            .await
            .map_err(|e| format!("không bind được liva-sim TLS tại {addr}: {e}"))?;
        let local_addr = listener
            .local_addr()
            .map_err(|e| format!("không lấy được local_addr: {e}"))?;

        let shared = Self::new_shared(config, Some(server_fp));
        let accept_shared = Arc::clone(&shared);
        let accept_handle = tokio::spawn(async move {
            loop {
                match listener.accept().await {
                    Ok((stream, peer_addr)) => {
                        let _ = stream.set_nodelay(true);
                        let conn_acceptor = acceptor.clone();
                        let conn_shared = Arc::clone(&accept_shared);
                        let h = tokio::spawn(async move {
                            let tls_stream = match conn_acceptor.accept(stream).await {
                                Ok(s) => s,
                                Err(e) => {
                                    warn!(%peer_addr, "từ chối bắt tay TLS 1.3: {e}");
                                    return;
                                }
                            };
                            let fp_cup = match extract_peer_fingerprint(
                                tls_stream.get_ref().1.peer_certificates(),
                            ) {
                                Ok(fp) => fp,
                                Err(e) => {
                                    warn!(%peer_addr, "thiếu chứng chỉ client hợp lệ: {e}");
                                    return;
                                }
                            };
                            if let Err(err) =
                                handle_connection(tls_stream, peer_addr, Some(fp_cup), conn_shared)
                                    .await
                            {
                                warn!(%peer_addr, "phiên TLS liva-sim kết thúc: {err}");
                            }
                        });
                        let mut guard = accept_shared
                            .conn_handles
                            .lock()
                            .expect("conn_handles mutex");
                        guard.retain(|existing| !existing.is_finished());
                        guard.push(h.abort_handle());
                    }
                    Err(e) => {
                        warn!("accept loop TLS liva-sim lỗi: {e}");
                        break;
                    }
                }
            }
        });

        info!(%local_addr, "liva-sim đang lắng nghe (TLS 1.3 mTLS)");
        Ok(Self {
            local_addr,
            shared,
            accept_handle: Some(accept_handle),
        })
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    pub fn server_fingerprint(&self) -> Option<CertFingerprint> {
        self.shared.server_fingerprint
    }

    pub fn open_pairing_window(&self, ttl: Duration) -> String {
        self.shared
            .pairing_window
            .lock()
            .expect("pairing_window mutex")
            .open(ttl)
            .to_string()
    }

    pub fn close_pairing_window(&self) {
        self.shared
            .pairing_window
            .lock()
            .expect("pairing_window mutex")
            .close();
    }

    pub fn insert_paired_device(&self, record: PairedDeviceRecord) {
        self.shared
            .paired_devices
            .lock()
            .expect("paired_devices mutex")
            .insert(record.device_id.clone(), record);
    }

    pub fn is_paired(&self, device_id: &str) -> bool {
        self.shared
            .paired_devices
            .lock()
            .expect("paired_devices mutex")
            .contains_key(device_id)
    }

    /// Gỡ ghép đôi thiết bị; nếu thiết bị đang nối thì lập tức gửi `ErrUnauthorized` và cắt socket.
    pub fn unpair_device(&self, device_id: &str) -> bool {
        let removed = self
            .shared
            .paired_devices
            .lock()
            .expect("paired_devices mutex")
            .remove(device_id)
            .is_some();

        let active = self
            .shared
            .active_session
            .lock()
            .expect("active_session mutex");
        if let Some(sess) = active.as_ref()
            && sess.device_id == device_id
        {
            let _ = sess.disconnect_tx.send(Some((
                ErrorCode::ErrUnauthorized,
                "thiết bị vừa bị gỡ ghép đôi (unpair)",
            )));
        }
        removed
    }

    pub fn stats(&self) -> SimStats {
        self.shared.stats.lock().expect("stats mutex").clone()
    }

    /// Gửi một JSON-RPC 2.0 request qua kênh `MCP_MESSAGE` tới cốc đang kết nối và chờ hồi âm.
    pub async fn call_mcp(
        &self,
        id: &str,
        method: &str,
        params: Option<Value>,
        wait: Duration,
    ) -> Result<Value, String> {
        let lo_tx = {
            let guard = self
                .shared
                .active_session
                .lock()
                .expect("active_session mutex");
            guard
                .as_ref()
                .map(|s| s.lo_tx.clone())
                .ok_or_else(|| "chưa có cốc nào đang kết nối tới liva-sim".to_string())?
        };

        let mut req = serde_json::json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
        });
        if let Some(p) = params {
            req["params"] = p;
        }

        let (tx, rx) = oneshot::channel();
        self.shared
            .pending_mcp
            .lock()
            .expect("pending_mcp mutex")
            .insert(id.to_string(), tx);

        if lo_tx
            .send(BodyLinkMessage::McpMessage(McpMessage { payload: req }))
            .await
            .is_err()
        {
            self.shared
                .pending_mcp
                .lock()
                .expect("pending_mcp mutex")
                .remove(id);
            return Err("kênh gửi tới cốc đã đóng".to_string());
        }

        match tokio::time::timeout(wait, rx).await {
            Ok(Ok(resp)) => Ok(resp),
            Ok(Err(_)) => Err("kênh chờ MCP response bị huỷ".to_string()),
            Err(_) => {
                self.shared
                    .pending_mcp
                    .lock()
                    .expect("pending_mcp mutex")
                    .remove(id);
                Err(format!("MCP request {id} quá hạn {wait:?}"))
            }
        }
    }

    pub fn shutdown(mut self) {
        if let Some(h) = self.accept_handle.take() {
            h.abort();
        }
    }

    /// Dừng hẳn listener lẫn mọi kết nối đang mở và chờ giải phóng cổng TCP để mở lại cùng địa chỉ.
    pub async fn stop(mut self) {
        if let Some(h) = self.accept_handle.take() {
            h.abort();
            let _ = h.await;
        }
        let handles: Vec<_> = {
            let mut guard = self.shared.conn_handles.lock().expect("conn_handles mutex");
            std::mem::take(&mut *guard)
        };
        for h in handles {
            h.abort();
        }
        tokio::task::yield_now().await;
    }
}

impl Drop for SimServer {
    fn drop(&mut self) {
        if let Some(h) = self.accept_handle.take() {
            h.abort();
        }
    }
}

async fn send_error_and_close<S: AsyncWrite + Unpin>(
    writer: &mut WriteHalf<S>,
    seq: &mut u32,
    code: ErrorCode,
    message: &str,
    ref_seq_id: Option<u32>,
) {
    let err_msg = BodyLinkMessage::Error(ErrorPayload {
        code,
        message: message.to_string(),
        fatal: true,
        ref_seq_id,
    });
    let _ = write_message(writer, seq, &err_msg).await;
}

struct ConnIo<'a, S> {
    reader: &'a mut tokio::io::ReadHalf<S>,
    writer: &'a mut WriteHalf<S>,
    read_buf: &'a mut BytesMut,
    out_seq: &'a mut u32,
}

async fn handle_pairing_handshake<S: AsyncRead + AsyncWrite + Unpin>(
    io: ConnIo<'_, S>,
    peer_fp: Option<CertFingerprint>,
    start: liva_body_link::PairStart,
    start_seq_id: u32,
    shared: &ServerShared,
) -> Result<(), String> {
    let ConnIo {
        reader,
        writer,
        read_buf,
        out_seq,
    } = io;
    let (Some(fp_cup), Some(fp_liva)) = (peer_fp, shared.server_fingerprint) else {
        send_error_and_close(
            writer,
            out_seq,
            ErrorCode::ErrPairDisabled,
            "ghép đôi SPAKE2 chỉ khả dụng khi server bật TLS 1.3",
            Some(start_seq_id),
        )
        .await;
        return Ok(());
    };

    if start.protocol_major != PROTOCOL_VERSION_MAJOR {
        send_error_and_close(
            writer,
            out_seq,
            ErrorCode::ErrUnsupportedVersion,
            "phiên bản giao thức ghép đôi không được hỗ trợ",
            Some(start_seq_id),
        )
        .await;
        return Ok(());
    }

    let attempt = shared
        .pairing_window
        .lock()
        .expect("pairing_window mutex")
        .claim_attempt(Instant::now());
    let code_digits = match attempt {
        Ok(c) => c,
        Err(code) => {
            let msg = match code {
                ErrorCode::ErrPairDisabled => "cửa sổ ghép đôi chưa bật trên LIVA",
                _ => "mã ghép đôi đã hết hạn hoặc bị huỷ sau 1 lần thử",
            };
            send_error_and_close(writer, out_seq, code, msg, Some(start_seq_id)).await;
            return Ok(());
        }
    };

    let (session, challenge) =
        match ServerPairingSession::respond(&code_digits, fp_cup, fp_liva, &start) {
            Ok(pair) => pair,
            Err(err) => {
                send_error_and_close(
                    writer,
                    out_seq,
                    ErrorCode::ErrPairInvalid,
                    &err.to_string(),
                    Some(start_seq_id),
                )
                .await;
                return Ok(());
            }
        };

    write_message(writer, out_seq, &BodyLinkMessage::PairChallenge(challenge)).await?;

    let next_env = match tokio::time::timeout(
        Duration::from_secs(15),
        read_envelope(reader, read_buf),
    )
    .await
    {
        Ok(Ok(Some(env))) => env,
        Ok(Ok(None)) => return Ok(()),
        Ok(Err(e)) => return Err(e),
        Err(_) => {
            send_error_and_close(
                writer,
                out_seq,
                ErrorCode::ErrPairLocked,
                "quá hạn chờ PAIR_CONFIRM; mã ghép đôi đã bị huỷ",
                None,
            )
            .await;
            return Ok(());
        }
    };

    let confirm = match next_env.message {
        BodyLinkMessage::PairConfirm(c) => c,
        _ => {
            send_error_and_close(
                writer,
                out_seq,
                ErrorCode::ErrPairInvalid,
                "chờ PAIR_CONFIRM ở vòng 2 SPAKE2",
                Some(next_env.seq_id),
            )
            .await;
            return Ok(());
        }
    };

    match session.verify_confirm(&confirm) {
        Ok((record, result)) => {
            shared
                .paired_devices
                .lock()
                .expect("paired_devices mutex")
                .insert(record.device_id.clone(), record);
            write_message(writer, out_seq, &BodyLinkMessage::PairResult(result)).await?;
            Ok(())
        }
        Err(PairingError::ConfirmMismatch) => {
            send_error_and_close(
                writer,
                out_seq,
                ErrorCode::ErrPairLocked,
                "sai mã ghép đôi 6 số hoặc lệch vân tay chứng chỉ TLS; mã đã bị huỷ",
                Some(next_env.seq_id),
            )
            .await;
            Ok(())
        }
        Err(err) => {
            send_error_and_close(
                writer,
                out_seq,
                ErrorCode::ErrPairInvalid,
                &err.to_string(),
                Some(next_env.seq_id),
            )
            .await;
            Ok(())
        }
    }
}

async fn handle_connection<S: AsyncRead + AsyncWrite + Unpin + Send + 'static>(
    io: S,
    peer_addr: SocketAddr,
    peer_fp: Option<CertFingerprint>,
    shared: Arc<ServerShared>,
) -> Result<(), String> {
    let (mut reader, mut writer) = tokio::io::split(io);
    let mut read_buf = BytesMut::with_capacity(8192);
    let mut out_seq = 0u32;

    // 1. Khung đầu tiên bắt buộc là HELLO hoặc PAIR_START
    let first = match read_envelope(&mut reader, &mut read_buf).await? {
        Some(env) => env,
        None => return Ok(()),
    };
    let hello = match first.message {
        BodyLinkMessage::PairStart(start) => {
            return handle_pairing_handshake(
                ConnIo {
                    reader: &mut reader,
                    writer: &mut writer,
                    read_buf: &mut read_buf,
                    out_seq: &mut out_seq,
                },
                peer_fp,
                start,
                first.seq_id,
                &shared,
            )
            .await;
        }
        BodyLinkMessage::Hello(h) => h,
        _ => {
            send_error_and_close(
                &mut writer,
                &mut out_seq,
                ErrorCode::ErrHandshakeRequired,
                "phải gửi HELLO hoặc PAIR_START trước khi gửi gói khác",
                Some(first.seq_id),
            )
            .await;
            return Ok(());
        }
    };

    if hello.protocol_major != PROTOCOL_VERSION_MAJOR {
        send_error_and_close(
            &mut writer,
            &mut out_seq,
            ErrorCode::ErrUnsupportedVersion,
            "phiên bản giao thức HELLO không được hỗ trợ",
            Some(first.seq_id),
        )
        .await;
        return Ok(());
    }

    let authorized = if let Some(fp_cup) = peer_fp {
        let paired = shared.paired_devices.lock().expect("paired_devices mutex");
        paired.get(&hello.device_id).is_some_and(|record| {
            verify_auth_token(&hello.auth_token, &record.token_sha256)
                && ct_eq_32(&fp_cup, &record.client_cert_sha256)
        })
    } else {
        hello.auth_token == shared.config.expected_auth_token
    };

    if !authorized {
        send_error_and_close(
            &mut writer,
            &mut out_seq,
            ErrorCode::ErrUnauthorized,
            "thiết bị chưa ghép đôi, sai auth_token hoặc sai vân tay chứng chỉ TLS",
            Some(first.seq_id),
        )
        .await;
        return Ok(());
    }

    // 2. Luật Q2: chỉ một kết nối hoạt động tại một thời điểm
    let session_id = shared.next_session_id.fetch_add(1, Ordering::SeqCst);
    let (hi_tx, mut hi_rx) = mpsc::channel::<BodyLinkMessage>(32);
    let (lo_tx, mut lo_rx) = mpsc::channel::<BodyLinkMessage>(32);
    let (disconnect_tx, mut disconnect_rx) =
        watch::channel::<Option<(ErrorCode, &'static str)>>(None);

    let install_result = {
        let mut active = shared.active_session.lock().expect("active_session mutex");
        if let Some(prev) = active.as_ref()
            && prev.device_id != hello.device_id
        {
            Err(())
        } else {
            let kicked = active.take();
            *active = Some(ActiveSessionHandle {
                session_id,
                device_id: hello.device_id.clone(),
                lo_tx: lo_tx.clone(),
                disconnect_tx,
            });
            Ok(kicked)
        }
    };

    let previous_to_kick = match install_result {
        Ok(kicked) => kicked,
        Err(()) => {
            send_error_and_close(
                &mut writer,
                &mut out_seq,
                ErrorCode::ErrDeviceBusy,
                "LIVA đang kết nối với một thiết bị khác (QD-BODYLINK Q2)",
                Some(first.seq_id),
            )
            .await;
            return Ok(());
        }
    };

    if let Some(prev) = previous_to_kick {
        let _ = prev.disconnect_tx.send(Some((
            ErrorCode::ErrSessionSuperseded,
            "kết nối mới cùng device_id vừa thay thế phiên này",
        )));
    }

    {
        let mut st = shared.stats.lock().expect("stats mutex");
        st.active_device_id = Some(hello.device_id.clone());
    }

    info!(%peer_addr, device_id = %hello.device_id, session_id, "cốc đã kết nối tới liva-sim");

    // 3. Gửi HELLO_ACK + STATE(Idle)
    let hello_ack = BodyLinkMessage::HelloAck(HelloAck {
        protocol_major: PROTOCOL_VERSION_MAJOR,
        protocol_minor: PROTOCOL_VERSION_MINOR,
        server_id: "liva-sim".to_string(),
        heartbeat_interval_ms: 10_000,
        max_payload_bytes: liva_body_link::MAX_PAYLOAD_BYTES as u32,
        capabilities: vec![
            "audio_s16le".to_string(),
            "viseme_v1".to_string(),
            "mcp_2024_11_05".to_string(),
            "presence_v1".to_string(),
        ],
    });
    write_message(&mut writer, &mut out_seq, &hello_ack).await?;
    write_message(
        &mut writer,
        &mut out_seq,
        &BodyLinkMessage::State(StatePayload {
            state: BrainState::Idle,
            turn_epoch: 0,
            detail: Some("ready".to_string()),
        }),
    )
    .await?;

    // Cổng epoch tối thiểu chống lọt audio/viseme cũ sau khi nhận FLUSH
    let min_allowed_epoch = Arc::new(AtomicU32::new(0));
    let writer_epoch_gate = Arc::clone(&min_allowed_epoch);
    let writer_task = tokio::spawn(async move {
        let mut hi_open = true;
        let mut lo_open = true;
        while hi_open || lo_open {
            let msg = tokio::select! {
                biased;
                maybe_hi = hi_rx.recv(), if hi_open => match maybe_hi {
                    Some(m) => m,
                    None => { hi_open = false; continue; }
                },
                maybe_lo = lo_rx.recv(), if lo_open => match maybe_lo {
                    Some(m) => m,
                    None => { lo_open = false; continue; }
                },
            };

            let floor = writer_epoch_gate.load(Ordering::SeqCst);
            let skip_stale = match &msg {
                BodyLinkMessage::SpeakerOut(s) => s.turn_epoch < floor,
                BodyLinkMessage::Viseme(v) => v.turn_epoch < floor,
                _ => false,
            };
            if skip_stale {
                continue;
            }
            if write_message(&mut writer, &mut out_seq, &msg)
                .await
                .is_err()
            {
                break;
            }
        }
    });

    let mut current_epoch = 0u32;
    let mut mic_in_turn = 0usize;
    let mut active_turn_cancel: Option<watch::Sender<bool>> = None;
    let mut active_turn_handle: Option<JoinHandle<()>> = None;

    let mut disconnect_open = true;

    loop {
        tokio::select! {
            biased;
            res = disconnect_rx.changed(), if disconnect_open => {
                match res {
                    Ok(()) => {
                        let reason = *disconnect_rx.borrow();
                        if let Some((code, msg)) = reason {
                            if let Some(cancel) = active_turn_cancel.take() {
                                let _ = cancel.send(true);
                            }
                            if let Some(h) = active_turn_handle.take() {
                                h.abort();
                            }
                            let _ = hi_tx.send(BodyLinkMessage::Error(ErrorPayload {
                                code,
                                message: msg.to_string(),
                                fatal: true,
                                ref_seq_id: None,
                            })).await;
                            break;
                        }
                    }
                    Err(_) => disconnect_open = false,
                }
            }
            incoming = read_envelope(&mut reader, &mut read_buf) => {
                let Some(env) = incoming? else {
                    break;
                };
                match env.message {
                    BodyLinkMessage::Ping(hb) => {
                        let _ = hi_tx.send(BodyLinkMessage::Pong(hb)).await;
                    }
                    BodyLinkMessage::Presence(p) => {
                        // QD-BODYLINK Q3: chỉ cập nhật trạng thái hiện diện, không kích LLM
                        shared.stats.lock().expect("stats mutex").last_presence = Some(p.state);
                    }
                    BodyLinkMessage::AckPlaying(ack) => {
                        shared.stats.lock().expect("stats mutex").last_ack_playing =
                            Some((ack.turn_epoch, ack.played_seq_id));
                    }
                    BodyLinkMessage::McpMessage(mcp) => {
                        handle_incoming_mcp(&shared, &lo_tx, mcp.payload).await;
                    }
                    BodyLinkMessage::Flush(flush) => {
                        if let Some(cancel) = active_turn_cancel.take() {
                            let _ = cancel.send(true);
                        }
                        if let Some(h) = active_turn_handle.take() {
                            h.abort();
                        }
                        mic_in_turn = 0;
                        current_epoch = current_epoch.saturating_add(1).max(flush.min_turn_epoch);
                        min_allowed_epoch.store(current_epoch, Ordering::SeqCst);
                        shared.stats.lock().expect("stats mutex").flushes_handled += 1;

                        let _ = hi_tx.send(BodyLinkMessage::Flush(Flush {
                            min_turn_epoch: current_epoch,
                            reason: flush.reason,
                        })).await;
                        let _ = hi_tx.send(BodyLinkMessage::State(StatePayload {
                            state: BrainState::Interrupted,
                            turn_epoch: current_epoch,
                            detail: Some("flush".to_string()),
                        })).await;
                        let _ = hi_tx.send(BodyLinkMessage::State(StatePayload {
                            state: BrainState::Idle,
                            turn_epoch: current_epoch,
                            detail: None,
                        })).await;
                    }
                    BodyLinkMessage::MicIn(_) => {
                        shared.stats.lock().expect("stats mutex").mic_frames_received += 1;
                        if active_turn_cancel.is_none() {
                            mic_in_turn += 1;
                            if mic_in_turn == 1 {
                                let _ = lo_tx.send(BodyLinkMessage::State(StatePayload {
                                    state: BrainState::Listening,
                                    turn_epoch: current_epoch,
                                    detail: Some("mic_stream".to_string()),
                                })).await;
                            }
                            if mic_in_turn >= shared.config.mic_trigger_frames {
                                mic_in_turn = 0;
                                current_epoch = current_epoch.saturating_add(1);
                                shared.stats.lock().expect("stats mutex").turns_started += 1;
                                let (cancel_tx, cancel_rx) = watch::channel(false);
                                active_turn_cancel = Some(cancel_tx);
                                active_turn_handle = Some(spawn_reply_turn(
                                    current_epoch,
                                    shared.config.clone(),
                                    lo_tx.clone(),
                                    cancel_rx,
                                ));
                            }
                        }
                    }
                    other => {
                        warn!(?peer_addr, op = %other.frame_type().as_str(), "bỏ qua khung chưa xử lý ở phiên giả lập");
                    }
                }
            }
        }
    }

    if let Some(cancel) = active_turn_cancel.take() {
        let _ = cancel.send(true);
    }
    if let Some(h) = active_turn_handle.take() {
        h.abort();
    }
    drop(lo_tx);
    drop(hi_tx);
    let _ = writer_task.await;

    let mut active = shared.active_session.lock().expect("active_session mutex");
    if active.as_ref().is_some_and(|s| s.session_id == session_id) {
        *active = None;
        shared.stats.lock().expect("stats mutex").active_device_id = None;
    }
    Ok(())
}

async fn handle_incoming_mcp(
    shared: &ServerShared,
    lo_tx: &mpsc::Sender<BodyLinkMessage>,
    payload: Value,
) {
    let is_response = payload.get("result").is_some() || payload.get("error").is_some();
    if is_response {
        shared
            .stats
            .lock()
            .expect("stats mutex")
            .mcp_responses
            .push(payload.clone());
        if let Some(id_str) = payload.get("id").and_then(Value::as_str)
            && let Some(tx) = shared
                .pending_mcp
                .lock()
                .expect("pending_mcp mutex")
                .remove(id_str)
        {
            let _ = tx.send(payload);
        }
        return;
    }

    // Nếu client chủ động gọi MCP method lên giả lập, trả hồi âm chuẩn JSON-RPC 2.0
    if let Some(id) = payload.get("id").cloned() {
        let method = payload.get("method").and_then(Value::as_str).unwrap_or("");
        let resp = if method == "ping" {
            serde_json::json!({ "jsonrpc": "2.0", "id": id, "result": {} })
        } else {
            serde_json::json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32601, "message": format!("Method '{method}' không có trên LIVA brain") }
            })
        };
        let _ = lo_tx
            .send(BodyLinkMessage::McpMessage(McpMessage { payload: resp }))
            .await;
    }
}

fn spawn_reply_turn(
    turn_epoch: u32,
    config: SimConfig,
    lo_tx: mpsc::Sender<BodyLinkMessage>,
    mut cancel_rx: watch::Receiver<bool>,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        if lo_tx
            .send(BodyLinkMessage::State(StatePayload {
                state: BrainState::Thinking,
                turn_epoch,
                detail: Some("sim_llm".to_string()),
            }))
            .await
            .is_err()
        {
            return;
        }

        tokio::select! {
            _ = tokio::time::sleep(config.think_delay) => {}
            _ = cancel_rx.changed() => {
                if *cancel_rx.borrow() { return; }
            }
        }
        if *cancel_rx.borrow() {
            return;
        }

        if lo_tx
            .send(BodyLinkMessage::State(StatePayload {
                state: BrainState::Speaking,
                turn_epoch,
                detail: Some("sim_wav".to_string()),
            }))
            .await
            .is_err()
        {
            return;
        }

        // Bắt buộc gửi VISEME trước SPEAKER_OUT chunk 0 trên cùng kênh FIFO
        if lo_tx
            .send(BodyLinkMessage::Viseme(Viseme {
                turn_epoch,
                base_seq_id: 0,
                visemes: config.visemes.clone(),
            }))
            .await
            .is_err()
        {
            return;
        }

        let samples_per_chunk =
            ((u64::from(config.wav.sample_rate) * config.chunk_duration_ms) / 1000).max(1) as usize;

        for (chunk_idx, chunk) in config.wav.samples.chunks(samples_per_chunk).enumerate() {
            if *cancel_rx.borrow() {
                return;
            }
            let frame = BodyLinkMessage::SpeakerOut(SpeakerOut {
                turn_epoch,
                chunk_seq: chunk_idx as u32,
                sample_rate: config.wav.sample_rate,
                samples: chunk.to_vec(),
            });
            if lo_tx.send(frame).await.is_err() {
                return;
            }
            tokio::select! {
                _ = tokio::time::sleep(config.chunk_pace) => {}
                _ = cancel_rx.changed() => {
                    if *cancel_rx.borrow() { return; }
                }
            }
        }

        if !*cancel_rx.borrow() {
            let _ = lo_tx
                .send(BodyLinkMessage::State(StatePayload {
                    state: BrainState::Idle,
                    turn_epoch,
                    detail: Some("turn_done".to_string()),
                }))
                .await;
        }
    })
}

/// Xác minh tên frame đầu lỗi không rơi vào nhánh im lặng.
#[allow(dead_code)]
fn _assert_frame_types_used(_f: FrameType) {}
