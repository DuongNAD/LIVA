//! Quản lý kết nối TLS 1.3 mTLS ghim vân tay, ghép đôi SPAKE2 và tự nối lại backoff tới LIVA.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use bytes::{Bytes, BytesMut};
use liva_body_link::{
    ALPN_PROTOCOL, BodyLinkMessage, CAPABILITY_MIC_STATUS, CertFingerprint, ClientPairingSession,
    DEFAULT_HEARTBEAT_INTERVAL_MS, ErrorCode, FrameType, HEADER_BYTES, HeartbeatPacket, Hello,
    MAX_PAYLOAD_BYTES, MicStatusPayload, PROTOCOL_VERSION_MAJOR, PROTOCOL_VERSION_MINOR, RawFrame,
    SelfSignedIdentity, ServerCertPolicy, body_link_server_name, build_client_config,
    decode_envelope, encode_envelope, extract_peer_fingerprint, fingerprint_to_hex,
    parse_fingerprint_hex,
};
use rand::Rng;
use rand::rngs::OsRng;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::{broadcast, mpsc, watch};
use tokio::task::JoinSet;
use tokio_rustls::TlsConnector;
use tracing::{debug, info, warn};
use zeroize::{Zeroize, Zeroizing};

use crate::error::BridgeError;
use crate::mcp::{CUP_MCP_CAPABILITY, CupMcpServer};
use crate::mute::{MicMuteState, should_block_relay_frame};
use crate::protocol::{
    BridgeControlEvent, ConnectionState, is_allowed_liva_to_web, validate_relay_frame,
};
use crate::store::{BridgeStore, PairedServerRecord};

const CONNECT_AND_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
const PAIR_STEP_TIMEOUT: Duration = Duration::from_secs(10);
const HEARTBEAT_INTERVAL: Duration = Duration::from_millis(DEFAULT_HEARTBEAT_INTERVAL_MS);
const HEARTBEAT_MISS_TIMEOUT: Duration = Duration::from_millis(DEFAULT_HEARTBEAT_INTERVAL_MS * 3);

/// Mức sàn tối thiểu cho backoff nối lại ở tầng thư viện (ngăn vòng lặp 0 ms khi caller đặt thấp).
pub const MIN_BACKOFF_FLOOR: Duration = Duration::from_millis(250);

/// Lệnh nội bộ từ máy chủ WebSocket cục bộ gửi tới trình quản lý chiều ra LIVA.
#[derive(Clone)]
pub enum UpstreamCommand {
    RelayFromWeb(Bytes),
    PairBegin,
    PairSubmit {
        host: String,
        port: u16,
        code: Zeroizing<String>,
        server_fp: Option<String>,
    },
    PairCancel,
    Unpair,
    Reconnect,
}

/// Gói tin đẩy từ chiều LIVA xuống mọi client WebSocket cục bộ.
#[derive(Debug, Clone)]
pub enum DownstreamPacket {
    Frame(Bytes),
    Control(BridgeControlEvent),
}

/// Tham số vận hành trình quản lý chiều ra LIVA.
#[derive(Debug, Clone)]
pub struct UpstreamConfig {
    pub device_name: String,
    pub initial_backoff: Duration,
    pub max_backoff: Duration,
}

