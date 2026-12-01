//! Bộ kiểm thử end-to-end Rust cho `liva-sim` và `liva-body-link` (M15-B3).

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::PathBuf;
use std::time::Duration;

use liva_body_link::{
    AckPlaying, BodyLinkMessage, BrainState, ErrorCode, Flush, FlushReason, HeartbeatPacket,
    McpMessage, MicIn, PresencePayload, PresenceSource, PresenceState,
};
use liva_body_sim::{SimClient, SimConfig, SimServer};
use serde_json::json;

fn test_config() -> SimConfig {
    let mut cfg = SimConfig {
        allow_insecure_loopback_dev: true,
        chunk_pace: Duration::from_millis(25),
        think_delay: Duration::from_millis(20),
        mic_trigger_frames: 3,
        ..SimConfig::default()
    };
    let data_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("testdata");
    cfg.load_clip_from_files(
        &data_dir.join("sample_reply.wav"),
        &data_dir.join("sample_reply.visemes.json"),
    )
    .expect("nạp sample_reply.wav + visemes.json");
    cfg
}

fn loopback_ephemeral() -> SocketAddr {
    SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0)
}

#[tokio::test]
async fn q5_plaintext_rejected_by_default_and_on_non_loopback() {
    // 1. Tắt mặc định (fail-closed)
    let default_cfg = SimConfig::default();
    assert!(!default_cfg.allow_insecure_loopback_dev);
    assert!(
        SimServer::bind_plaintext_loopback(loopback_ephemeral(), default_cfg)
            .await
            .is_err()
    );

    // 2. Kể cả khi bật cờ dev, mọi địa chỉ ngoài loopback vẫn phải bị từ chối
    for bad_addr in [
        SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0),
        SocketAddr::new(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 20)), 9443),
        SocketAddr::new(IpAddr::V6(Ipv6Addr::UNSPECIFIED), 0),
    ] {
        let mut cfg = test_config();
        cfg.allow_insecure_loopback_dev = true;
        assert!(
            SimServer::bind_plaintext_loopback(bad_addr, cfg)
                .await
                .is_err(),
            "{bad_addr} phải bị từ chối ở chế độ không mã hoá"
        );
    }

    assert!(
        SimClient::connect_plaintext_loopback(
            SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5)), 9443),
            true
        )
        .await
        .is_err()
    );
}

#[tokio::test]
async fn e2e_full_turn_state_viseme_before_speaker_and_ack_playing() {
    let server = SimServer::bind_plaintext_loopback(loopback_ephemeral(), test_config())
        .await
        .expect("bind liva-sim");
    let addr = server.local_addr();

    let mut client = SimClient::connect_plaintext_loopback(addr, true)
        .await
        .expect("connect");
    let ack = client
        .handshake("cup-e2e-1", "dev-sim-token")
        .await
        .expect("handshake");
    assert_eq!(ack.server_id, "liva-sim");

    // Khung đầu sau HELLO_ACK là State(Idle)
    let init_state = client.recv_timeout(Duration::from_secs(2)).await.unwrap();
    assert!(matches!(
        init_state.message,
        BodyLinkMessage::State(s) if s.state == BrainState::Idle
    ));

    // Gửi 3 khung MIC_IN (20 ms @ 16 kHz = 320 mẫu i16 mỗi khung)
    for i in 0..3u64 {
        client
            .send(&BodyLinkMessage::MicIn(MicIn {
                timestamp_ms: 1_000 + i * 20,
                samples: vec![128i16; 320],
            }))
            .await
            .unwrap();
    }

    let mut states = Vec::new();
    let mut saw_viseme = false;
    let mut speaker_chunks = Vec::new();

    loop {
        let env = client.recv_timeout(Duration::from_secs(3)).await.unwrap();
        match env.message {
            BodyLinkMessage::State(s) => {
                states.push(s.state);
                if s.state == BrainState::Idle && !speaker_chunks.is_empty() {
                    break;
                }
            }
            BodyLinkMessage::Viseme(v) => {
                assert!(
                    speaker_chunks.is_empty(),
                    "VISEME bắt buộc phải đến TRƯỚC SPEAKER_OUT đầu tiên"
                );
                assert_eq!(v.turn_epoch, 1);
                assert_eq!(v.base_seq_id, 0);
                assert!(!v.visemes.is_empty());
                saw_viseme = true;
            }
            BodyLinkMessage::SpeakerOut(sp) => {
                assert!(saw_viseme, "nhận SPEAKER_OUT trước VISEME");
                assert_eq!(sp.turn_epoch, 1);
                assert_eq!(sp.sample_rate, 24_000);
                speaker_chunks.push(sp.chunk_seq);

                // Gửi ACK_PLAYING lại cho LIVA
                client
                    .send(&BodyLinkMessage::AckPlaying(AckPlaying {
                        turn_epoch: sp.turn_epoch,
                        played_seq_id: sp.chunk_seq,
                    }))
                    .await
                    .unwrap();
            }
            other => panic!("khung bất ngờ trong lượt bình thường: {other:?}"),
        }
    }

    assert_eq!(
        states,
        vec![
            BrainState::Listening,
            BrainState::Thinking,
            BrainState::Speaking,
            BrainState::Idle,
        ]
    );
    // 1.2s WAV chia từng chunk 100ms = 12 chunks (0..11)
    assert_eq!(speaker_chunks, (0..12u32).collect::<Vec<_>>());

    tokio::time::sleep(Duration::from_millis(50)).await;
    let stats = server.stats();
    assert_eq!(stats.mic_frames_received, 3);
    assert_eq!(stats.last_ack_playing, Some((1, 11)));

    server.shutdown();
}

