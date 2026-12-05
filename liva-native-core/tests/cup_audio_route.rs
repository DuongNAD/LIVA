//! Kiểm thử E2E TLS 1.3 mTLS cho M23 B6b (`CUP-AUDIO-ROUTE`).
//!
//! Chạy với feature dev `test-voice-hooks` (không bật mặc định, không dùng biến môi trường):
//! `cargo test -p liva-native-core --features test-voice-hooks --test cup_audio_route -j 2 -- --test-threads 2`

use std::collections::VecDeque;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use liva_body_link::{
    AckPlaying, BodyLinkMessage, BrainState, Envelope, ErrorCode, Flush, FlushReason,
    HeartbeatPacket, Hello, IdentityRole, MicIn, PROTOCOL_VERSION_MAJOR, PROTOCOL_VERSION_MINOR,
    PresencePayload, PresenceSource, PresenceState, SelfSignedIdentity,
};
use liva_body_sim::SimClient;
use liva_native_core::crypto::EncryptionEngine;
use liva_native_core::cup::{
    ActiveVoiceRoute, CupConfig, CupHandle, CupServer, CupServerOptions, VoiceRouteController,
};
use liva_native_core::webrtc::pipeline::{TestTtsAudio, TestVoiceHooks};
use liva_native_core::webrtc::session::{VoiceSessionAudio, VoiceSessionOptions};
use liva_native_core::webrtc::vad::VadEvent;
use liva_native_core::{AppState, db, stt, tts};

fn loopback_ephemeral() -> SocketAddr {
    SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0)
}

fn minimal_app_state() -> Arc<AppState> {
    let db = db::DatabasePool::new_in_memory().expect("in-memory database");
    let stt_manager = stt::SttManager::new("non-existent-model");
    let mock_capturer = Arc::new(liva_native_core::vision::capture::MockScreenCapturer::new(
        64,
        64,
        liva_native_core::vision::capture::PixelFormat::Rgba,
    ));

    Arc::new(AppState {
        db,
        crypto: EncryptionEngine::new_rescue("cup-audio-e2e-master-key-01234567"),
        stt: tokio::sync::Mutex::new(stt_manager),
        tts: tokio::sync::Mutex::new(None),
        tts_player: tts::audio::TtsAudioPlayer::new(None),
        llm: AppState::mock_llm(),
        vad: tokio::sync::Mutex::new(None),
        denoiser: tokio::sync::Mutex::new(None),
        turn_shadow: tokio::sync::Mutex::new(None),
        aec: tokio::sync::Mutex::new(None),
        mcp_server: Arc::new(liva_native_core::mcp::server::NativeMcpServer::new(
            "test_vault",
        )),
        embedder: AppState::empty_embedder(),
        vision: tokio::sync::Mutex::new(liva_native_core::vision::VisionManager::new(
            mock_capturer,
            liva_native_core::vision::VisionConfig::default(),
        )),
        active_recall: Arc::new(liva_native_core::active_recall::ActiveRecallManager::new()),
        cua: AppState::mock_cua(),
    })
}

fn cup_config(dir: &tempfile::TempDir) -> CupConfig {
    CupConfig {
        trust_store_path: dir.path().join("cup_trust.enc"),
        ..CupConfig::for_bind(loopback_ephemeral())
    }
}

async fn start_cup_server(
    dir: &tempfile::TempDir,
    app_state: Arc<AppState>,
    hooks: Option<TestVoiceHooks>,
    test_mic_delay: Option<Duration>,
    test_default_aec_on: bool,
) -> (CupServer, CupHandle, Arc<VoiceRouteController>) {
    let route = Arc::new(VoiceRouteController::new());
    let crypto = app_state.crypto.clone();
    let srv = CupServer::start_with_options(
        cup_config(dir),
        crypto,
        CupServerOptions {
            app_state: Some(app_state),
            voice_route: Some(Arc::clone(&route)),
            test_voice_hooks: hooks,
            test_mic_delay,
            test_default_aec_on,
        },
    )
    .await
    .expect("start CupServer for M23 E2E");
    let handle = srv.handle();
    (srv, handle, route)
}