/// Chạy vòng điều phối chính của kết nối chiều ra LIVA tới khi nhận tín hiệu tắt.
#[allow(clippy::too_many_arguments)]
pub async fn run_upstream_manager(
    cfg: UpstreamConfig,
    store: BridgeStore,
    identity: SelfSignedIdentity,
    mcp_server: Arc<CupMcpServer>,
    mic_mute: Arc<MicMuteState>,
    mut cmd_rx: mpsc::Receiver<UpstreamCommand>,
    status_tx: watch::Sender<BridgeControlEvent>,
    downstream_tx: broadcast::Sender<DownstreamPacket>,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    let device_id = format!("cup-{}", &identity.fingerprint_hex()[..12]);
    let mut paired = match store.load_paired_server() {
        Ok(rec) => rec,
        Err(err) => {
            warn!(error = %err, "không đọc được hồ sơ máy chủ đã ghép, khởi động ở trạng thái chưa ghép");
            emit_control(
                &downstream_tx,
                BridgeControlEvent::Error {
                    code: "STORE_LOAD_FAILED".to_string(),
                    message: err.to_string(),
                    fatal: false,
                },
            );
            None
        }
    };

    let mut attempt: u32 = 0;
    let mut next_backoff = cfg.initial_backoff;
    let mut manual_pair_mode = false;
    let mut in_reconnect_loop = false;

    loop {
        if *shutdown_rx.borrow() {
            break;
        }

        if manual_pair_mode || paired.is_none() {
            let state = if manual_pair_mode {
                ConnectionState::Pairing
            } else {
                ConnectionState::Unpaired
            };
            publish_status(
                &status_tx,
                &downstream_tx,
                state,
                paired.as_ref(),
                0,
                0,
                &mic_mute,
            );

            tokio::select! {
                _ = shutdown_rx.changed() => {
                    if *shutdown_rx.borrow() {
                        break;
                    }
                }
                maybe_cmd = cmd_rx.recv() => {
                    let Some(cmd) = maybe_cmd else {
                        break;
                    };
                    match cmd {
                        UpstreamCommand::PairBegin => {
                            manual_pair_mode = true;
                        }
                        UpstreamCommand::PairCancel => {
                            manual_pair_mode = false;
                        }
                        UpstreamCommand::PairSubmit { host, port, code, server_fp } => {
                            manual_pair_mode = false;
                            publish_status(
                                &status_tx,
                                &downstream_tx,
                                ConnectionState::Pairing,
                                paired.as_ref(),
                                0,
                                0,
                                &mic_mute,
                            );
                            match execute_pairing(
                                &identity,
                                &device_id,
                                &cfg.device_name,
                                &host,
                                port,
                                &code,
                                server_fp.as_deref(),
                            ).await {
                                Ok(new_rec) => {
                                    if let Err(err) = store.save_paired_server(&new_rec) {
                                        emit_pairing_err(&downstream_tx, "STORE_SAVE_FAILED", err.to_string());
                                    } else {
                                        let fp_hex = new_rec.server_fp_hex.clone();
                                        let dev_id = new_rec.device_id.clone();
                                        paired = Some(new_rec);
                                        attempt = 0;
                                        next_backoff = cfg.initial_backoff;
                                        in_reconnect_loop = false;
                                        emit_control(
                                            &downstream_tx,
                                            BridgeControlEvent::PairingResult {
                                                ok: true,
                                                device_id: Some(dev_id),
                                                server_fp: Some(fp_hex),
                                                error_code: None,
                                                message: None,
                                            },
                                        );
                                    }
                                }
                                Err((code_str, msg)) => {
                                    emit_pairing_err(&downstream_tx, code_str, msg);
                                }
                            }
                        }
                        UpstreamCommand::Unpair => {
                            manual_pair_mode = false;
                            if let Err(err) = store.delete_paired_server() {
                                warn!(error = %err, "không xoá được paired_server.json khi unpair");
                            }
                            paired = None;
                            attempt = 0;
                            next_backoff = cfg.initial_backoff;
                            in_reconnect_loop = false;
                        }
                        UpstreamCommand::Reconnect => {
                            manual_pair_mode = false;
                            attempt = 0;
                            next_backoff = cfg.initial_backoff;
                            in_reconnect_loop = false;
                        }
                        UpstreamCommand::RelayFromWeb(_) => {
                            emit_control(
                                &downstream_tx,
                                BridgeControlEvent::Error {
                                    code: "NOT_CONNECTED".to_string(),
                                    message: "chưa kết nối tới LIVA".to_string(),
                                    fatal: false,
                                },
                            );
                        }
                    }
                }
            }
            continue;
        }

        let Some(rec) = paired.clone() else {
            continue;
        };

        attempt = attempt.saturating_add(1);
        // Trong vòng thử nối lại sau khi mất kết nối, giữ nguyên `Reconnecting`
        // để `cup.html` không nhấp nháy về `Connecting` (làm tỉnh nhân vật giữa mỗi nhịp backoff).
        let dial_state = if in_reconnect_loop {
            ConnectionState::Reconnecting
        } else {
            ConnectionState::Connecting
        };
        publish_status(
            &status_tx,
            &downstream_tx,
            dial_state,
            Some(&rec),
            attempt,
            0,
            &mic_mute,
        );

        let session_outcome = run_pinned_session(
            &rec,
            &identity,
            &cfg.device_name,
            &mcp_server,
            &mic_mute,
            &mut cmd_rx,
            &status_tx,
            &downstream_tx,
            &mut shutdown_rx,
        )
        .await;

        match session_outcome {
            SessionOutcome::Shutdown => break,
            SessionOutcome::ResetProgressReconnect => {
                attempt = 0;
                next_backoff = cfg.initial_backoff;
                in_reconnect_loop = false;
            }
            SessionOutcome::ResetAndUnpair | SessionOutcome::UnpairedByServer { .. } => {
                if let SessionOutcome::UnpairedByServer { ref reason } = session_outcome {
                    warn!(reason = %reason, "LIVA từ chối xác thực (token bị thu hồi); chuyển về trạng thái chưa ghép đôi");
                }
                if let Err(err) = store.delete_paired_server() {
                    warn!(error = %err, "không xoá được paired_server.json khi unpair");
                }
                paired = None;
                attempt = 0;
                next_backoff = cfg.initial_backoff;
                manual_pair_mode = false;
                in_reconnect_loop = false;
            }
            SessionOutcome::EnterPairing => {
                manual_pair_mode = true;
                in_reconnect_loop = false;
            }
            SessionOutcome::ImmediatePairSubmit {
                host,
                port,
                code,
                server_fp,
            } => {
                manual_pair_mode = false;
                publish_status(
                    &status_tx,
                    &downstream_tx,
                    ConnectionState::Pairing,
                    paired.as_ref(),
                    0,
                    0,
                    &mic_mute,
                );
                match execute_pairing(
                    &identity,
                    &device_id,
                    &cfg.device_name,
                    &host,
                    port,
                    &code,
                    server_fp.as_deref(),
                )
                .await
                {
                    Ok(new_rec) => {
                        if let Err(err) = store.save_paired_server(&new_rec) {
                            emit_pairing_err(&downstream_tx, "STORE_SAVE_FAILED", err.to_string());
                        } else {
                            let fp_hex = new_rec.server_fp_hex.clone();
                            let dev_id = new_rec.device_id.clone();
                            paired = Some(new_rec);
                            attempt = 0;
                            next_backoff = cfg.initial_backoff;
                            in_reconnect_loop = false;
                            emit_control(
                                &downstream_tx,
                                BridgeControlEvent::PairingResult {
                                    ok: true,
                                    device_id: Some(dev_id),
                                    server_fp: Some(fp_hex),
                                    error_code: None,
                                    message: None,
                                },
                            );
                        }
                    }
                    Err((code_str, msg)) => {
                        emit_pairing_err(&downstream_tx, code_str, msg);
                    }
                }
            }
            SessionOutcome::Disconnected {
                had_handshake,
                fatal,
                reason,
            } => {
                in_reconnect_loop = true;
                warn!(attempt, fatal, reason = %reason, "mất kết nối Body Link tới LIVA");
                if had_handshake && !fatal {
                    attempt = 0;
                    next_backoff = cfg.initial_backoff;
                } else if fatal {
                    // Sau lỗi nghiêm trọng từ server, tăng bậc backoff ngay thay vì quay về mức khởi đầu.
                    next_backoff = next_backoff.saturating_mul(2).min(cfg.max_backoff);
                }
                let wait = compute_backoff_with_jitter(next_backoff, cfg.max_backoff);
                next_backoff = next_backoff.saturating_mul(2).min(cfg.max_backoff);

                publish_status(
                    &status_tx,
                    &downstream_tx,
                    ConnectionState::Reconnecting,
                    Some(&rec),
                    attempt,
                    wait.as_millis() as u64,
                    &mic_mute,
                );

                let sleep = tokio::time::sleep(wait);
                tokio::pin!(sleep);
                tokio::select! {
                    _ = &mut sleep => {}
                    _ = shutdown_rx.changed() => {
                        if *shutdown_rx.borrow() {
                            break;
                        }
                    }
                    maybe_cmd = cmd_rx.recv() => {
                        let Some(cmd) = maybe_cmd else {
                            break;
                        };
                        match cmd {
                            UpstreamCommand::PairBegin => {
                                manual_pair_mode = true;
                                in_reconnect_loop = false;
                            }
                            UpstreamCommand::Unpair => {
                                let _ = store.delete_paired_server();
                                paired = None;
                                attempt = 0;
                                next_backoff = cfg.initial_backoff;
                                in_reconnect_loop = false;
                            }
                            UpstreamCommand::Reconnect => {
                                attempt = 0;
                                next_backoff = cfg.initial_backoff;
                                in_reconnect_loop = false;
                            }
                            UpstreamCommand::PairSubmit { host, port, code, server_fp } => {
                                publish_status(
                                    &status_tx,
                                    &downstream_tx,
                                    ConnectionState::Pairing,
                                    paired.as_ref(),
                                    0,
                                    0,
                                    &mic_mute,
                                );
                                match execute_pairing(
                                    &identity,
                                    &device_id,
                                    &cfg.device_name,
                                    &host,
                                    port,
                                    &code,
                                    server_fp.as_deref(),
                                ).await {
                                    Ok(new_rec) => {
                                        if let Err(err) = store.save_paired_server(&new_rec) {
                                            emit_pairing_err(&downstream_tx, "STORE_SAVE_FAILED", err.to_string());
                                        } else {
                                            let fp_hex = new_rec.server_fp_hex.clone();
                                            let dev_id = new_rec.device_id.clone();
                                            paired = Some(new_rec);
                                            attempt = 0;
                                            next_backoff = cfg.initial_backoff;
                                            in_reconnect_loop = false;
                                            emit_control(
                                                &downstream_tx,
                                                BridgeControlEvent::PairingResult {
                                                    ok: true,
                                                    device_id: Some(dev_id),
                                                    server_fp: Some(fp_hex),
                                                    error_code: None,
                                                    message: None,
                                                },
                                            );
                                        }
                                    }
                                    Err((code_str, msg)) => {
                                        emit_pairing_err(&downstream_tx, code_str, msg);
                                    }
                                }
                            }
                            UpstreamCommand::PairCancel | UpstreamCommand::RelayFromWeb(_) => {}
                        }
                    }
                }
            }
        }
    }
}

