//! N24: ngưỡng thời lượng tiếng nói trước khi coi là ngắt lời, chỉ khi trợ lý
//! đang nói.
//!
//! Việc đếm khung có tiếng nằm ở `VadEngine` (`VadEvent::SpeechSustained`); actor
//! chỉ huỷ TTS khi nhận `SpeechSustained` sau `VadStart` lúc `TtsSpeaking`.
//! Các khoảng chờ trong test mô phỏng đúng trình tự production: `VadStart`, rồi
//! (nếu đủ dài) `SpeechSustained`, và `VadEnd` chỉ tới sau debounce im lặng.

use liva_native_core::crypto::EncryptionEngine;
use liva_native_core::webrtc::frame::{OP_FLUSH, VoiceFrame};
use liva_native_core::webrtc::pipeline::{
    MAX_PENDING_BARGE_IN_SAMPLES, PipelineEvent, PipelineState, VoiceOutbound, WebRTCActor,
    WebRTCPipelineHandle,
};
use liva_native_core::webrtc::vad::{
    DEFAULT_BARGE_IN_MIN_MS, DEFAULT_VAD_SAMPLE_RATE, MAX_BARGE_IN_MIN_MS,
    barge_in_min_duration_from, barge_in_sustained_frames_for_ms, vad_sample_rate_from,
};
use liva_native_core::{AppState, db, stt, tts};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

/// Dùng đúng hằng mặc định `DEFAULT_BARGE_IN_MIN_MS` (N24) để đối chứng âm
/// (đặt hằng về 0) bắt buộc làm hỏng test "ngắn hơn ngưỡng".
const HOLD: Duration = Duration::from_millis(DEFAULT_BARGE_IN_MIN_MS);
/// Debounce im lặng thật trước `VadEnd` (cùng bậc với `LIVA_VAD_END_FRAMES`).
const DEBOUNCE: Duration = Duration::from_millis(700);

fn build_test_app_state() -> Arc<AppState> {
    let db = db::DatabasePool::new_in_memory().expect("in-memory database");
    let stt_manager = stt::SttManager::new("non-existent-model");
    let mock_capturer = Arc::new(liva_native_core::vision::capture::MockScreenCapturer::new(
        64,
        64,
        liva_native_core::vision::capture::PixelFormat::Rgba,
    ));

    Arc::new(AppState {
        db,
        crypto: EncryptionEngine::new("00000000000000000000000000000000"),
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
        embedder: liva_native_core::AppState::empty_embedder(),
        vision: tokio::sync::Mutex::new(liva_native_core::vision::VisionManager::new(
            mock_capturer,
            liva_native_core::vision::VisionConfig::default(),
        )),
        active_recall: Arc::new(liva_native_core::active_recall::ActiveRecallManager::new()),
        cua: AppState::mock_cua(),
    })
}

fn spawn_actor_with_hold(
    state: PipelineState,
    hold: Duration,
) -> (WebRTCPipelineHandle, mpsc::Receiver<VoiceFrame>) {
    let (speaker_tx, _speaker_rx) = mpsc::channel::<VoiceFrame>(128);
    let (control_tx, control_rx) = mpsc::channel::<VoiceFrame>(128);
    let (handle, actor) = WebRTCActor::new(
        build_test_app_state(),
        VoiceOutbound::new(speaker_tx, control_tx),
        "barge_in_threshold".to_string(),
        Arc::new(std::sync::Mutex::new(None)),
    );
    let actor = actor.with_barge_in_hold(hold).with_state_for_test(state);
    tokio::spawn(actor.run());
    (handle, control_rx)
}

fn spawn_actor(state: PipelineState) -> (WebRTCPipelineHandle, mpsc::Receiver<VoiceFrame>) {
    spawn_actor_with_hold(state, HOLD)
}