async fn pair_and_connect(
    handle: &CupHandle,
    device_id: &str,
    device_name: &str,
    capabilities: Vec<String>,
) -> (SimClient, liva_body_link::HelloAck) {
    let ticket = handle
        .pair_start(Some("127.0.0.1"))
        .expect("pair_start ticket");
    let id = SelfSignedIdentity::generate(device_id, IdentityRole::Client).expect("cup identity");
    let fp_server = handle.server_fingerprint();
    let creds = SimClient::pair_tls(
        handle.local_addr(),
        &id,
        Some(fp_server),
        device_id,
        device_name,
        &ticket.code,
    )
    .await
    .expect("pair_tls");

    let mut client = SimClient::connect_tls_pinned(handle.local_addr(), &id, fp_server)
        .await
        .expect("connect_tls_pinned");
    client
        .send(&BodyLinkMessage::Hello(Hello {
            protocol_major: PROTOCOL_VERSION_MAJOR,
            protocol_minor: PROTOCOL_VERSION_MINOR,
            device_id: creds.device_id.clone(),
            device_name: device_name.to_string(),
            auth_token: creds.device_token.clone(),
            capabilities,
        }))
        .await
        .expect("send HELLO");
    let ack_env = client
        .recv_timeout(Duration::from_secs(3))
        .await
        .expect("recv HELLO_ACK");
    let BodyLinkMessage::HelloAck(ack) = ack_env.message else {
        panic!("expected HELLO_ACK, got {:?}", ack_env.message.frame_type());
    };
    (client, ack)
}

/// Tạo mẫu `MIC_IN` 1024 sample (~64 ms ở 16 kHz) với biên độ đều trong ngưỡng xác định để test VAD nhận biết.
fn marker_mic_in(timestamp_ms: u64, amplitude: i16) -> BodyLinkMessage {
    BodyLinkMessage::MicIn(MicIn {
        timestamp_ms,
        samples: vec![amplitude; 1024],
    })
}