#[tokio::test]
async fn e2e_flush_stops_speaker_immediately() {
    let mut cfg = test_config();
    cfg.chunk_pace = Duration::from_millis(80);
    let server = SimServer::bind_plaintext_loopback(loopback_ephemeral(), cfg)
        .await
        .unwrap();
    let mut client = SimClient::connect_plaintext_loopback(server.local_addr(), true)
        .await
        .unwrap();
    client
        .handshake("cup-flush", "dev-sim-token")
        .await
        .unwrap();
    let _ = client.recv_timeout(Duration::from_secs(2)).await.unwrap(); // Idle

    for i in 0..3u64 {
        client
            .send(&BodyLinkMessage::MicIn(MicIn {
                timestamp_ms: i * 20,
                samples: vec![64i16; 320],
            }))
            .await
            .unwrap();
    }

    // Đợi nhận chunk loa đầu tiên rồi gửi ngay FLUSH
    loop {
        let env = client.recv_timeout(Duration::from_secs(3)).await.unwrap();
        if let BodyLinkMessage::SpeakerOut(sp) = env.message {
            assert_eq!(sp.turn_epoch, 1);
            client
                .send(&BodyLinkMessage::Flush(Flush {
                    min_turn_epoch: 1,
                    reason: FlushReason::UserStop,
                }))
                .await
                .unwrap();
            break;
        }
    }

    let mut saw_flush = false;
    let mut saw_interrupted = false;
    let mut remaining_chunks = 0usize;

    loop {
        let env = client.recv_timeout(Duration::from_secs(2)).await.unwrap();
        match env.message {
            BodyLinkMessage::SpeakerOut(_) => remaining_chunks += 1,
            BodyLinkMessage::Flush(f) => {
                assert!(f.min_turn_epoch >= 2);
                saw_flush = true;
            }
            BodyLinkMessage::State(s) if s.state == BrainState::Interrupted => {
                saw_interrupted = true;
            }
            BodyLinkMessage::State(s) if s.state == BrainState::Idle => break,
            _ => {}
        }
    }

    assert!(saw_flush, "phải nhận lại FLUSH xác nhận");
    assert!(saw_interrupted, "phải nhận State::Interrupted");
    assert!(
        remaining_chunks < 4,
        "sau FLUSH không được phát hết cả 12 chunk (còn {remaining_chunks})"
    );
    // Đảm bảo không còn chunk trôi nổi nào rơi ra thêm
    assert!(
        client
            .try_recv_timeout(Duration::from_millis(180))
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(server.stats().flushes_handled, 1);
    server.shutdown();
}

#[tokio::test]
async fn e2e_heartbeat_ping_pong_and_presence_does_not_trigger_llm() {
    let server = SimServer::bind_plaintext_loopback(loopback_ephemeral(), test_config())
        .await
        .unwrap();
    let mut client = SimClient::connect_plaintext_loopback(server.local_addr(), true)
        .await
        .unwrap();
    client.handshake("cup-hb", "dev-sim-token").await.unwrap();
    let _ = client.recv_timeout(Duration::from_secs(2)).await.unwrap(); // Idle

    // PRESENCE chỉ ghi nhận trạng thái, TUYỆT ĐỐI không kích lượt nói (QD-BODYLINK Q3)
    client
        .send(&BodyLinkMessage::Presence(PresencePayload {
            state: PresenceState::Present,
            source: PresenceSource::Mmwave,
            confidence: Some(0.95),
            timestamp_ms: 5_000,
        }))
        .await
        .unwrap();

    assert!(
        client
            .try_recv_timeout(Duration::from_millis(120))
            .await
            .unwrap()
            .is_none(),
        "PRESENCE không được phát State(Thinking/Speaking) hay SpeakerOut"
    );

    // PING -> PONG giữ nguyên nonce & timestamp_ms
    let hb = HeartbeatPacket {
        nonce: 0xDEAD_BEEF_CAFE_BABEu64,
        timestamp_ms: 999_111,
    };
    client.send(&BodyLinkMessage::Ping(hb)).await.unwrap();
    let pong = client.recv_timeout(Duration::from_secs(2)).await.unwrap();
    assert_eq!(pong.message, BodyLinkMessage::Pong(hb));

    let st = server.stats();
    assert_eq!(st.last_presence, Some(PresenceState::Present));
    assert_eq!(st.turns_started, 0);
    server.shutdown();
}

#[tokio::test]
async fn e2e_single_connection_device_busy_and_same_device_supersede() {
    let server = SimServer::bind_plaintext_loopback(loopback_ephemeral(), test_config())
        .await
        .unwrap();
    let addr = server.local_addr();

    // 1. Cốc 1 kết nối thành công
    let mut cup_a = SimClient::connect_plaintext_loopback(addr, true)
        .await
        .unwrap();
    cup_a.handshake("cup-alpha", "dev-sim-token").await.unwrap();
    let _ = cup_a.recv_timeout(Duration::from_secs(2)).await.unwrap();

    // 2. Cốc 2 (device_id khác) phải bị từ chối với ERR_DEVICE_BUSY (QD-BODYLINK Q2)
    let mut cup_b = SimClient::connect_plaintext_loopback(addr, true)
        .await
        .unwrap();
    let err_b = cup_b
        .handshake("cup-beta", "dev-sim-token")
        .await
        .expect_err("device_id khác phải bị từ chối khi đang bận");
    assert!(err_b.contains("ErrDeviceBusy"), "lỗi thực tế: {err_b}");

    // 3. Kết nối mới cùng device_id ("cup-alpha") phải thay thế kết nối cũ
    let mut cup_a_new = SimClient::connect_plaintext_loopback(addr, true)
        .await
        .unwrap();
    cup_a_new
        .handshake("cup-alpha", "dev-sim-token")
        .await
        .unwrap();
    let _ = cup_a_new
        .recv_timeout(Duration::from_secs(2))
        .await
        .unwrap();

    let kicked = cup_a.recv_timeout(Duration::from_secs(2)).await.unwrap();
    assert!(matches!(
        kicked.message,
        BodyLinkMessage::Error(e) if e.code == ErrorCode::ErrSessionSuperseded && e.fatal
    ));

    server.shutdown();
}

#[tokio::test]
async fn e2e_multiplexed_mcp_cup_tools_over_same_connection() {
    let server = SimServer::bind_plaintext_loopback(loopback_ephemeral(), test_config())
        .await
        .unwrap();
    let mut cup = SimClient::connect_plaintext_loopback(server.local_addr(), true)
        .await
        .unwrap();
    cup.handshake("cup-mcp", "dev-sim-token").await.unwrap();
    let _ = cup.recv_timeout(Duration::from_secs(2)).await.unwrap(); // Idle

    // Phía Cốc chạy vòng nhận MCP trên chính kết nối đang mở để xử lý `cup_set_led`
    let cup_task = tokio::spawn(async move {
        let req_env = cup.recv_timeout(Duration::from_secs(2)).await.unwrap();
        let BodyLinkMessage::McpMessage(mcp) = req_env.message else {
            panic!("chờ MCP_MESSAGE nhưng nhận {:?}", req_env.message);
        };
        assert_eq!(mcp.payload["method"], "tools/call");
        assert_eq!(mcp.payload["params"]["name"], "cup_set_led");

        cup.send(&BodyLinkMessage::McpMessage(McpMessage {
            payload: json!({
                "jsonrpc": "2.0",
                "id": mcp.payload["id"],
                "result": {
                    "content": [{ "type": "text", "text": "led=thinking ok" }],
                    "isError": false
                }
            }),
        }))
        .await
        .unwrap();
        cup
    });

    let resp = server
        .call_mcp(
            "mcp-1",
            "tools/call",
            Some(json!({
                "name": "cup_set_led",
                "arguments": { "mode": "thinking" }
            })),
            Duration::from_secs(2),
        )
        .await
        .expect("nhận MCP response trên cùng kết nối");

    assert_eq!(resp["id"], "mcp-1");
    assert_eq!(resp["result"]["isError"], false);
    assert_eq!(server.stats().mcp_responses.len(), 1);

    let _cup = cup_task.await.unwrap();
    server.shutdown();
}

#[tokio::test]
async fn e2e_rejects_unauthorized_and_pre_handshake_frames() {
    let server = SimServer::bind_plaintext_loopback(loopback_ephemeral(), test_config())
        .await
        .unwrap();
    let addr = server.local_addr();

    // Token sai -> ErrUnauthorized
    let mut bad_auth = SimClient::connect_plaintext_loopback(addr, true)
        .await
        .unwrap();
    let err = bad_auth
        .handshake("cup-bad", "wrong-token")
        .await
        .unwrap_err();
    assert!(err.contains("ErrUnauthorized"), "lỗi thực tế: {err}");

    // Gửi MIC_IN trước HELLO -> ErrHandshakeRequired
    let mut no_hello = SimClient::connect_plaintext_loopback(addr, true)
        .await
        .unwrap();
    no_hello
        .send(&BodyLinkMessage::MicIn(MicIn {
            timestamp_ms: 1,
            samples: vec![0, 1],
        }))
        .await
        .unwrap();
    let env = no_hello.recv_timeout(Duration::from_secs(2)).await.unwrap();
    assert!(matches!(
        env.message,
        BodyLinkMessage::Error(e) if e.code == ErrorCode::ErrHandshakeRequired && e.fatal
    ));

    server.shutdown();
}