/// Tiếng động ngắn (~100 ms): `VadStart`, VAD không đạt đủ khung có tiếng nên
/// KHÔNG có `SpeechSustained`; `VadEnd` tới sau debounce im lặng thật (~0,7 s,
/// lâu hơn ngưỡng). TTS phải chạy tiếp, `session_id` không đổi.
#[tokio::test]
async fn short_noise_then_real_debounce_does_not_cancel_tts() {
    let (handle, mut control_rx) = spawn_actor(PipelineState::TtsSpeaking);

    handle.on_vad_start().unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    tokio::time::sleep(DEBOUNCE).await;
    handle.on_vad_end(vec![0.05f32; 1600]).unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;

    assert_eq!(handle.state(), PipelineState::TtsSpeaking);
    // `OP_FLUSH` mang `seq_id` = session_id mới; không có khung nghĩa là
    // `session_id` không tăng.
    assert!(
        control_rx.try_recv().is_err(),
        "tiếng động ngắn thì không được có OP_FLUSH (session_id không đổi)"
    );
}

/// Lời nói đủ dài: VAD báo `SpeechSustained` → huỷ ngay (không đợi `VadEnd`).
#[tokio::test]
async fn speech_longer_than_threshold_cancels_tts() {
    let (handle, mut control_rx) = spawn_actor(PipelineState::TtsSpeaking);

    handle.on_vad_start().unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(
        control_rx.try_recv().is_err(),
        "chưa đủ thời lượng tiếng nói thì chưa huỷ"
    );

    handle.on_speech_sustained().unwrap();
    let flush = tokio::time::timeout(Duration::from_millis(1000), control_rx.recv())
        .await
        .expect("phải có OP_FLUSH ngay khi đủ thời lượng")
        .expect("control channel đóng");
    assert_eq!(flush.op_code, OP_FLUSH);
    assert_eq!(flush.seq_id, 1);
    assert_eq!(handle.state(), PipelineState::VadStart);

    // Hết lời (sau debounce) thì thành lượt thật, không còn ở TtsSpeaking.
    handle.on_vad_end(vec![0.05f32; 1600]).unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_ne!(handle.state(), PipelineState::TtsSpeaking);
}

/// `Idle`: hành vi không đổi — `OP_FLUSH` ngay, không chờ `SpeechSustained`.
#[tokio::test]
async fn idle_speech_start_cancels_immediately() {
    let (handle, mut control_rx) = spawn_actor(PipelineState::Idle);

    handle.on_vad_start().unwrap();
    let flush = tokio::time::timeout(Duration::from_millis(100), control_rx.recv())
        .await
        .expect("Idle: OP_FLUSH ngay, không chờ ngưỡng")
        .expect("control channel đóng");
    assert_eq!(flush.op_code, OP_FLUSH);
    assert_eq!(flush.seq_id, 1);
    assert_eq!(handle.state(), PipelineState::VadStart);
}

/// `SpeechSustained` mà không có `VadStart` đang chờ (vd Idle) thì bị bỏ qua.
#[tokio::test]
async fn sustained_without_pending_start_is_ignored() {
    let (handle, mut control_rx) = spawn_actor(PipelineState::TtsSpeaking);

    handle.on_speech_sustained().unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(control_rx.try_recv().is_err());
    assert_eq!(handle.state(), PipelineState::TtsSpeaking);
}

/// Ngưỡng `0` (`LIVA_VAD_BARGE_IN_MIN_MS=0`, chế độ tai nghe): huỷ ngay lúc
/// `SpeechStart` kể cả khi đang `TtsSpeaking`, không chờ `SpeechSustained`.
#[tokio::test]
async fn zero_threshold_cancels_tts_immediately_on_speech_start() {
    let (handle, mut control_rx) =
        spawn_actor_with_hold(PipelineState::TtsSpeaking, Duration::ZERO);

    handle.on_vad_start().unwrap();
    let flush = tokio::time::timeout(Duration::from_millis(200), control_rx.recv())
        .await
        .expect("ngưỡng 0 phải phát OP_FLUSH ngay khi SpeechStart")
        .expect("control channel đóng");
    assert_eq!(flush.op_code, OP_FLUSH);
    assert_eq!(flush.seq_id, 1);
    assert_eq!(handle.state(), PipelineState::VadStart);
}

