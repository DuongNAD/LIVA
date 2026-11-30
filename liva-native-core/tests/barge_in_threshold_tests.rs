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
    PipelineState, VoiceOutbound, WebRTCActor, WebRTCPipelineHandle,
};
use liva_native_core::{AppState, db, stt, tts};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;

/// Bật ngưỡng trong actor (giá trị chỉ dùng làm cờ + log; không phải số đo).
const HOLD: Duration = Duration::from_millis(300);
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

fn spawn_actor(state: PipelineState) -> (WebRTCPipelineHandle, mpsc::Receiver<VoiceFrame>) {
    let (speaker_tx, _speaker_rx) = mpsc::channel::<VoiceFrame>(128);
    let (control_tx, control_rx) = mpsc::channel::<VoiceFrame>(128);
    let (handle, actor) = WebRTCActor::new(
        build_test_app_state(),
        VoiceOutbound::new(speaker_tx, control_tx),
        "barge_in_threshold".to_string(),
        Arc::new(std::sync::Mutex::new(None)),
    );
    let actor = actor.with_barge_in_hold(HOLD).with_state_for_test(state);
    tokio::spawn(actor.run());
    (handle, control_rx)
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
