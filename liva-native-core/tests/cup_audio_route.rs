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
        ..Default::default()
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
        ..Default::default()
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
        ..Default::default()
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
        ..Default::default()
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
        ..Default::default()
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

/// Đọc tệp WAV 16 kHz mono 16-bit PCM thành mẫu `i16` để phát thẳng vào khung `MIC_IN` Body Link.
fn read_wav_16k_mono_i16(path: &std::path::Path) -> Result<Vec<i16>, String> {
    let bytes =
        std::fs::read(path).map_err(|e| format!("không đọc được {}: {e}", path.display()))?;
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err(format!("không phải tệp WAV hợp lệ: {}", path.display()));
    }
    let mut pos = 12usize;
    let mut sample_rate = 0u32;
    let mut channels = 0u16;
    let mut bits = 0u16;
    let mut pcm: Option<Vec<i16>> = None;
    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let sz = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().unwrap()) as usize;
        let body_start = pos + 8;
        let body_end = body_start.saturating_add(sz).min(bytes.len());
        if id == b"fmt " && body_end - body_start >= 16 {
            channels = u16::from_le_bytes([bytes[body_start + 2], bytes[body_start + 3]]);
            sample_rate =
                u32::from_le_bytes(bytes[body_start + 4..body_start + 8].try_into().unwrap());
            bits = u16::from_le_bytes([bytes[body_start + 14], bytes[body_start + 15]]);
        } else if id == b"data" {
            let mut out = Vec::with_capacity((body_end - body_start) / 2);
            for c in bytes[body_start..body_end].chunks_exact(2) {
                out.push(i16::from_le_bytes([c[0], c[1]]));
            }
            pcm = Some(out);
        }
        pos = body_start + sz + (sz % 2);
    }
    if sample_rate != 16_000 || channels != 1 || bits != 16 {
        return Err(format!(
            "WAV {} cần 16kHz/1ch/16bit, nhận {}Hz/{}ch/{}bit",
            path.display(),
            sample_rate,
            channels,
            bits
        ));
    }
    pcm.ok_or_else(|| format!("WAV {} thiếu chunk data", path.display()))
}