enum SessionOutcome {
    Shutdown,
    ResetProgressReconnect,
    ResetAndUnpair,
    UnpairedByServer {
        reason: String,
    },
    EnterPairing,
    ImmediatePairSubmit {
        host: String,
        port: u16,
        code: Zeroizing<String>,
        server_fp: Option<String>,
    },
    Disconnected {
        had_handshake: bool,
        fatal: bool,
        reason: String,
    },
}

#[allow(clippy::too_many_arguments)]
async fn run_pinned_session(
    rec: &PairedServerRecord,
    identity: &SelfSignedIdentity,
    device_name: &str,
    mcp_server: &Arc<CupMcpServer>,
    mic_mute: &Arc<MicMuteState>,
    cmd_rx: &mut mpsc::Receiver<UpstreamCommand>,
    status_tx: &watch::Sender<BridgeControlEvent>,
    downstream_tx: &broadcast::Sender<DownstreamPacket>,
    shutdown_rx: &mut watch::Receiver<bool>,
) -> SessionOutcome {
    let client_cfg = match build_client_config(identity, ServerCertPolicy::Pinned(rec.server_fp)) {
        Ok(cfg) => cfg,
        Err(err) => {
            return SessionOutcome::Disconnected {
                had_handshake: false,
                fatal: false,
                reason: format!("lỗi cấu hình TLS ghim vân tay: {err}"),
            };
        }
    };
    let connector = TlsConnector::from(client_cfg);

    let connect_res = tokio::time::timeout(CONNECT_AND_HANDSHAKE_TIMEOUT, async {
        let tcp = TcpStream::connect((rec.host.as_str(), rec.port))
            .await
            .map_err(|e| format!("lỗi TCP tới {}:{}: {e}", rec.host, rec.port))?;
        tcp.set_nodelay(true)
            .map_err(|e| format!("lỗi TCP_NODELAY: {e}"))?;
        let tls = connector
            .connect(body_link_server_name(), tcp)
            .await
            .map_err(|e| format!("lỗi bắt tay TLS 1.3 ghim vân tay: {e}"))?;
        if tls.get_ref().1.alpn_protocol() != Some(ALPN_PROTOCOL) {
            return Err("ALPN không khớp liva-body-link/1".to_string());
        }
        Ok::<_, String>(tls)
    })
    .await;

    let tls = match connect_res {
        Ok(Ok(stream)) => stream,
        Ok(Err(reason)) => {
            return SessionOutcome::Disconnected {
                had_handshake: false,
                fatal: false,
                reason,
            };
        }
        Err(_) => {
            return SessionOutcome::Disconnected {
                had_handshake: false,
                fatal: false,
                reason: "hết thời gian kết nối TLS 1.3".to_string(),
            };
        }
    };

    let (mut tls_read, mut tls_write) = tokio::io::split(tls);
    let mut read_buf = BytesMut::with_capacity(8192);
    let mut out_seq: u32 = 0;

    let mut hello = BodyLinkMessage::Hello(Hello {
        protocol_major: PROTOCOL_VERSION_MAJOR,
        protocol_minor: PROTOCOL_VERSION_MINOR,
        device_id: rec.device_id.clone(),
        device_name: device_name.to_string(),
        auth_token: rec.auth_token.to_string(),
        capabilities: vec![
            "mic_in".into(),
            "speaker_out".into(),
            "viseme".into(),
            CUP_MCP_CAPABILITY.into(),
            CAPABILITY_MIC_STATUS.into(),
        ],
    });
    let send_res = write_protocol_message(&mut tls_write, &mut out_seq, &hello).await;
    // Xoá ngay bản sao auth_token trong gói HELLO sau khi gửi (SEC-CUP-03).
    if let BodyLinkMessage::Hello(ref mut h) = hello {
        h.auth_token.zeroize();
    }
    if let Err(err) = send_res {
        return SessionOutcome::Disconnected {
            had_handshake: false,
            fatal: false,
            reason: err.to_string(),
        };
    }

    let peer_supports_mic_status = match tokio::time::timeout(
        CONNECT_AND_HANDSHAKE_TIMEOUT,
        read_raw_frame(&mut tls_read, &mut read_buf),
    )
    .await
    {
        Ok(Ok(Some((raw_frame, exact_bytes)))) => {
            let mut parse_buf = BytesMut::from(exact_bytes.as_ref());
            match decode_envelope(&mut parse_buf) {
                Ok(Some(env)) => match env.message {
                    BodyLinkMessage::HelloAck(ack) => {
                        let supports_mic_status = ack
                            .capabilities
                            .iter()
                            .any(|cap| cap == CAPABILITY_MIC_STATUS);
                        info!(
                            server_id = %ack.server_id,
                            supports_mic_status,
                            "đã xác thực HELLO_ACK với LIVA (TLS 1.3 ghim vân tay)"
                        );
                        supports_mic_status
                    }
                    BodyLinkMessage::Error(err) => {
                        emit_control(
                            downstream_tx,
                            BridgeControlEvent::Error {
                                code: format!("{:?}", err.code),
                                message: err.message.clone(),
                                fatal: err.fatal,
                            },
                        );
                        if err.code == ErrorCode::ErrUnauthorized {
                            return SessionOutcome::UnpairedByServer {
                                reason: format!(
                                    "HELLO bị từ chối ({:?}): {}",
                                    err.code, err.message
                                ),
                            };
                        }
                        return SessionOutcome::Disconnected {
                            had_handshake: false,
                            fatal: err.fatal,
                            reason: format!("HELLO bị từ chối ({:?}): {}", err.code, err.message),
                        };
                    }
                    other => {
                        return SessionOutcome::Disconnected {
                            had_handshake: false,
                            fatal: false,
                            reason: format!("chờ HELLO_ACK nhưng nhận {:?}", other.frame_type()),
                        };
                    }
                },
                Ok(None) => {
                    return SessionOutcome::Disconnected {
                        had_handshake: false,
                        fatal: false,
                        reason: format!(
                            "khung {:?} không hoàn chỉnh khi chờ HELLO_ACK",
                            raw_frame.frame_type
                        ),
                    };
                }
                Err(err) => {
                    return SessionOutcome::Disconnected {
                        had_handshake: false,
                        fatal: false,
                        reason: format!("HELLO_ACK không hợp lệ: {err}"),
                    };
                }
            }
        }
        Ok(Ok(None)) => {
            return SessionOutcome::Disconnected {
                had_handshake: false,
                fatal: false,
                reason: "máy chủ đóng kết nối trước HELLO_ACK".to_string(),
            };
        }
        Ok(Err(err)) => {
            return SessionOutcome::Disconnected {
                had_handshake: false,
                fatal: false,
                reason: err.to_string(),
            };
        }
        Err(_) => {
            return SessionOutcome::Disconnected {
                had_handshake: false,
                fatal: false,
                reason: "hết thời gian chờ HELLO_ACK".to_string(),
            };
        }
    };

    publish_status(
        status_tx,
        downstream_tx,
        ConnectionState::Connected,
        Some(rec),
        0,
        0,
        mic_mute,
    );

    // M38 (`QD-BODYLINK-MUTED`): đăng ký theo dõi nút tắt mic TRƯỚC khi gửi ảnh chụp ban đầu
    // để không bỏ lỡ bất kỳ lần bấm nút nào. Chỉ gửi `0x22 MIC_STATUS` khi lõi quảng bá
    // `CAPABILITY_MIC_STATUS` trong `HELLO_ACK` (tương thích ngược với lõi đời cũ).
    let mut mute_rx = mic_mute.subscribe();
    if peer_supports_mic_status {
        let initial_mute = *mute_rx.borrow_and_update();
        let initial_msg = BodyLinkMessage::MicStatus(MicStatusPayload {
            mic_muted: initial_mute.muted,
            seq: initial_mute.seq,
        });
        if let Err(err) = write_protocol_message(&mut tls_write, &mut out_seq, &initial_msg).await {
            return SessionOutcome::Disconnected {
                had_handshake: true,
                fatal: false,
                reason: err.to_string(),
            };
        }
    } else {
        debug!(
            "lõi LIVA đời cũ không quảng bá capability {CAPABILITY_MIC_STATUS}; bỏ qua gửi khung MIC_STATUS để giữ tương thích ngược"
        );
    }

    let mut ping_ticker = tokio::time::interval(HEARTBEAT_INTERVAL);
    ping_ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    // Bỏ qua tick đầu tiên ngay sau kết nối.
    ping_ticker.tick().await;
    let mut last_activity = Instant::now();
    let mut ping_nonce: u64 = 1;
    let (mcp_reply_tx, mut mcp_reply_rx) = mpsc::channel::<BodyLinkMessage>(64);
    let mut mcp_tasks: JoinSet<()> = JoinSet::new();

    loop {
        tokio::select! {
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    let _ = tls_write.shutdown().await;
                    return SessionOutcome::Shutdown;
                }
            }
            mute_changed = mute_rx.changed(), if peer_supports_mic_status => {
                if mute_changed.is_ok() {
                    let snap = *mute_rx.borrow_and_update();
                    let msg = BodyLinkMessage::MicStatus(MicStatusPayload {
                        mic_muted: snap.muted,
                        seq: snap.seq,
                    });
                    if let Err(err) = write_protocol_message(&mut tls_write, &mut out_seq, &msg).await {
                        return SessionOutcome::Disconnected {
                            had_handshake: true,
                            fatal: false,
                            reason: err.to_string(),
                        };
                    }
                }
            }
            Some(mcp_reply) = mcp_reply_rx.recv() => {
                if let Err(err) = write_protocol_message(&mut tls_write, &mut out_seq, &mcp_reply).await {
                    return SessionOutcome::Disconnected {
                        had_handshake: true,
                        fatal: false,
                        reason: err.to_string(),
                    };
                }
            }
            Some(_) = mcp_tasks.join_next(), if !mcp_tasks.is_empty() => {}
            _ = ping_ticker.tick() => {
                if last_activity.elapsed() > HEARTBEAT_MISS_TIMEOUT {
                    let _ = tls_write.shutdown().await;
                    return SessionOutcome::Disconnected {
                        had_handshake: true,
                        fatal: false,
                        reason: "quá hạn heartbeat PONG".to_string(),
                    };
                }
                let hb = HeartbeatPacket {
                    nonce: ping_nonce,
                    timestamp_ms: now_ms(),
                };
                ping_nonce = ping_nonce.wrapping_add(1);
                if let Err(err) = write_protocol_message(&mut tls_write, &mut out_seq, &BodyLinkMessage::Ping(hb)).await {
                    return SessionOutcome::Disconnected {
                        had_handshake: true,
                        fatal: false,
                        reason: err.to_string(),
                    };
                }
            }
            maybe_cmd = cmd_rx.recv() => {
                let Some(cmd) = maybe_cmd else {
                    let _ = tls_write.shutdown().await;
                    return SessionOutcome::Shutdown;
                };
                match cmd {
                    UpstreamCommand::RelayFromWeb(raw_bytes) => {
                        match validate_relay_frame(&raw_bytes, true) {
                            Ok(frame_type) => {
                                if should_block_relay_frame(frame_type, mic_mute.is_muted()) {
                                    debug!(
                                        "chặn khung MIC_IN tại biên TLS upstream vì mic đang tắt"
                                    );
                                    continue;
                                }
                            }
                            Err(err) => {
                                debug!(error = %err, "bỏ qua khung web->liva không hợp lệ");
                                continue;
                            }
                        }
                        if let Err(err) = tls_write.write_all(&raw_bytes).await {
                            return SessionOutcome::Disconnected {
                                had_handshake: true,
                                fatal: false,
                                reason: format!("lỗi ghi khung lên LIVA: {err}"),
                            };
                        }
                        if let Err(err) = tls_write.flush().await {
                            return SessionOutcome::Disconnected {
                                had_handshake: true,
                                fatal: false,
                                reason: format!("lỗi flush TLS tới LIVA: {err}"),
                            };
                        }
                    }
                    UpstreamCommand::PairBegin => {
                        let _ = tls_write.shutdown().await;
                        return SessionOutcome::EnterPairing;
                    }
                    UpstreamCommand::PairSubmit { host, port, code, server_fp } => {
                        let _ = tls_write.shutdown().await;
                        return SessionOutcome::ImmediatePairSubmit { host, port, code, server_fp };
                    }
                    UpstreamCommand::Unpair => {
                        let _ = tls_write.shutdown().await;
                        return SessionOutcome::ResetAndUnpair;
                    }
                    UpstreamCommand::Reconnect => {
                        let _ = tls_write.shutdown().await;
                        return SessionOutcome::ResetProgressReconnect;
                    }
                    UpstreamCommand::PairCancel => {}
                }
            }
            read_res = read_raw_frame(&mut tls_read, &mut read_buf) => {
                match read_res {
                    Ok(Some((raw_frame, exact_bytes))) => {
                        last_activity = Instant::now();
                        match raw_frame.frame_type {
                            FrameType::Ping => {
                                let mut parse_buf = BytesMut::from(exact_bytes.as_ref());
                                if let Ok(Some(env)) = decode_envelope(&mut parse_buf)
                                    && let BodyLinkMessage::Ping(hb) = env.message
                                    && let Err(err) = write_protocol_message(&mut tls_write, &mut out_seq, &BodyLinkMessage::Pong(hb)).await
                                {
                                    return SessionOutcome::Disconnected {
                                        had_handshake: true,
                                        fatal: false,
                                        reason: err.to_string(),
                                    };
                                }
                            }
                            FrameType::Pong => {}
                            FrameType::McpMessage => {
                                mcp_server.handle_raw_frame(
                                    raw_frame.payload,
                                    mcp_reply_tx.clone(),
                                    &mut mcp_tasks,
                                );
                            }
                            ft if is_allowed_liva_to_web(ft) => {
                                let mut fatal_reason: Option<String> = None;
                                if ft == FrameType::Error {
                                    let mut parse_buf = BytesMut::from(exact_bytes.as_ref());
                                    if let Ok(Some(env)) = decode_envelope(&mut parse_buf)
                                        && let BodyLinkMessage::Error(err_payload) = env.message
                                    {
                                        emit_control(
                                            downstream_tx,
                                            BridgeControlEvent::Error {
                                                code: format!("{:?}", err_payload.code),
                                                message: err_payload.message.clone(),
                                                fatal: err_payload.fatal,
                                            },
                                        );
                                        if err_payload.fatal {
                                            fatal_reason = Some(format!(
                                                "LIVA báo lỗi nghiêm trọng ({:?}): {}",
                                                err_payload.code, err_payload.message
                                            ));
                                        }
                                    }
                                }
                                let _ = downstream_tx.send(DownstreamPacket::Frame(exact_bytes));
                                if let Some(reason) = fatal_reason {
                                    let _ = tls_write.shutdown().await;
                                    return SessionOutcome::Disconnected {
                                        had_handshake: true,
                                        fatal: true,
                                        reason,
                                    };
                                }
                            }
                            other => {
                                debug!(frame_type = ?other, "bỏ qua khung LIVA không nằm trong allowlist xuống web");
                            }
                        }
                    }
                    Ok(None) => {
                        return SessionOutcome::Disconnected {
                            had_handshake: true,
                            fatal: false,
                            reason: "LIVA đóng stream TLS sạch".to_string(),
                        };
                    }
                    Err(err) => {
                        return SessionOutcome::Disconnected {
                            had_handshake: true,
                            fatal: false,
                            reason: err.to_string(),
                        };
                    }
                }
            }
        }
    }
}

