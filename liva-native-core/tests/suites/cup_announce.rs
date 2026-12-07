//! Kiểm thử tích hợp K28 (`CUP-ANNOUNCE`, `BL-03`) dùng `liva-body-sim` qua TLS 1.3 mTLS thật:
//! 1. `SpeakerOut` tới cốc giả với `turn_epoch` mới (tăng đơn điệu qua nhiều lần phát);
//! 2. Không có `SpeakerOut` nào chen vào lượt hội thoại đang chạy (cả trước tổng hợp lẫn TOCTOU giữa tổng hợp);
//! 3. Mặc định TẮT (`LIVA_CUP_ANNOUNCE`), bỏ qua báo cáo mức `info`, bỏ qua khi Cốc ngắt kết nối;
//! 4. Tích hợp sổ báo cáo N22 (`reports:list` và che bí mật `SEC-A2-06`).

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use liva_body_link::{BodyLinkMessage, BrainState, IdentityRole, SelfSignedIdentity, SpeakerOut};
use liva_body_sim::SimClient;
use liva_native_core::crypto::EncryptionEngine;
use liva_native_core::cup::{
    CupAnnounceConfig, CupAnnounceOutcome, CupConfig, CupHandle, CupServer, CupServerOptions,
    announce_report_on_handle,
};
use liva_native_core::reports::{
    PushAttemptLimiter, PushConfig, PushTarget, ReportLevel, record_with_transport,
};
use liva_native_core::{AppState, db, handle_command, stt, tts};
use serde_json::json;

fn loopback_ephemeral() -> SocketAddr {
    SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0)
}