/// VAD năng lượng đơn giản theo RMS để bám sát đoạn lời nói trong tệp WAV thật ở bài test K9.
fn build_energy_vad_hook() -> Arc<dyn Fn(&[f32]) -> Vec<(VadEvent, f32)> + Send + Sync> {
    let in_speech = Arc::new(AtomicBool::new(false));
    let silent_chunks = Arc::new(AtomicUsize::new(0));
    Arc::new(move |samples: &[f32]| {
        if samples.is_empty() {
            return Vec::new();
        }
        let sum_sq: f32 = samples.iter().map(|&s| s * s).sum();
        let rms = (sum_sq / samples.len() as f32).sqrt();
        if rms >= 0.015 {
            silent_chunks.store(0, Ordering::SeqCst);
            if !in_speech.swap(true, Ordering::SeqCst) {
                vec![(VadEvent::SpeechStart, 0.98)]
            } else {
                Vec::new()
            }
        } else if in_speech.load(Ordering::SeqCst) {
            let n = silent_chunks.fetch_add(1, Ordering::SeqCst) + 1;
            if n >= 6 {
                in_speech.store(false, Ordering::SeqCst);
                silent_chunks.store(0, Ordering::SeqCst);
                vec![(VadEvent::SpeechEnd, 0.98)]
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        }
    })
}

/// Phát một chuỗi PCM 16 kHz qua khung `MIC_IN` (1024 mẫu = 64 ms mỗi khung) kèm im lặng dẫn/đuôi
/// để bộ đệm vòng 2,5 s của openWakeWord và bộ phát hiện hết câu của VAD hoạt động đúng như mic Cốc thật.
async fn stream_cup_wav_over_mic_in(
    client: &mut SimClient,
    wav_samples: &[i16],
    leading_silence_samples: usize,
    trailing_silence_samples: usize,
) -> (Instant, Instant) {
    let mut full =
        Vec::with_capacity(leading_silence_samples + wav_samples.len() + trailing_silence_samples);
    full.resize(leading_silence_samples, 0i16);
    full.extend_from_slice(wav_samples);
    full.resize(full.len() + trailing_silence_samples, 0i16);

    let stream_started = Instant::now();
    let mut speech_sent_at = stream_started;
    let mut ts_ms = 1_000u64;
    let speech_end_idx = leading_silence_samples + wav_samples.len();
    let mut sent_samples = 0usize;
    let mut marked_speech_end = false;

    for chunk in full.chunks(1024) {
        client
            .send(&BodyLinkMessage::MicIn(MicIn {
                timestamp_ms: ts_ms,
                samples: chunk.to_vec(),
            }))
            .await
            .expect("send MIC_IN wav chunk");
        sent_samples += chunk.len();
        if !marked_speech_end && sent_samples >= speech_end_idx {
            speech_sent_at = Instant::now();
            marked_speech_end = true;
        }
        ts_ms += (chunk.len() as u64 * 1000) / 16_000;
        // Nhường nhịp nhẹ để `mic_worker` xử lý tuần tự mà không tràn kênh `MIC_CHANNEL_CAPACITY = 64`.
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    (stream_started, speech_sent_at)
}

/// Thu toàn bộ khung `SPEAKER_OUT` tới trong khoảng `window`; trả số gói loa nhận được.
async fn collect_speaker_frames(client: &mut SimClient, window: Duration) -> usize {
    let deadline = Instant::now() + window;
    let mut speaker_frames = 0usize;
    while Instant::now() < deadline {
        let remaining = deadline.saturating_duration_since(Instant::now());
        match client
            .recv_timeout(remaining.min(Duration::from_millis(120)))
            .await
        {
            Ok(env) => match env.message {
                BodyLinkMessage::SpeakerOut(_) => speaker_frames += 1,
                BodyLinkMessage::State(s) if speaker_frames > 0 && s.state == BrainState::Idle => {
                    break;
                }
                _ => {}
            },
            Err(_) if speaker_frames > 0 => break,
            Err(_) => continue,
        }
    }
    speaker_frames
}

/// K9 (chạy ở mọi nơi, kể cả CI không có weights): chứng minh đường âm thanh Cốc (`MIC_IN` qua TLS 1.3)
/// đi qua `WakeGate` — câu thường không đánh thức (không gọi LLM/loa), câu có "Lyra" mở cổng và trả `SPEAKER_OUT`.
#[tokio::test]
async fn cup_audio_wake_gate_asr_prefix_blocks_normal_speech_and_wakes_on_lyra_over_body_link() {
    use liva_native_core::wake::{WakeGate, WakeMode};

    let dir = tempfile::tempdir().expect("tempdir");
    let app_state = minimal_app_state();
    let stt_turn = Arc::new(AtomicUsize::new(0));
    let stt_turn_cb = Arc::clone(&stt_turn);
    let llm_calls = Arc::new(AtomicUsize::new(0));
    let llm_calls_cb = Arc::clone(&llm_calls);

    let hooks = TestVoiceHooks {
        vad: Some(build_amplitude_vad_hook()),
        stt: Some(Arc::new(move |_| {
            let n = stt_turn_cb.fetch_add(1, Ordering::SeqCst);
            if n == 0 {
                Ok(Some("hôm nay trời đẹp quá bạn nhỉ".to_string()))
            } else {
                Ok(Some("Lyra ơi mở đèn phòng giúp mình".to_string()))
            }
        })),
        llm: Some(Arc::new(move |_| {
            llm_calls_cb.fetch_add(1, Ordering::SeqCst);
            Ok(vec!["Mình đã bật đèn cho bạn rồi nhé.".to_string()])
        })),
        tts: Some(Arc::new(|_| {
            Ok(TestTtsAudio {
                samples: vec![0.25; 3_600],
                sample_rate: 24_000,
                phonemes: Some("maoi".to_string()),
            })
        })),
        wake_gate_factory: Some(Arc::new(|| {
            WakeGate::from_explicit_config(WakeMode::AsrPrefix, "", 45, "", 0.58)
        })),
        ..Default::default()
    };

    let (srv, handle, _route) = start_cup_server(&dir, app_state, Some(hooks), None, false).await;
    let (mut client, _ack) = pair_and_connect(
        &handle,
        "cup-k9-asr",
        "Cup K9 ASR Wake",
        vec![
            "audio_s16le".to_string(),
            "viseme_v1".to_string(),
            "hardware_aec".to_string(),
        ],
    )
    .await;
    let _initial_state = client
        .recv_timeout(Duration::from_secs(3))
        .await
        .expect("initial STATE");

    // Lượt 1: câu thường (không có từ đánh thức "Lyra") -> KHÔNG đánh thức, không gọi LLM/loa.
    client.send(&marker_mic_in(100, 20_000)).await.unwrap();
    client.send(&marker_mic_in(164, 10_000)).await.unwrap();
    client.send(&marker_mic_in(228, 0)).await.unwrap();
    let spk_normal = collect_speaker_frames(&mut client, Duration::from_millis(500)).await;
    assert_eq!(
        spk_normal, 0,
        "câu thường không được phát SPEAKER_OUT khi đang ngủ"
    );
    assert_eq!(
        llm_calls.load(Ordering::SeqCst),
        0,
        "câu thường không được gọi LLM"
    );
    assert_eq!(
        stt_turn.load(Ordering::SeqCst),
        1,
        "WakeGate tầng STT phải đã chấm câu thường"
    );

    // Lượt 2: câu gọi "Lyra" -> đánh thức cổng, chạy LLM + TTS và gửi SPEAKER_OUT về Cốc.
    client.send(&marker_mic_in(1000, 20_000)).await.unwrap();
    client.send(&marker_mic_in(1064, 10_000)).await.unwrap();
    client.send(&marker_mic_in(1128, 0)).await.unwrap();
    let spk_wake = collect_speaker_frames(&mut client, Duration::from_secs(3)).await;
    assert!(
        spk_wake > 0,
        "câu gọi Lyra phải đánh thức và trả SPEAKER_OUT về Cốc"
    );
    assert_eq!(
        llm_calls.load(Ordering::SeqCst),
        1,
        "câu gọi Lyra phải gọi LLM đúng 1 lần"
    );

    drop(client);
    srv.shutdown().await;
}

/// K9 (`CUP-WAKE-PATH`): kiểm thử đầu-cuối đường âm thanh Cốc (`SimClient` TLS 1.3 `MIC_IN` →
/// `CupServer` → `VoiceCoordinator` → `WakeGate` với model `c28c` `wake_lyra_best_medium.onnx` bật opt-in).
///
/// Tự bỏ qua sạch trên máy/CI không có file model `c28c` cục bộ (không phân phối công khai theo `QD-C28C`).
/// Khi có đủ model và WAV thật:
/// - Pass 1: WAV câu thường ở ngưỡng 0,85 → KHÔNG đánh thức (ghi max score);
/// - Pass 2: WAV "Lyra" ở ngưỡng 0,85 → ĐÁNH THỨC (ghi điểm số + độ trễ, nhận `SPEAKER_OUT`);
/// - Pass 3 (NC bắt buộc): đổi ngưỡng lên 1,0 với chính WAV "Lyra" → KHÔNG đánh thức.
#[tokio::test]
async fn cup_audio_wake_path_c28c_opt_in_lyra_vs_normal_and_nc_threshold_1_0() {
    use liva_native_core::wake::{OPT_IN_LYRA_MEDIUM_THRESHOLD, WakeGate, WakeMode};
    use liva_native_core::wake_model::TrainedWakeDetector;

    let find_first = |env_var: &str, candidates: &[&str]| -> Option<std::path::PathBuf> {
        if let Ok(v) = std::env::var(env_var) {
            let p = std::path::PathBuf::from(v.trim());
            if p.is_file() {
                return Some(p);
            }
        }
        for c in candidates {
            let p = std::path::PathBuf::from(c);
            if p.is_file() {
                return Some(p);
            }
        }
        None
    };

    let Some(model_path) = find_first(
        "LIVA_K9_WAKE_MODEL",
        &[
            "models/wake_lyra_best_medium.onnx",
            "../models/wake_lyra_best_medium.onnx",
        ],
    ) else {
        eprintln!(
            "[K9 SKIP] thiếu model opt-in c28c (đặt LIVA_K9_WAKE_MODEL tới wake_lyra_best_medium.onnx)"
        );
        return;
    };
    let Some(pos_wav_path) = find_first("LIVA_K9_POS_WAV", &[]) else {
        eprintln!("[K9 SKIP] thiếu WAV dương tính 'Lyra' (đặt LIVA_K9_POS_WAV)");
        return;
    };
    let Some(neg_wav_path) = find_first("LIVA_K9_NEG_WAV", &[]) else {
        eprintln!("[K9 SKIP] thiếu WAV âm tính câu thường (đặt LIVA_K9_NEG_WAV)");
        return;
    };

    let pos_i16 = read_wav_16k_mono_i16(&pos_wav_path).expect("đọc WAV dương tính");
    let neg_i16 = read_wav_16k_mono_i16(&neg_wav_path).expect("đọc WAV âm tính");

    // Xác nhận không đổi mặc định: khi không truyền env wake thì ngưỡng gốc vẫn là 0,58 (không tự bật c28c).
    let default_gate = WakeGate::from_explicit_config(WakeMode::Off, "", 45, "", 0.58);
    assert!(!default_gate.is_trained_detector_loaded());
    assert!((default_gate.model_threshold() - 0.58).abs() < 1e-6);

    // Đo điểm max ngoại tuyến trên cùng dòng đệm vòng cho WAV câu thường và WAV "Lyra" để ghi rõ điểm số.
    let measure_streaming_max_score = |samples_i16: &[i16]| -> f32 {
        let mut det = TrainedWakeDetector::new(&[&model_path], OPT_IN_LYRA_MEDIUM_THRESHOLD)
            .expect("nạp TrainedWakeDetector c28c để chấm điểm");
        let mut full = vec![0.0f32; 24_000];
        full.extend(samples_i16.iter().map(|&s| f32::from(s) / 32768.0));
        full.extend(std::iter::repeat_n(0.0f32, 16_000));
        let mut max_score = 0.0f32;
        for chunk in full.chunks(1024) {
            if let Ok(Some(scores)) = det.push_scores(chunk) {
                for s in scores.values() {
                    if *s > max_score {
                        max_score = *s;
                    }
                }
            }
        }
        max_score
    };
    let neg_max_score = measure_streaming_max_score(&neg_i16);
    let pos_max_score = measure_streaming_max_score(&pos_i16);

    // Hàm chạy 1 phiên Cốc TLS 1.3 hoàn chỉnh với ngưỡng tuỳ chọn, trả (danh sách hit, llm_calls, speaker_frames, mốc đầu/cuối speech).
    let run_cup_wake_trial = |device_id: &'static str, wav: &[i16], threshold: f32| {
        let model_str = model_path.to_string_lossy().into_owned();
        let wav_owned = wav.to_vec();
        async move {
            let dir = tempfile::tempdir().expect("tempdir");
            let app_state = minimal_app_state();
            let llm_calls = Arc::new(AtomicUsize::new(0));
            let llm_calls_cb = Arc::clone(&llm_calls);
            let wake_hits: Arc<Mutex<Vec<(String, f32, Instant)>>> =
                Arc::new(Mutex::new(Vec::new()));
            let wake_hits_cb = Arc::clone(&wake_hits);

            let hooks = TestVoiceHooks {
                vad: Some(build_energy_vad_hook()),
                stt: Some(Arc::new(|_| Ok(Some("hey lyra".to_string())))),
                llm: Some(Arc::new(move |_| {
                    llm_calls_cb.fetch_add(1, Ordering::SeqCst);
                    Ok(vec!["Dạ, Lyra nghe đây ạ.".to_string()])
                })),
                tts: Some(Arc::new(|_| {
                    Ok(TestTtsAudio {
                        samples: vec![0.25; 3_600],
                        sample_rate: 24_000,
                        phonemes: Some("maoi".to_string()),
                    })
                })),
                wake_gate_factory: Some(Arc::new(move || {
                    let g = WakeGate::from_explicit_config(
                        WakeMode::TrainedModel,
                        "",
                        45,
                        &model_str,
                        threshold,
                    );
                    assert!(
                        g.is_trained_detector_loaded(),
                        "model c28c phải nạp thật vào WakeGate (không được lùi sang AsrPrefix)"
                    );
                    g
                })),
                on_wake_detected: Some(Arc::new(move |name, score| {
                    wake_hits_cb.lock().expect("wake_hits").push((
                        name.to_string(),
                        score,
                        Instant::now(),
                    ));
                })),
                ..Default::default()
            };

            let (srv, handle, _route) =
                start_cup_server(&dir, app_state, Some(hooks), None, false).await;
            let (mut client, _ack) = pair_and_connect(
                &handle,
                device_id,
                "Cup K9 c28c",
                vec![
                    "audio_s16le".to_string(),
                    "viseme_v1".to_string(),
                    "hardware_aec".to_string(),
                ],
            )
            .await;
            let _initial_state = client
                .recv_timeout(Duration::from_secs(3))
                .await
                .expect("initial STATE");

            let (t_stream_start, t_speech_sent) =
                stream_cup_wav_over_mic_in(&mut client, &wav_owned, 24_000, 16_000).await;
            let speaker_frames = collect_speaker_frames(&mut client, Duration::from_secs(2)).await;

            drop(client);
            srv.shutdown().await;

            let hits = wake_hits.lock().expect("wake_hits").clone();
            (
                hits,
                llm_calls.load(Ordering::SeqCst),
                speaker_frames,
                t_stream_start,
                t_speech_sent,
            )
        }
    };

    // Pass 1: WAV câu thường ở ngưỡng opt-in 0,85 → KHÔNG được đánh thức.
    let (neg_hits, neg_llm, neg_spk, _, _) =
        run_cup_wake_trial("cup-k9-neg", &neg_i16, OPT_IN_LYRA_MEDIUM_THRESHOLD).await;
    println!(
        "[K9 NEG] wav={} threshold={:.2} offline_max_score={:.4} hits={} llm_calls={} speaker_frames={}",
        neg_wav_path.display(),
        OPT_IN_LYRA_MEDIUM_THRESHOLD,
        neg_max_score,
        neg_hits.len(),
        neg_llm,
        neg_spk
    );
    assert!(
        neg_hits.is_empty(),
        "WAV câu thường không được kích hoạt từ đánh thức qua Cốc: {neg_hits:?}"
    );
    assert_eq!(neg_llm, 0, "WAV câu thường không được gọi LLM");
    assert_eq!(neg_spk, 0, "WAV câu thường không được trả SPEAKER_OUT");

    // Pass 2: WAV "Lyra" ở ngưỡng opt-in 0,85 → PHẢI đánh thức và trả SPEAKER_OUT.
    let (pos_hits, pos_llm, pos_spk, t_pos_start, t_pos_speech_end) =
        run_cup_wake_trial("cup-k9-pos", &pos_i16, OPT_IN_LYRA_MEDIUM_THRESHOLD).await;
    assert!(
        !pos_hits.is_empty(),
        "WAV 'Lyra' phải đánh thức qua đường MIC_IN của Cốc (offline_max_score={pos_max_score:.4})"
    );
    let (ref hit_name, hit_score, hit_at) = pos_hits[0];
    let latency_from_stream_ms =
        hit_at.saturating_duration_since(t_pos_start).as_secs_f64() * 1000.0;
    let delta_vs_speech_end_ms = if hit_at >= t_pos_speech_end {
        hit_at.duration_since(t_pos_speech_end).as_secs_f64() * 1000.0
    } else {
        -(t_pos_speech_end.duration_since(hit_at).as_secs_f64() * 1000.0)
    };
    println!(
        "[K9 POS] wav={} threshold={:.2} detector={} hit_score={:.4} offline_max_score={:.4} hits={} llm_calls={} speaker_frames={} detect_from_stream_ms={:.1} detect_vs_speech_end_ms={:.1}",
        pos_wav_path.display(),
        OPT_IN_LYRA_MEDIUM_THRESHOLD,
        hit_name,
        hit_score,
        pos_max_score,
        pos_hits.len(),
        pos_llm,
        pos_spk,
        latency_from_stream_ms,
        delta_vs_speech_end_ms
    );
    assert!(hit_score > OPT_IN_LYRA_MEDIUM_THRESHOLD);
    assert_eq!(pos_llm, 1, "WAV 'Lyra' phải kích đúng 1 lượt LLM qua Cốc");
    assert!(pos_spk > 0, "WAV 'Lyra' phải nhận được SPEAKER_OUT từ Cốc");

    // Pass 3 (NC bắt buộc): đổi ngưỡng lên 1,0 với chính WAV "Lyra" → KHÔNG được đánh thức.
    let (nc_hits, nc_llm, nc_spk, _, _) = run_cup_wake_trial("cup-k9-nc", &pos_i16, 1.0).await;
    println!(
        "[K9 NC] wav={} threshold=1.00 hits={} llm_calls={} speaker_frames={}",
        pos_wav_path.display(),
        nc_hits.len(),
        nc_llm,
        nc_spk
    );
    assert!(
        nc_hits.is_empty(),
        "NC: ở ngưỡng 1,0 thì WAV 'Lyra' không được phép đánh thức: {nc_hits:?}"
    );
    assert_eq!(nc_llm, 0, "NC: ở ngưỡng 1,0 không được gọi LLM");
    assert_eq!(nc_spk, 0, "NC: ở ngưỡng 1,0 không được trả SPEAKER_OUT");
}