/// Khoá hằng mặc định `DEFAULT_BARGE_IN_MIN_MS = 300`, đường phân tích biến
/// môi trường và phép đổi sang số khung VAD sustained (10 khung @ 32 ms).
#[test]
fn default_threshold_constant_maps_to_sustained_frames_and_env_override() {
    assert_eq!(DEFAULT_BARGE_IN_MIN_MS, 300);
    assert_eq!(barge_in_min_duration_from(None), HOLD);
    assert_eq!(barge_in_min_duration_from(Some("0")), Duration::ZERO);
    assert_eq!(
        barge_in_sustained_frames_for_ms(512, 16000, DEFAULT_BARGE_IN_MIN_MS),
        Some(10)
    );
    assert_eq!(barge_in_sustained_frames_for_ms(512, 16000, 0), None);
}

/// Hợp đồng song công của `verify_duplex`: `Idle -> VadStart -> OP_FLUSH`,
/// ngắt giữa lượt (`VadEnd -> VadStart`) phát `OP_FLUSH` nhanh, và bỏ qua
/// `SttCompleted` của `session_id` cũ (đơn điệu).
#[tokio::test]
async fn verify_duplex_actor_preemption_and_stale_session_safety() {
    let (handle, mut control_rx) = spawn_actor(PipelineState::Idle);
    assert_eq!(handle.state(), PipelineState::Idle);

    handle.on_vad_start().unwrap();
    let flush1 = tokio::time::timeout(Duration::from_millis(200), control_rx.recv())
        .await
        .expect("Idle: phải có OP_FLUSH đầu tiên")
        .expect("control channel đóng");
    assert_eq!(flush1.op_code, OP_FLUSH);
    assert_eq!(flush1.seq_id, 1);
    assert_eq!(handle.state(), PipelineState::VadStart);

    handle.on_vad_end(vec![0.0f32; 1024]).unwrap();
    let flush_end = tokio::time::timeout(Duration::from_millis(200), control_rx.recv())
        .await
        .expect("VadEnd: phải có OP_FLUSH chuyển epoch")
        .expect("control channel đóng");
    assert_eq!(flush_end.op_code, OP_FLUSH);
    assert_eq!(flush_end.seq_id, 2);

    let preemption_start = Instant::now();
    handle.on_vad_start().unwrap();
    let flush2 = tokio::time::timeout(Duration::from_millis(200), control_rx.recv())
        .await
        .expect("Ngắt trong SttProcessing/Idle: phải có OP_FLUSH ngay")
        .expect("control channel đóng");
    assert_eq!(flush2.op_code, OP_FLUSH);
    assert_eq!(flush2.seq_id, 3);
    assert!(
        preemption_start.elapsed() < Duration::from_millis(100),
        "độ trễ ngắt actor vượt ngưỡng"
    );
    assert_eq!(handle.state(), PipelineState::VadStart);

    handle
        .event_tx
        .send(PipelineEvent::SttCompleted {
            session_id: 0,
            result: Ok(Some("stale callback".to_string())),
        })
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(30)).await;
    assert_eq!(
        handle.state(),
        PipelineState::VadStart,
        "callback STT của session_id cũ không được đổi trạng thái"
    );
}

#[test]
fn sec_a2_04_va_13_hang_tran_va_canh_bao_env() {
    assert_eq!(MAX_BARGE_IN_MIN_MS, 2_000);
    assert_eq!(MAX_PENDING_BARGE_IN_SAMPLES, 32_000);
    assert_eq!(
        barge_in_min_duration_from(Some("9999999999")),
        Duration::from_millis(MAX_BARGE_IN_MIN_MS)
    );
    assert_eq!(vad_sample_rate_from(Some("0")), DEFAULT_VAD_SAMPLE_RATE);
    assert_eq!(
        barge_in_sustained_frames_for_ms(
            512,
            vad_sample_rate_from(Some("0")) as usize,
            DEFAULT_BARGE_IN_MIN_MS
        ),
        Some(10)
    );
}