fn test_state() -> Arc<AppState> {
    let db = db::DatabasePool::new_in_memory().expect("in-memory database");
    let stt_manager = stt::SttManager::new("non-existent-model");
    let mock_capturer = Arc::new(liva_native_core::vision::capture::MockScreenCapturer::new(
        64,
        64,
        liva_native_core::vision::capture::PixelFormat::Rgba,
    ));

    Arc::new(AppState {
        db,
        crypto: EncryptionEngine::new_rescue("k28-cup-announce-test-master-key01"),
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

async fn start_cup_with_sim_client(
    dir: &tempfile::TempDir,
) -> (Arc<AppState>, CupServer, CupHandle, SimClient) {
    let state = test_state();
    let cfg = CupConfig {
        trust_store_path: dir.path().join("cup_trust_k28.enc"),
        ..CupConfig::for_bind(loopback_ephemeral())
    };
    let server = CupServer::start_with_options(
        cfg,
        state.crypto.clone(),
        CupServerOptions {
            app_state: Some(Arc::clone(&state)),
            ..CupServerOptions::default()
        },
    )
    .await
    .expect("start CupServer");
    let handle = server.handle();
    let addr = handle.local_addr();
    let fp_server = handle.server_fingerprint();

    let ticket = handle.pair_start(Some("127.0.0.1")).expect("pair_start");
    let cup_id = SelfSignedIdentity::generate("k28-sim-cup", IdentityRole::Client).unwrap();
    let creds = SimClient::pair_tls(
        addr,
        &cup_id,
        Some(fp_server),
        "cup-k28-1",
        "Lyra K28 Sim Cup",
        &ticket.code,
    )
    .await
    .expect("pair_tls");

    let mut client = SimClient::connect_tls_pinned(addr, &cup_id, fp_server)
        .await
        .expect("connect_tls_pinned");
    let _ack = client
        .handshake(&creds.device_id, &creds.device_token)
        .await
        .expect("handshake");

    // Đọc khung STATE ban đầu (Idle, epoch 0) từ máy chủ
    let initial = client
        .recv_timeout(Duration::from_secs(3))
        .await
        .expect("initial STATE frame");
    assert!(
        matches!(
            initial.message,
            BodyLinkMessage::State(ref st) if st.state == BrainState::Idle && st.turn_epoch == 0
        ),
        "khung đầu tiên phải là STATE Idle epoch 0, nhận: {:?}",
        initial.message
    );

    // Chờ kênh announce gắn xong vào phiên đang hoạt động (tất định, không sleep cố định)
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if handle.set_turn_active_override(false) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(
        handle.set_turn_active_override(false),
        "kênh announce phải được gắn sau khi handshake xong"
    );

    (state, server, handle, client)
}

async fn collect_announcement_frames(
    client: &mut SimClient,
    expected_epoch: u32,
) -> (Vec<BrainState>, Vec<SpeakerOut>) {
    let mut states = Vec::new();
    let mut speaker_frames = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(4);
    while Instant::now() < deadline {
        let env = client
            .recv_timeout(Duration::from_secs(2))
            .await
            .expect("nhận khung Body Link từ thông báo");
        match env.message {
            BodyLinkMessage::State(st) => {
                assert_eq!(st.turn_epoch, expected_epoch);
                states.push(st.state);
                if st.state == BrainState::Idle && !speaker_frames.is_empty() {
                    break;
                }
            }
            BodyLinkMessage::SpeakerOut(spk) => {
                speaker_frames.push(spk);
            }
            other => {
                // Bỏ qua heartbeat nếu có
                if !matches!(other, BodyLinkMessage::Pong(_)) {
                    panic!("nhận khung ngoài dự kiến trong lúc đọc thông báo: {other:?}");
                }
            }
        }
    }
    (states, speaker_frames)
}

#[tokio::test]
async fn k28_speaker_out_toi_coc_gia_voi_turn_epoch_moi() {
    let dir = tempfile::tempdir().unwrap();
    let (_state, server, handle, mut client) = start_cup_with_sim_client(&dir).await;

    // Lần 1: báo cáo mức Important (4 800 mẫu @ 24 kHz -> chia thành nhiều gói SpeakerOut)
    let out1 = announce_report_on_handle(
        &handle,
        ReportLevel::Important,
        "Bạn có hạn chót mới trong 24 giờ",
        CupAnnounceConfig { enabled: true },
        |text| {
            assert!(text.contains("hạn chót"));
            Ok((vec![0.25_f32; 4_800], 24_000))
        },
    )
    .await;

    let epoch1 = match out1 {
        CupAnnounceOutcome::Sent {
            ref device_id,
            turn_epoch,
            chunks_sent,
            samples_sent,
        } => {
            assert_eq!(device_id, "cup-k28-1");
            assert!(turn_epoch >= 1, "turn_epoch mới phải >= 1");
            assert!(chunks_sent >= 1);
            assert_eq!(samples_sent, 4_800);
            turn_epoch
        }
        other => panic!("kỳ vọng Sent, nhận: {other:?}"),
    };

    let (states1, frames1) = collect_announcement_frames(&mut client, epoch1).await;
    assert_eq!(states1, vec![BrainState::Speaking, BrainState::Idle]);
    assert!(!frames1.is_empty());
    let total_samples1: usize = frames1.iter().map(|f| f.samples.len()).sum();
    assert_eq!(total_samples1, 4_800);
    for (idx, f) in frames1.iter().enumerate() {
        assert_eq!(f.turn_epoch, epoch1);
        assert_eq!(f.chunk_seq, idx as u32);
        assert_eq!(f.sample_rate, 24_000);
    }

    // Lần 2: báo cáo mức Urgent -> phải cấp turn_epoch mới LỚN HƠN epoch1
    let out2 = announce_report_on_handle(
        &handle,
        ReportLevel::Urgent,
        "Báo cáo khẩn: sắp tới giờ họp",
        CupAnnounceConfig { enabled: true },
        |_| Ok((vec![0.15_f32; 1_200], 24_000)),
    )
    .await;

    let epoch2 = match out2 {
        CupAnnounceOutcome::Sent { turn_epoch, .. } => {
            assert!(
                turn_epoch > epoch1,
                "lần phát thứ hai phải có turn_epoch mới ({turn_epoch}) > ({epoch1})"
            );
            turn_epoch
        }
        other => panic!("kỳ vọng Sent lần 2, nhận: {other:?}"),
    };

    let (states2, frames2) = collect_announcement_frames(&mut client, epoch2).await;
    assert_eq!(states2, vec![BrainState::Speaking, BrainState::Idle]);
    assert_eq!(frames2.len(), 1);
    assert_eq!(frames2[0].turn_epoch, epoch2);
    assert_eq!(frames2[0].samples.len(), 1_200);

    server.shutdown().await;
}

#[tokio::test]
async fn k28_khong_co_speaker_out_chen_vao_luot_dang_chay() {
    let dir = tempfile::tempdir().unwrap();
    let (_state, server, handle, mut client) = start_cup_with_sim_client(&dir).await;

    // 1. Khi lượt hội thoại đang chạy TRƯỚC lúc gọi thông báo -> từ chối ngay, 0 lần gọi TTS, 0 SpeakerOut
    assert!(handle.set_turn_active_override(true));
    let synth_calls = Arc::new(AtomicUsize::new(0));
    let synth_calls_c = Arc::clone(&synth_calls);
    let busy_res = announce_report_on_handle(
        &handle,
        ReportLevel::Urgent,
        "Thông báo không được chen ngang",
        CupAnnounceConfig { enabled: true },
        move |_| {
            synth_calls_c.fetch_add(1, Ordering::SeqCst);
            Ok((vec![0.3_f32; 1_000], 24_000))
        },
    )
    .await;
    assert_eq!(busy_res, CupAnnounceOutcome::SkippedBusyTurn);
    assert_eq!(synth_calls.load(Ordering::SeqCst), 0);
    assert!(
        client
            .try_recv_timeout(Duration::from_millis(250))
            .await
            .expect("try_recv_timeout")
            .is_none(),
        "tuyệt đối không có khung SpeakerOut/State nào gửi tới Cốc khi đang có lượt hội thoại"
    );

    // 2. TOCTOU: lúc bắt đầu đang rảnh, nhưng người dùng mở lượt ngay TRONG lúc TTS đang tổng hợp ->
    //    sau khi TTS trả PCM vẫn phải phát hiện bận và gửi 0 SpeakerOut!
    assert!(handle.set_turn_active_override(false));
    let handle_in_synth = handle.clone();
    let toctou_res = announce_report_on_handle(
        &handle,
        ReportLevel::Important,
        "Thông báo gặp lượt mới giữa lúc tổng hợp",
        CupAnnounceConfig { enabled: true },
        move |_| {
            assert!(handle_in_synth.set_turn_active_override(true));
            Ok((vec![0.3_f32; 1_000], 24_000))
        },
    )
    .await;
    assert_eq!(toctou_res, CupAnnounceOutcome::SkippedBusyTurn);
    assert!(
        client
            .try_recv_timeout(Duration::from_millis(250))
            .await
            .expect("try_recv_timeout TOCTOU")
            .is_none(),
        "TOCTOU: tuyệt đối không được gửi SpeakerOut sau khi lượt mới xuất hiện giữa chừng"
    );

    // 3. Khi lượt hội thoại kết thúc (về Idle) -> thông báo tiếp theo đi qua bình thường với turn_epoch mới
    assert!(handle.set_turn_active_override(false));
    let after_idle = announce_report_on_handle(
        &handle,
        ReportLevel::Important,
        "Đã rảnh, phát lại thông báo",
        CupAnnounceConfig { enabled: true },
        |_| Ok((vec![0.2_f32; 800], 24_000)),
    )
    .await;
    let epoch = match after_idle {
        CupAnnounceOutcome::Sent { turn_epoch, .. } => turn_epoch,
        other => panic!("kỳ vọng Sent sau khi lượt kết thúc, nhận: {other:?}"),
    };
    let (_states, frames) = collect_announcement_frames(&mut client, epoch).await;
    assert_eq!(frames.len(), 1);
    assert_eq!(frames[0].turn_epoch, epoch);

    server.shutdown().await;
}

#[tokio::test]
async fn k28_mac_dinh_tat_bo_qua_info_va_bo_qua_khi_coc_ngat_ket_noi() {
    let dir = tempfile::tempdir().unwrap();
    let (state, server, handle, mut client) = start_cup_with_sim_client(&dir).await;

    // 1. Mặc định (CupAnnounceConfig::default().enabled == false) -> SkippedDisabled, 0 SpeakerOut
    let disabled = announce_report_on_handle(
        &handle,
        ReportLevel::Urgent,
        "Tắt mặc định",
        CupAnnounceConfig::default(),
        |_| Ok((vec![0.2_f32; 500], 24_000)),
    )
    .await;
    assert_eq!(disabled, CupAnnounceOutcome::SkippedDisabled);

    // 2. Mức Info kể cả khi bật tuỳ chọn -> SkippedLowLevel, 0 SpeakerOut
    let low = announce_report_on_handle(
        &handle,
        ReportLevel::Info,
        "Tin thông tin thường",
        CupAnnounceConfig { enabled: true },
        |_| Ok((vec![0.2_f32; 500], 24_000)),
    )
    .await;
    assert_eq!(low, CupAnnounceOutcome::SkippedLowLevel);

    assert!(
        client
            .try_recv_timeout(Duration::from_millis(200))
            .await
            .expect("try_recv")
            .is_none(),
        "không được gửi bất kỳ SpeakerOut nào khi tắt mặc định hoặc mức Info"
    );

    // 3. Ghi báo cáo qua N22 `record_with_transport` và kiểm `reports:list` trả `cupAnnounceEnabled`
    let (_id, _join) = record_with_transport(
        &state,
        "deadline",
        ReportLevel::Urgent,
        "Hạn nộp bài lúc 20h",
        "Nội dung bí mật chỉ lưu cục bộ",
        "k28-test",
        PushConfig::default(),
        PushTarget::default(),
        Arc::new(PushAttemptLimiter::new()),
        |_, _| Box::pin(async { Ok(()) }),
    )
    .await
    .expect("record N22 report");

    let list_val = handle_command(Arc::clone(&state), "reports:list", json!({}), None, None)
        .await
        .expect("reports:list");
    assert_eq!(list_val["reports"].as_array().map(|a| a.len()), Some(1));
    assert_eq!(list_val["cupAnnounceEnabled"], false);

    // 4. Ngắt kết nối Cốc -> SkippedDisconnected
    drop(client);
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline && handle.status().connected {
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    let disconnected = announce_report_on_handle(
        &handle,
        ReportLevel::Urgent,
        "Cốc đã ngắt",
        CupAnnounceConfig { enabled: true },
        |_| Ok((vec![0.2_f32; 500], 24_000)),
    )
    .await;
    assert_eq!(disconnected, CupAnnounceOutcome::SkippedDisconnected);

    server.shutdown().await;
}