async fn execute_pairing(
    identity: &SelfSignedIdentity,
    device_id: &str,
    device_name: &str,
    host: &str,
    port: u16,
    code: &str,
    server_fp_hex: Option<&str>,
) -> Result<PairedServerRecord, (&'static str, String)> {
    let trimmed_host = host.trim();
    if trimmed_host.is_empty() || port == 0 {
        return Err((
            "INVALID_PAIR_TARGET",
            "host hoặc port ghép đôi không hợp lệ".to_string(),
        ));
    }
    let pinned_fp: Option<CertFingerprint> =
        match server_fp_hex.map(str::trim).filter(|s| !s.is_empty()) {
            Some(hex_str) => Some(parse_fingerprint_hex(hex_str).map_err(|e| {
                (
                    "INVALID_FINGERPRINT",
                    format!("vân tay server không hợp lệ: {e}"),
                )
            })?),
            None => None,
        };

    let policy = match pinned_fp {
        Some(fp) => ServerCertPolicy::Pinned(fp),
        None => ServerCertPolicy::TrustOnFirstUseForPairing,
    };
    let cfg =
        build_client_config(identity, policy).map_err(|e| ("TLS_CONFIG_ERROR", e.to_string()))?;
    let connector = TlsConnector::from(cfg);

    let tls = tokio::time::timeout(CONNECT_AND_HANDSHAKE_TIMEOUT, async {
        let tcp = TcpStream::connect((trimmed_host, port))
            .await
            .map_err(|e| format!("không kết nối được tới {trimmed_host}:{port}: {e}"))?;
        tcp.set_nodelay(true)
            .map_err(|e| format!("lỗi TCP_NODELAY: {e}"))?;
        let tls = connector
            .connect(body_link_server_name(), tcp)
            .await
            .map_err(|e| format!("bắt tay TLS 1.3 ghép đôi thất bại: {e}"))?;
        Ok::<_, String>(tls)
    })
    .await
    .map_err(|_| ("PAIR_TIMEOUT", "hết thời gian kết nối ghép đôi".to_string()))?
    .map_err(|msg| ("PAIR_CONNECT_FAILED", msg))?;

    let fp_liva = extract_peer_fingerprint(tls.get_ref().1.peer_certificates())
        .map_err(|e| ("PEER_CERT_MISSING", e.to_string()))?;

    let (mut session, pair_start) = ClientPairingSession::start(
        code,
        identity.fingerprint(),
        fp_liva,
        device_id.to_string(),
        device_name.to_string(),
    )
    .map_err(|e| ("PAIR_START_INVALID", e.to_string()))?;

    let (mut tls_read, mut tls_write) = tokio::io::split(tls);
    let mut read_buf = BytesMut::with_capacity(4096);
    let mut seq: u32 = 0;

    write_protocol_message(
        &mut tls_write,
        &mut seq,
        &BodyLinkMessage::PairStart(pair_start),
    )
    .await
    .map_err(|e| ("PAIR_WRITE_FAILED", e.to_string()))?;

    let challenge = read_pairing_step(&mut tls_read, &mut read_buf, "PAIR_CHALLENGE", |msg| {
        if let BodyLinkMessage::PairChallenge(ch) = msg {
            Ok(ch)
        } else {
            Err(msg.frame_type())
        }
    })
    .await?;

    let confirm = session
        .handle_challenge(&challenge)
        .map_err(|e| ("SPAKE2_CHALLENGE_FAILED", e.to_string()))?;

    write_protocol_message(
        &mut tls_write,
        &mut seq,
        &BodyLinkMessage::PairConfirm(confirm),
    )
    .await
    .map_err(|e| ("PAIR_WRITE_FAILED", e.to_string()))?;

    let result = read_pairing_step(&mut tls_read, &mut read_buf, "PAIR_RESULT", |msg| {
        if let BodyLinkMessage::PairResult(res) = msg {
            Ok(res)
        } else {
            Err(msg.frame_type())
        }
    })
    .await?;

    let _ = tls_write.shutdown().await;

    let creds = session
        .verify_result(&result)
        .map_err(|e| ("PAIR_VERIFY_FAILED", e.to_string()))?;

    info!(
        host = %trimmed_host,
        port,
        server_fp = %fingerprint_to_hex(&creds.pinned_server_cert_sha256),
        "ghép đôi SPAKE2 thành công và đã ghim vân tay TLS 1.3"
    );

    Ok(PairedServerRecord {
        host: trimmed_host.to_string(),
        port,
        server_fp: creds.pinned_server_cert_sha256,
        server_fp_hex: fingerprint_to_hex(&creds.pinned_server_cert_sha256),
        device_id: creds.device_id,
        auth_token: Zeroizing::new(creds.device_token),
    })
}