fn build_amplitude_vad_hook() -> Arc<dyn Fn(&[f32]) -> Vec<(VadEvent, f32)> + Send + Sync> {
    let in_speech = Arc::new(AtomicBool::new(false));
    Arc::new(move |samples: &[f32]| {
        let peak = samples.iter().fold(0.0f32, |acc, &s| acc.max(s.abs()));
        if peak >= 0.72 {
            in_speech.store(true, Ordering::SeqCst);
            vec![
                (VadEvent::SpeechStart, 0.99),
                (VadEvent::SpeechSustained { speech_frames: 8 }, 0.99),
            ]
        } else if peak >= 0.50 {
            if !in_speech.swap(true, Ordering::SeqCst) {
                vec![(VadEvent::SpeechStart, 0.99)]
            } else {
                Vec::new()
            }
        } else if peak <= 0.10 {
            if in_speech.swap(false, Ordering::SeqCst) {
                vec![(VadEvent::SpeechEnd, 0.99)]
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        }
    })
}

#[tokio::test]
async fn cup_audio_full_turn_viseme_before_speaker_and_ack_playing_core_seq_id() {
    let dir = tempfile::tempdir().expect("tempdir");
    let app_state = minimal_app_state();

    let ack_log: Arc<Mutex<Vec<(u32, u32, bool, Option<String>)>>> =
        Arc::new(Mutex::new(Vec::new()));
    let ack_log_cb = Arc::clone(&ack_log);

    // Tạo 2 chunk TTS (3600 mẫu @ 24 kHz = 150 ms => `speaker_frames` chia thành 2 gói seq 0 và 1).
    let hooks = TestVoiceHooks {
        vad: Some(build_amplitude_vad_hook()),
        stt: Some(Arc::new(|_| Ok(Some("xin chào lyra".to_string())))),
        llm: Some(Arc::new(|_| Ok(vec!["Chào bạn hôm nay nhé.".to_string()]))),
        tts: Some(Arc::new(|_| {
            Ok(TestTtsAudio {
                samples: vec![0.25; 3_600],
                sample_rate: 24_000,
                phonemes: Some("maoi".to_string()),
            })
        })),
        on_ack_playing: Some(Arc::new(move |epoch, seq_id, accepted, heard| {
            ack_log_cb
                .lock()
                .expect("ack log")
                .push((epoch, seq_id, accepted, heard));
        })),
        tts_chunk_delay: None,
    };

    let (srv, handle, route) = start_cup_server(&dir, app_state, Some(hooks), None, false).await;
    assert_eq!(route.current(), ActiveVoiceRoute::Desktop);

    let (mut client, ack) = pair_and_connect(
        &handle,
        "cup-m23-t1",
        "Cup Audio E2E",
        vec![
            "audio_s16le".to_string(),
            "viseme_v1".to_string(),
            "hardware_aec".to_string(),
            "presence_v1".to_string(),
        ],
    )
    .await;
    assert!(ack.capabilities.contains(&"audio_s16le".to_string()));
    assert!(ack.capabilities.contains(&"viseme_v1".to_string()));
    assert_eq!(
        route.current(),
        ActiveVoiceRoute::Cup {
            device_id: "cup-m23-t1".to_string(),
            session_id: 1,
        }
    );

    let initial_state = client
        .recv_timeout(Duration::from_secs(3))
        .await
        .expect("initial STATE");
    assert!(matches!(
        initial_state.message,
        BodyLinkMessage::State(ref s) if s.state == BrainState::Idle
    ));

    // Gửi 1 lượt mic: start (~0.6) -> speech (~0.3) -> silence (~0.0) (> MIN_TURN_SAMPLES = 1600).
    client
        .send(&marker_mic_in(100, 20_000))
        .await
        .expect("mic start");
    client
        .send(&marker_mic_in(164, 10_000))
        .await
        .expect("mic speech");
    client.send(&marker_mic_in(228, 0)).await.expect("mic end");

    let mut received: Vec<Envelope> = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut saw_speaking_audio = false;
    loop {
        assert!(
            Instant::now() < deadline,
            "timeout waiting full turn: {received:?}"
        );
        let env = client
            .recv_timeout(Duration::from_secs(2))
            .await
            .expect("recv turn frame");
        let is_done = matches!(
            env.message,
            BodyLinkMessage::State(ref s) if s.state == BrainState::Idle && saw_speaking_audio
        );
        if matches!(env.message, BodyLinkMessage::SpeakerOut(_)) {
            saw_speaking_audio = true;
        }
        received.push(env);
        if is_done {
            break;
        }
    }

    let states: Vec<BrainState> = received
        .iter()
        .filter_map(|e| match &e.message {
            BodyLinkMessage::State(s) => Some(s.state),
            _ => None,
        })
        .collect();
    assert!(
        states.contains(&BrainState::Listening),
        "states: {states:?}"
    );
    assert!(states.contains(&BrainState::Thinking), "states: {states:?}");
    assert!(states.contains(&BrainState::Speaking), "states: {states:?}");
    assert_eq!(states.last(), Some(&BrainState::Idle));

    let viseme_pos = received
        .iter()
        .position(|e| matches!(e.message, BodyLinkMessage::Viseme(_)))
        .expect("must emit VISEME");
    let first_speaker_pos = received
        .iter()
        .position(|e| matches!(e.message, BodyLinkMessage::SpeakerOut(_)))
        .expect("must emit SPEAKER_OUT");
    assert!(
        viseme_pos < first_speaker_pos,
        "VISEME (pos {viseme_pos}) must precede SPEAKER_OUT (pos {first_speaker_pos})"
    );

    let BodyLinkMessage::Viseme(ref viseme) = received[viseme_pos].message else {
        unreachable!();
    };
    assert!(viseme.validate().is_ok(), "viseme timeline must validate");

    let speaker_envs: Vec<&Envelope> = received
        .iter()
        .filter(|e| matches!(e.message, BodyLinkMessage::SpeakerOut(_)))
        .collect();
    assert_eq!(speaker_envs.len(), 2, "expected 2 chunks (seq 0 and 1)");

    let mut turn_epoch = 0;
    let mut last_chunk_seq = 0;
    for (idx, env) in speaker_envs.iter().enumerate() {
        let BodyLinkMessage::SpeakerOut(ref spk) = env.message else {
            unreachable!();
        };
        if idx == 0 {
            turn_epoch = spk.turn_epoch;
            assert_eq!(viseme.turn_epoch, spk.turn_epoch);
            assert_eq!(viseme.base_seq_id, spk.chunk_seq);
        } else {
            assert_eq!(spk.turn_epoch, turn_epoch);
        }
        assert_eq!(
            spk.chunk_seq, idx as u32,
            "chunk_seq phải đúng theo core seq_id bắt đầu từ 0"
        );
        assert_ne!(
            env.seq_id, spk.chunk_seq,
            "chunk_seq không được trùng Envelope.seq_id của Body Link"
        );
        assert_eq!(spk.sample_rate, 24_000);
        last_chunk_seq = spk.chunk_seq;
    }

    // Negative control: ACK sai turn_epoch phải bị actor bỏ qua (`accepted == false`, `heard_reply == None`).
    client
        .send(&BodyLinkMessage::AckPlaying(AckPlaying {
            turn_epoch: turn_epoch.saturating_add(77),
            played_seq_id: last_chunk_seq,
        }))
        .await
        .expect("send wrong-epoch ack");

    // Positive control: ACK đúng (turn_epoch, chunk_seq) phải ghi nhận exact seq_id và heard_reply.
    client
        .send(&BodyLinkMessage::AckPlaying(AckPlaying {
            turn_epoch,
            played_seq_id: last_chunk_seq,
        }))
        .await
        .expect("send valid ack");

    let wait_ack = Instant::now() + Duration::from_secs(2);
    loop {
        if ack_log.lock().expect("ack").len() >= 2 {
            break;
        }
        assert!(Instant::now() < wait_ack, "timeout waiting on_ack_playing");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let log = ack_log.lock().expect("ack").clone();
    assert_eq!(log[0].0, turn_epoch + 77);
    assert!(!log[0].2, "wrong-epoch ack must be rejected");
    assert_eq!(log[0].3, None);

    assert_eq!(log[1].0, turn_epoch);
    assert_eq!(log[1].1, last_chunk_seq);
    assert!(log[1].2, "valid ack must be accepted");
    assert_eq!(log[1].3.as_deref(), Some("Chào bạn hôm nay nhé."));

    // Ngắt kết nối client -> route phải tự khôi phục về Desktop.
    drop(client);
    let wait_route = Instant::now() + Duration::from_secs(2);
    while route.is_cup_active() {
        assert!(
            Instant::now() < wait_route,
            "route did not revert to Desktop"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(route.current(), ActiveVoiceRoute::Desktop);

    srv.shutdown().await;
}

#[tokio::test]
async fn cup_flush_client_and_barge_in_stop_turn_without_stale_speaker_leak() {
    let dir = tempfile::tempdir().expect("tempdir");
    let app_state = minimal_app_state();

    let hooks = TestVoiceHooks {
        vad: Some(build_amplitude_vad_hook()),
        stt: Some(Arc::new(|_| Ok(Some("kể câu chuyện dài".to_string())))),
        llm: Some(Arc::new(|_| {
            Ok(vec![
                "Mệnh đề thứ nhất dài vừa đủ.".to_string(),
                "Mệnh đề thứ hai dài tiếp theo.".to_string(),
                "Mệnh đề thứ ba không được phát sau flush.".to_string(),
            ])
        })),
        tts: Some(Arc::new(|_| {
            Ok(TestTtsAudio {
                samples: vec![0.15; 2_400],
                sample_rate: 24_000,
                phonemes: Some("ao".to_string()),
            })
        })),
        on_ack_playing: None,
        tts_chunk_delay: Some(Duration::from_millis(45)),
    };

    let (srv, handle, _route) = start_cup_server(&dir, app_state, Some(hooks), None, false).await;
    let (mut client, _ack) = pair_and_connect(
        &handle,
        "cup-m23-t2",
        "Cup Flush E2E",
        vec!["audio_s16le".to_string(), "hardware_aec".to_string()],
    )
    .await;
    let _ = client.recv_timeout(Duration::from_secs(2)).await.unwrap(); // initial Idle

    // --- Sub-case A: Client gửi FLUSH giữa lượt nói ---
    client.send(&marker_mic_in(10, 20_000)).await.unwrap();
    client.send(&marker_mic_in(74, 10_000)).await.unwrap();
    client.send(&marker_mic_in(138, 0)).await.unwrap();

    let epoch_1 = loop {
        let env = client.recv_timeout(Duration::from_secs(3)).await.unwrap();
        if let BodyLinkMessage::SpeakerOut(spk) = env.message {
            break spk.turn_epoch;
        }
    };

    client
        .send(&BodyLinkMessage::Flush(Flush {
            min_turn_epoch: epoch_1,
            reason: FlushReason::UserStop,
        }))
        .await
        .expect("send client FLUSH");

    let flush_min_epoch = loop {
        let env = client.recv_timeout(Duration::from_secs(3)).await.unwrap();
        if let BodyLinkMessage::Flush(fl) = env.message
            && fl.min_turn_epoch > epoch_1
        {
            assert_eq!(fl.reason, FlushReason::UserStop);
            break fl.min_turn_epoch;
        }
    };

    // Fence bằng PING/PONG + kiểm tra không lọt bất kỳ SPEAKER_OUT/VISEME nào có turn_epoch <= epoch_1.
    tokio::time::sleep(Duration::from_millis(80)).await;
    client
        .send(&BodyLinkMessage::Ping(HeartbeatPacket {
            nonce: 901,
            timestamp_ms: 1000,
        }))
        .await
        .unwrap();
    loop {
        let env = client.recv_timeout(Duration::from_secs(3)).await.unwrap();
        match env.message {
            BodyLinkMessage::SpeakerOut(spk) => {
                assert!(
                    spk.turn_epoch >= flush_min_epoch,
                    "rò SPEAKER_OUT epoch cũ ({} < {flush_min_epoch}) sau client FLUSH",
                    spk.turn_epoch
                );
            }
            BodyLinkMessage::Viseme(v) => {
                assert!(
                    v.turn_epoch >= flush_min_epoch,
                    "rò VISEME epoch cũ ({} < {flush_min_epoch}) sau client FLUSH",
                    v.turn_epoch
                );
            }
            BodyLinkMessage::Pong(hb) if hb.nonce == 901 => break,
            _ => {}
        }
    }

    // --- Sub-case B: VAD barge-in FLUSH giữa lượt nói thứ hai ---
    client.send(&marker_mic_in(500, 20_000)).await.unwrap();
    client.send(&marker_mic_in(564, 10_000)).await.unwrap();
    client.send(&marker_mic_in(628, 0)).await.unwrap();

    let epoch_2 = loop {
        let env = client.recv_timeout(Duration::from_secs(3)).await.unwrap();
        if let BodyLinkMessage::SpeakerOut(spk) = env.message
            && spk.turn_epoch >= flush_min_epoch
        {
            break spk.turn_epoch;
        }
    };

    // Gửi mic có peak >= 0.72 để kích SpeechStart + SpeechSustained ngay giữa lúc TTS đang phát.
    client.send(&marker_mic_in(700, 26_000)).await.unwrap();

    let flush_barge_epoch = loop {
        let env = client.recv_timeout(Duration::from_secs(3)).await.unwrap();
        if let BodyLinkMessage::Flush(fl) = env.message
            && fl.min_turn_epoch > epoch_2
        {
            assert_eq!(fl.reason, FlushReason::BargeIn);
            break fl.min_turn_epoch;
        }
    };

    // Kết thúc lượt barge-in để không spawn lượt mới rồi dựng PING/PONG fence kiểm tra rò rỉ.
    client.send(&marker_mic_in(764, 0)).await.unwrap();
    tokio::time::sleep(Duration::from_millis(80)).await;
    client
        .send(&BodyLinkMessage::Ping(HeartbeatPacket {
            nonce: 902,
            timestamp_ms: 2000,
        }))
        .await
        .unwrap();
    loop {
        let env = client.recv_timeout(Duration::from_secs(3)).await.unwrap();
        match env.message {
            BodyLinkMessage::SpeakerOut(spk) => {
                assert!(
                    spk.turn_epoch >= flush_barge_epoch,
                    "rò SPEAKER_OUT epoch cũ ({} < {flush_barge_epoch}) sau barge-in FLUSH",
                    spk.turn_epoch
                );
            }
            BodyLinkMessage::Pong(hb) if hb.nonce == 902 => break,
            _ => {}
        }
    }

    srv.shutdown().await;
}

#[tokio::test]
async fn cup_hardware_aec_isolated_per_session_and_presence_is_state_only() {
    let dir = tempfile::tempdir().expect("tempdir");
    let app_state = minimal_app_state();

    let stt_calls = Arc::new(AtomicUsize::new(0));
    let llm_calls = Arc::new(AtomicUsize::new(0));
    let tts_calls = Arc::new(AtomicUsize::new(0));
    let stt_c = Arc::clone(&stt_calls);
    let llm_c = Arc::clone(&llm_calls);
    let tts_c = Arc::clone(&tts_calls);

    let hooks = TestVoiceHooks {
        vad: None,
        stt: Some(Arc::new(move |_| {
            stt_c.fetch_add(1, Ordering::SeqCst);
            Ok(Some("never".to_string()))
        })),
        llm: Some(Arc::new(move |_| {
            llm_c.fetch_add(1, Ordering::SeqCst);
            Ok(vec!["never".to_string()])
        })),
        tts: Some(Arc::new(move |_| {
            tts_c.fetch_add(1, Ordering::SeqCst);
            Ok(TestTtsAudio {
                samples: vec![0.1; 100],
                sample_rate: 24_000,
                phonemes: None,
            })
        })),
        on_ack_playing: None,
        tts_chunk_delay: None,
    };

    // test_default_aec_on=true giả lập môi trường desktop có AEC3 mặc định.
    let (srv, handle, _route) =
        start_cup_server(&dir, Arc::clone(&app_state), Some(hooks), None, true).await;

    // Desktop session đồng thời vẫn giữ AEC3 bật (cô lập theo từng phiên).
    let desktop_session = VoiceSessionAudio::from_app_state_with_options(
        app_state.as_ref(),
        VoiceSessionOptions {
            aec_override: Some(true),
            enable_wasapi_loopback: false,
        },
    )
    .await;
    assert!(desktop_session.has_aec());

    // 1. Kết nối Cốc khai báo `hardware_aec` -> AEC3 của riêng phiên Cốc phải TẮT.
    let (mut client_hw, _ack) = pair_and_connect(
        &handle,
        "cup-hw-aec",
        "Cup HW AEC",
        vec!["audio_s16le".to_string(), "hardware_aec".to_string()],
    )
    .await;
    let _ = client_hw
        .recv_timeout(Duration::from_secs(2))
        .await
        .unwrap();
    assert_eq!(handle.active_session_has_aec(), Some(false));
    assert!(
        desktop_session.has_aec(),
        "desktop AEC must stay unaffected"
    );

    // Gửi PRESENCE(Present) rồi PRESENCE(Away): chỉ cập nhật state, 0 STT/LLM/TTS, 0 SPEAKER_OUT/VISEME.
    for state in [PresenceState::Present, PresenceState::Away] {
        client_hw
            .send(&BodyLinkMessage::Presence(PresencePayload {
                state,
                source: PresenceSource::Mmwave,
                confidence: Some(0.95),
                timestamp_ms: 1_764_590_400_000,
            }))
            .await
            .unwrap();
    }
    client_hw
        .send(&BodyLinkMessage::Ping(HeartbeatPacket {
            nonce: 42,
            timestamp_ms: 99,
        }))
        .await
        .unwrap();
    loop {
        let env = client_hw
            .recv_timeout(Duration::from_secs(2))
            .await
            .unwrap();
        assert!(
            !matches!(
                env.message,
                BodyLinkMessage::SpeakerOut(_) | BodyLinkMessage::Viseme(_)
            ),
            "PRESENCE không được sinh SPEAKER_OUT hoặc VISEME"
        );
        if matches!(env.message, BodyLinkMessage::Pong(hb) if hb.nonce == 42) {
            break;
        }
    }
    assert_eq!(
        handle.status().last_presence.map(|p| p.state),
        Some(PresenceState::Away)
    );
    assert_eq!(stt_calls.load(Ordering::SeqCst), 0);
    assert_eq!(llm_calls.load(Ordering::SeqCst), 0);
    assert_eq!(tts_calls.load(Ordering::SeqCst), 0);

    drop(client_hw);
    let wait_free = Instant::now() + Duration::from_secs(2);
    while handle.status().connected {
        assert!(Instant::now() < wait_free);
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    // 2. Negative control: Cốc KHÔNG khai báo `hardware_aec` -> AEC3 phần mềm được BẬT cho phiên đó.
    let (client_sw, _ack2) = pair_and_connect(
        &handle,
        "cup-sw-aec",
        "Cup SW AEC",
        vec!["audio_s16le".to_string(), "presence_v1".to_string()],
    )
    .await;
    assert_eq!(handle.active_session_has_aec(), Some(true));
    drop(client_sw);

    srv.shutdown().await;
}

#[tokio::test]
async fn cup_mic_backpressure_emits_non_fatal_error_without_blocking_ping() {
    let dir = tempfile::tempdir().expect("tempdir");
    let app_state = minimal_app_state();
    // Làm chậm mic_worker (25 ms/gói) để burst 110 gói chắn chắn tràn kênh 64 gói.
    let (srv, handle, _route) = start_cup_server(
        &dir,
        app_state,
        Some(TestVoiceHooks::default()),
        Some(Duration::from_millis(25)),
        false,
    )
    .await;

    let (mut client, _ack) = pair_and_connect(
        &handle,
        "cup-bp",
        "Cup Backpressure",
        vec!["audio_s16le".to_string(), "hardware_aec".to_string()],
    )
    .await;
    let _ = client.recv_timeout(Duration::from_secs(2)).await.unwrap();

    for i in 0..115u64 {
        client
            .send(&marker_mic_in(i * 10, 500))
            .await
            .expect("burst mic_in");
    }
    client
        .send(&BodyLinkMessage::Ping(HeartbeatPacket {
            nonce: 777,
            timestamp_ms: 5555,
        }))
        .await
        .expect("send ping right after burst");

    let mut saw_backpressure = false;
    let mut saw_pong = false;
    let mut buffered: VecDeque<BodyLinkMessage> = VecDeque::new();
    let deadline = Instant::now() + Duration::from_secs(4);
    while !(saw_backpressure && saw_pong) {
        assert!(
            Instant::now() < deadline,
            "missing backpressure={saw_backpressure} or pong={saw_pong}; seen={buffered:?}"
        );
        let env = client.recv_timeout(Duration::from_secs(2)).await.unwrap();
        match &env.message {
            BodyLinkMessage::Error(err) if err.code == ErrorCode::ErrBackpressure && !err.fatal => {
                saw_backpressure = true;
            }
            BodyLinkMessage::Pong(hb) if hb.nonce == 777 => {
                saw_pong = true;
            }
            _ => {}
        }
        buffered.push_back(env.message);
    }

    assert!(saw_backpressure);
    assert!(saw_pong);
    assert!(handle.dropped_mic_chunks() > 0);

    srv.shutdown().await;
}

#[tokio::test]
async fn cup_unpair_kicks_session_and_restores_desktop_route() {
    let dir = tempfile::tempdir().expect("tempdir");
    let app_state = minimal_app_state();
    let (srv, handle, route) = start_cup_server(&dir, app_state, None, None, false).await;

    let (mut client, _ack) = pair_and_connect(
        &handle,
        "cup-unpair-route",
        "Cup Unpair",
        vec!["audio_s16le".to_string(), "hardware_aec".to_string()],
    )
    .await;
    let _ = client.recv_timeout(Duration::from_secs(2)).await.unwrap();
    assert!(route.is_cup_active());

    let outcome = handle
        .unpair(Some("cup-unpair-route"))
        .expect("unpair active cup");
    assert!(outcome.disconnected_active);

    // Client nhận ErrUnauthorized hoặc EOF, và route quay về Desktop.
    let deadline = Instant::now() + Duration::from_secs(3);
    while route.is_cup_active() {
        let _ = client.try_recv_timeout(Duration::from_millis(50)).await;
        assert!(
            Instant::now() < deadline,
            "route did not restore after unpair"
        );
    }
    assert_eq!(route.current(), ActiveVoiceRoute::Desktop);

    srv.shutdown().await;
}

#[tokio::test]
async fn cup_audio_slow_reader_long_sentence_preserves_all_speaker_frames_and_heard_reply() {
    let dir = tempfile::tempdir().expect("tempdir");
    let app_state = minimal_app_state();

    let ack_log: Arc<Mutex<Vec<(u32, u32, bool, Option<String>)>>> =
        Arc::new(Mutex::new(Vec::new()));
    let ack_log_cb = Arc::clone(&ack_log);

    // 6 mệnh đề × 60 gói (144 000 mẫu @ 24 kHz = 6 s/mệnh đề) = 360 gói SPEAKER_OUT,
    // lớn hơn tổng sức chứa media_tx (128) + cup_event_tx (32) + speaker_tx (128) = 288 gói.
    let hooks = TestVoiceHooks {
        vad: Some(build_amplitude_vad_hook()),
        stt: Some(Arc::new(|_| {
            Ok(Some("kể một câu chuyện dài giúp mình".to_string()))
        })),
        llm: Some(Arc::new(|_| {
            Ok(vec![
                "Câu một. ".to_string(),
                "Câu hai. ".to_string(),
                "Câu ba. ".to_string(),
                "Câu bốn. ".to_string(),
                "Câu năm. ".to_string(),
                "Câu sáu.".to_string(),
            ])
        })),
        tts: Some(Arc::new(|_| {
            Ok(TestTtsAudio {
                samples: vec![0.15; 144_000],
                sample_rate: 24_000,
                phonemes: Some("a".to_string()),
            })
        })),
        on_ack_playing: Some(Arc::new(move |epoch, seq_id, accepted, heard| {
            ack_log_cb
                .lock()
                .expect("ack log")
                .push((epoch, seq_id, accepted, heard));
        })),
        tts_chunk_delay: None,
    };

    let (srv, handle, _route) = start_cup_server(&dir, app_state, Some(hooks), None, false).await;
    let (mut client, _ack) = pair_and_connect(
        &handle,
        "cup-slow-reader",
        "Cup Slow Reader",
        vec![
            "audio_s16le".to_string(),
            "viseme_v1".to_string(),
            "hardware_aec".to_string(),
        ],
    )
    .await;

    let initial_state = client
        .recv_timeout(Duration::from_secs(3))
        .await
        .expect("initial STATE");
    assert!(matches!(
        initial_state.message,
        BodyLinkMessage::State(ref s) if s.state == BrainState::Idle
    ));

    client
        .send(&marker_mic_in(100, 20_000))
        .await
        .expect("mic start");
    client
        .send(&marker_mic_in(164, 10_000))
        .await
        .expect("mic speech");
    client.send(&marker_mic_in(228, 0)).await.expect("mic end");

    // `CtrlFrame::State(Idle)` có ưu tiên cao hơn `media_rx`, nên có thể tới trước khi
    // toàn bộ 360 gói `SpeakerOut` xả hết — chờ đủ cả hai điều kiện (`saw_idle && len >= 360`).
    let mut speaker_seqs: Vec<(u32, u32)> = Vec::new();
    let mut paused_once = false;
    let mut saw_idle = false;
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
        if saw_idle && speaker_seqs.len() >= 360 {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "timeout waiting 360 SPEAKER_OUT frames (received {} so far, saw_idle={saw_idle})",
            speaker_seqs.len()
        );
        let env = client
            .recv_timeout(Duration::from_secs(4))
            .await
            .expect("recv slow reader frame");
        match env.message {
            BodyLinkMessage::SpeakerOut(spk) => {
                if !paused_once {
                    paused_once = true;
                    tokio::time::sleep(Duration::from_millis(100)).await;
                } else if speaker_seqs.len().is_multiple_of(4) {
                    tokio::time::sleep(Duration::from_millis(1)).await;
                }
                speaker_seqs.push((spk.turn_epoch, spk.chunk_seq));
            }
            BodyLinkMessage::State(s) if s.state == BrainState::Idle && paused_once => {
                saw_idle = true;
            }
            _ => {}
        }
    }

    assert_eq!(
        speaker_seqs.len(),
        360,
        "không được mất bất kỳ gói SPEAKER_OUT nào khi cốc đọc chậm"
    );
    let turn_epoch = speaker_seqs[0].0;
    for (expected_seq, &(epoch, seq)) in speaker_seqs.iter().enumerate() {
        assert_eq!(epoch, turn_epoch);
        assert_eq!(seq, expected_seq as u32);
    }

    let last_seq = speaker_seqs.last().unwrap().1;
    client
        .send(&BodyLinkMessage::AckPlaying(AckPlaying {
            turn_epoch,
            played_seq_id: last_seq,
        }))
        .await
        .expect("send ack_playing for full 360 chunks");

    let wait_ack = Instant::now() + Duration::from_secs(2);
    loop {
        if !ack_log.lock().expect("ack").is_empty() {
            break;
        }
        assert!(Instant::now() < wait_ack, "timeout waiting on_ack_playing");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    let acks = ack_log.lock().expect("ack");
    assert_eq!(acks[0].0, turn_epoch);
    assert_eq!(acks[0].1, last_seq);
    assert!(acks[0].2, "ack cuối cùng phải accepted == true");
    let heard = acks[0].3.as_deref().unwrap_or("");
    assert!(
        heard.contains("Câu sáu"),
        "phần đã nghe phải đủ tới mệnh đề cuối: {heard:?}"
    );

    drop(acks);
    drop(client);
    srv.shutdown().await;
}

#[tokio::test]
async fn cup_audio_tts_backpressure_does_not_block_process_mic_or_barge_in() {
    use liva_native_core::VoiceCoordinator;
    use liva_native_core::webrtc::voice_coordinator::{VoiceAsyncMediaSink, VoiceIpcEvent};
    use tokio::sync::mpsc;

    let app_state = minimal_app_state();
    let hooks = TestVoiceHooks {
        vad: Some(build_amplitude_vad_hook()),
        stt: Some(Arc::new(|_| Ok(Some("đọc câu dài giúp mình".to_string())))),
        llm: Some(Arc::new(|_| {
            Ok(vec!["Câu dài làm đầy toàn bộ hàng đợi loa.".to_string()])
        })),
        tts: Some(Arc::new(|_| {
            // 480 000 mẫu @ 24 kHz = 200 gói SPEAKER_OUT (> speaker_tx 128 + media_tx 1).
            Ok(TestTtsAudio {
                samples: vec![0.2; 480_000],
                sample_rate: 24_000,
                phonemes: None,
            })
        })),
        on_ack_playing: None,
        tts_chunk_delay: None,
    };

    // Giữ `_media_rx` sống nhưng KHÔNG rút để ép `tts_handle` rơi vào backpressure thật.
    let (media_tx, _media_rx) = mpsc::channel::<VoiceIpcEvent>(1);
    let flush_count = Arc::new(AtomicUsize::new(0));
    let flush_cb_count = Arc::clone(&flush_count);
    let sink = VoiceAsyncMediaSink {
        media_tx: media_tx.clone(),
        on_flush: Arc::new(move |_seq_id| {
            flush_cb_count.fetch_add(1, Ordering::SeqCst);
        }),
    };

    let coordinator = VoiceCoordinator::with_async_media_sink_and_test_hooks(
        app_state,
        "cup-b1-bp".to_string(),
        VoiceSessionOptions::cup(true),
        sink,
        hooks,
    )
    .await;

    // Kích một lượt nói để TTS chạy và nạp đầy hoàn toàn media_tx (1) + speaker_tx (128).
    coordinator
        .ingest_mic_chunk(1, vec![0.6; 1024])
        .await
        .expect("mic start");
    coordinator
        .ingest_mic_chunk(2, vec![0.3; 1024])
        .await
        .expect("mic speech");
    coordinator
        .ingest_mic_chunk(3, vec![0.0; 1024])
        .await
        .expect("mic end");

    let wait_bp = Instant::now() + Duration::from_secs(3);
    while media_tx.capacity() > 0 {
        assert!(
            Instant::now() < wait_bp,
            "timeout waiting media_tx to saturate"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    // Chờ thêm để speaker_tx (128 chỗ) đầy và tts_handle bước hẳn vào vòng chờ backpressure.
    tokio::time::sleep(Duration::from_millis(80)).await;

    // B1: process_mic lấy `session_aec.lock()` KHÔNG được bị chặn trong lúc TTS đang chờ backpressure.
    tokio::time::timeout(
        Duration::from_millis(500),
        coordinator.ingest_mic_chunk(99, vec![0.0; 512]),
    )
    .await
    .expect("process_mic bị khoá AEC chặn khi TTS đang chờ backpressure (B1)")
    .expect("ingest_mic_chunk succeeds");

    // Nói chen (barge-in) phải phát `FLUSH` tức thì dù TTS đang kẹt trong backpressure.
    coordinator
        .interrupt()
        .expect("interrupt during backpressure");
    let wait_flush = Instant::now() + Duration::from_millis(500);
    while flush_count.load(Ordering::SeqCst) == 0 {
        assert!(Instant::now() < wait_flush, "timeout waiting on_flush");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}