async fn read_pairing_step<R, T, F>(
    reader: &mut R,
    buf: &mut BytesMut,
    expected_name: &str,
    extract: F,
) -> Result<T, (&'static str, String)>
where
    R: AsyncRead + Unpin,
    F: FnOnce(BodyLinkMessage) -> Result<T, FrameType>,
{
    let (_, exact_bytes) = tokio::time::timeout(PAIR_STEP_TIMEOUT, read_raw_frame(reader, buf))
        .await
        .map_err(|_| ("PAIR_TIMEOUT", format!("hết thời gian chờ {expected_name}")))?
        .map_err(|e| ("PAIR_READ_FAILED", e.to_string()))?
        .ok_or_else(|| {
            (
                "PAIR_EOF",
                format!("máy chủ đóng kết nối trước {expected_name}"),
            )
        })?;

    let mut parse_buf = BytesMut::from(exact_bytes.as_ref());
    let env = decode_envelope(&mut parse_buf)
        .map_err(|e| ("PAIR_CODEC_ERROR", e.to_string()))?
        .ok_or_else(|| {
            (
                "PAIR_CODEC_ERROR",
                "khung ghép đôi không hoàn chỉnh".to_string(),
            )
        })?;

    match env.message {
        BodyLinkMessage::Error(err) => Err((
            "SERVER_PAIR_ERROR",
            format!("{:?}: {}", err.code, err.message),
        )),
        other => extract(other).map_err(|got| {
            (
                "UNEXPECTED_PAIR_FRAME",
                format!("chờ {expected_name} nhưng nhận {:?}", got.as_str()),
            )
        }),
    }
}

async fn write_protocol_message<W: AsyncWrite + Unpin>(
    writer: &mut W,
    seq: &mut u32,
    msg: &BodyLinkMessage,
) -> Result<(), BridgeError> {
    let used = *seq;
    let raw = encode_envelope(used, msg).map_err(|e| BridgeError::Codec(e.to_string()))?;
    // Bọc buffer byte dây dẫn bằng Zeroizing để tự xoá bộ nhớ khi khung chứa auth_token/SPAKE2 drop (SEC-CUP-03).
    let raw_zeroized = Zeroizing::new(Vec::from(raw));
    *seq = used.wrapping_add(1);
    writer.write_all(&raw_zeroized).await?;
    writer.flush().await?;
    Ok(())
}

/// Đọc đúng 1 khung Body Link v1 nguyên bản, trả kèm buffer byte gốc để chuyển tiếp giữ nguyên `seq_id`.
async fn read_raw_frame<R: AsyncRead + Unpin>(
    reader: &mut R,
    buf: &mut BytesMut,
) -> Result<Option<(RawFrame, Bytes)>, BridgeError> {
    loop {
        if buf.len() >= HEADER_BYTES {
            let payload_len = u32::from_le_bytes([buf[8], buf[9], buf[10], buf[11]]) as usize;
            if payload_len > MAX_PAYLOAD_BYTES {
                return Err(BridgeError::Codec(format!(
                    "khung vượt trần {MAX_PAYLOAD_BYTES}: {payload_len}"
                )));
            }
            if buf.len() >= HEADER_BYTES + payload_len {
                let exact_bytes = buf.split_to(HEADER_BYTES + payload_len).freeze();
                let mut parse_buf = BytesMut::from(exact_bytes.as_ref());
                let raw_frame = RawFrame::decode(&mut parse_buf)
                    .map_err(|e| BridgeError::Codec(e.to_string()))?
                    .ok_or_else(|| BridgeError::Codec("khung không hoàn chỉnh".to_string()))?;
                return Ok(Some((raw_frame, exact_bytes)));
            }
        }
        let n = reader.read_buf(buf).await?;
        if n == 0 {
            if buf.is_empty() {
                return Ok(None);
            }
            return Err(BridgeError::Codec(
                "stream đóng đột ngột giữa khung Body Link".to_string(),
            ));
        }
    }
}

fn publish_status(
    status_tx: &watch::Sender<BridgeControlEvent>,
    downstream_tx: &broadcast::Sender<DownstreamPacket>,
    connection: ConnectionState,
    paired: Option<&PairedServerRecord>,
    attempt: u32,
    backoff_ms: u64,
    mic_mute: &MicMuteState,
) {
    let event = BridgeControlEvent::Status {
        connection,
        paired: paired.is_some(),
        server_host: paired.map(|p| p.host.clone()),
        server_port: paired.map(|p| p.port),
        server_fp: paired.map(|p| p.server_fp_hex.clone()),
        attempt,
        backoff_ms,
        mic_muted: mic_mute.is_muted(),
    };
    let _ = status_tx.send(event.clone());
    let _ = downstream_tx.send(DownstreamPacket::Control(event));
}

fn emit_control(downstream_tx: &broadcast::Sender<DownstreamPacket>, event: BridgeControlEvent) {
    let _ = downstream_tx.send(DownstreamPacket::Control(event));
}

fn emit_pairing_err(
    downstream_tx: &broadcast::Sender<DownstreamPacket>,
    code: &str,
    message: String,
) {
    emit_control(
        downstream_tx,
        BridgeControlEvent::PairingResult {
            ok: false,
            device_id: None,
            server_fp: None,
            error_code: Some(code.to_string()),
            message: Some(message),
        },
    );
}

/// Tính khoảng chờ nối lại theo backoff mũ kèm jitter trong `[75%, 100%]` của khoảng kẹp
/// trong `[MIN_BACKOFF_FLOOR, max.max(MIN_BACKOFF_FLOOR)]`.
///
/// Bảo toàn sàn 250 ms ngay cả khi caller truyền `0`, và bảo toàn jitter ngay cả khi chạm trần `max`.
pub fn compute_backoff_with_jitter(base: Duration, max: Duration) -> Duration {
    let effective_max = max.max(MIN_BACKOFF_FLOOR);
    let capped = base.max(MIN_BACKOFF_FLOOR).min(effective_max);
    let cap_ms = capped.as_millis().min(u128::from(u64::MAX)) as u64;
    let floor_ms = MIN_BACKOFF_FLOOR.as_millis() as u64;
    if cap_ms <= floor_ms {
        return MIN_BACKOFF_FLOOR;
    }
    let low_ms = ((cap_ms.saturating_mul(3)) / 4).max(floor_ms);
    let sampled_ms = OsRng.gen_range(low_ms..=cap_ms);
    Duration::from_millis(sampled_ms)
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Kiểm tra địa chỉ bind loopback cho HTTP/WS nội bộ; dùng lại khi xác thực `SocketAddr`.
pub fn ensure_loopback_bind(addr: SocketAddr) -> Result<(), BridgeError> {
    if !addr.ip().is_loopback() {
        return Err(BridgeError::NonLoopbackBind(addr));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn backoff_keeps_jitter_even_at_max_cap() {
        assert_eq!(
            compute_backoff_with_jitter(Duration::ZERO, Duration::ZERO),
            MIN_BACKOFF_FLOOR
        );
        assert!(
            compute_backoff_with_jitter(Duration::from_millis(10), Duration::from_secs(30))
                >= MIN_BACKOFF_FLOOR
        );

        let max = Duration::from_secs(30);
        let mut seen = HashSet::new();
        for _ in 0..32 {
            let d = compute_backoff_with_jitter(max, max);
            assert!(d >= Duration::from_millis(22_500));
            assert!(d <= max);
            seen.insert(d.as_millis());
        }
        // Với khoảng rộng 7500 ms qua 32 lần lấy mẫu ngẫu nhiên, xác suất trùng 1 giá trị gần như bằng 0.
        assert!(seen.len() > 1);
    }
}
