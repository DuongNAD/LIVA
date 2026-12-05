//! R5-2: lệnh dừng ngắn lúc `TtsSpeaking`, với STT giả (không cần model).
//!
//! Đoạn ngắn = `VadStart` rồi `VadEnd` mà không có `SpeechSustained` (dưới
//! ngưỡng N24). STT chỉ được gọi khi đoạn đó kết thúc lúc `TtsSpeaking`.

use liva_native_core::agent::graph::SpokenTracker;
use liva_native_core::crypto::EncryptionEngine;
use liva_native_core::webrtc::frame::{OP_FLUSH, VoiceFrame};
use liva_native_core::webrtc::pipeline::{
    PipelineState, StopStt, VoiceOutbound, WebRTCActor, WebRTCPipelineHandle,
};
use liva_native_core::webrtc::vad::DEFAULT_BARGE_IN_MIN_MS;
use liva_native_core::{AppState, db, stt, tts};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use tokio::sync::mpsc;

const HOLD: Duration = Duration::from_millis(DEFAULT_BARGE_IN_MIN_MS);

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

/// STT giả trả `reply` và đếm số lần được gọi.
fn fake_stt(reply: Option<&'static str>) -> (StopStt, Arc<AtomicUsize>) {
    let calls = Arc::new(AtomicUsize::new(0));
    let c = Arc::clone(&calls);
    let f: StopStt = Arc::new(move |_| {
        c.fetch_add(1, Ordering::SeqCst);
        Ok(reply.map(str::to_string))
    });
    (f, calls)
}

fn spawn_actor(
    state: PipelineState,
    stt: StopStt,
    tracker: Option<SpokenTracker>,
) -> (WebRTCPipelineHandle, mpsc::Receiver<VoiceFrame>) {
    let (speaker_tx, _speaker_rx) = mpsc::channel::<VoiceFrame>(128);
    let (control_tx, control_rx) = mpsc::channel::<VoiceFrame>(128);
    let (handle, actor) = WebRTCActor::new(
        build_test_app_state(),
        VoiceOutbound::new(speaker_tx, control_tx),
        "stop_command".to_string(),
        Arc::new(std::sync::Mutex::new(None)),
    );
    let mut actor = actor
        .with_barge_in_hold(HOLD)
        .with_state_for_test(state)
        .with_stop_stt_for_test(stt);
    if let Some(t) = tracker {
        actor = actor.with_tracker_for_test(t);
    }
    tokio::spawn(actor.run());
    (handle, control_rx)
}

/// Một đoạn ngắn kết thúc lúc `TtsSpeaking` (không có `SpeechSustained`).
async fn short_segment(handle: &WebRTCPipelineHandle) {
    handle.on_vad_start().unwrap();
    tokio::time::sleep(Duration::from_millis(30)).await;
    handle.on_vad_end(vec![0.05f32; 1600]).unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
}

#[tokio::test]
async fn short_stop_word_interrupts_tts() {
    let (stt, calls) = fake_stt(Some("Dừng."));
    let (handle, mut control_rx) = spawn_actor(PipelineState::TtsSpeaking, stt, None);

    short_segment(&handle).await;

    let flush = control_rx.try_recv().expect("phải có OP_FLUSH");
    assert_eq!(flush.op_code, OP_FLUSH);
    assert_eq!(flush.seq_id, 1, "session_id phải đổi");
    assert_eq!(handle.state(), PipelineState::Idle);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn short_noise_without_text_does_not_interrupt() {
    for reply in [None, Some(""), Some("  ")] {
        let (stt, calls) = fake_stt(reply);
        let (handle, mut control_rx) = spawn_actor(PipelineState::TtsSpeaking, stt, None);
        short_segment(&handle).await;
        assert!(control_rx.try_recv().is_err(), "{reply:?}: không được huỷ");
        assert_eq!(handle.state(), PipelineState::TtsSpeaking);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }
}

#[tokio::test]
async fn backchannel_and_other_sentences_do_not_interrupt() {
    for reply in ["ừ", "đúng", "dừng lại đi bạn ơi", "hôm nay trời đẹp"] {
        let (stt, _) = fake_stt(Some(reply));
        let (handle, mut control_rx) = spawn_actor(PipelineState::TtsSpeaking, stt, None);
        short_segment(&handle).await;
        assert!(control_rx.try_recv().is_err(), "{reply}: không được huỷ");
        assert_eq!(handle.state(), PipelineState::TtsSpeaking);
    }
}

#[tokio::test]
async fn stop_word_matching_spoken_clause_is_treated_as_echo() {
    let tracker = SpokenTracker::new();
    tracker.record_clause("Mình sẽ dừng ở đây nhé.", Some(3));
    let (stt, _) = fake_stt(Some("dừng"));
    let (handle, mut control_rx) = spawn_actor(PipelineState::TtsSpeaking, stt, Some(tracker));
    short_segment(&handle).await;
    assert!(control_rx.try_recv().is_err());
    assert_eq!(handle.state(), PipelineState::TtsSpeaking);
}

/// Câu dài thường: `SpeechSustained` huỷ như N24 và STT dừng-lệnh không chạy.
#[tokio::test]
async fn long_speech_behaves_like_n24_without_extra_stt() {
    let (stt, calls) = fake_stt(Some("dừng"));
    let (handle, mut control_rx) = spawn_actor(PipelineState::TtsSpeaking, stt, None);

    handle.on_vad_start().unwrap();
    tokio::time::sleep(Duration::from_millis(30)).await;
    handle.on_speech_sustained().unwrap();
    let flush = tokio::time::timeout(Duration::from_millis(1000), control_rx.recv())
        .await
        .expect("phải huỷ ngay khi đủ ngưỡng")
        .expect("control channel đóng");
    assert_eq!(flush.op_code, OP_FLUSH);
    assert_eq!(handle.state(), PipelineState::VadStart);
    assert_eq!(calls.load(Ordering::SeqCst), 0, "không chạy STT thêm");
}

/// Lúc rảnh: đoạn nói là lượt thật (STT lượt thường), STT lệnh dừng không chạy.
#[tokio::test]
async fn idle_segment_does_not_run_stop_check() {
    let (stt, calls) = fake_stt(Some("dừng"));
    let (handle, _control_rx) = spawn_actor(PipelineState::Idle, stt, None);
    handle.on_vad_start().unwrap();
    tokio::time::sleep(Duration::from_millis(30)).await;
    handle.on_vad_end(vec![0.05f32; 1600]).unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

/// Đoạn "ngắn" nhưng dài hơn trần chi phí thì không tốn STT.
#[tokio::test]
async fn segment_over_cost_cap_skips_stt() {
    let (stt, calls) = fake_stt(Some("dừng"));
    let (handle, mut control_rx) = spawn_actor(PipelineState::TtsSpeaking, stt, None);
    handle.on_vad_start().unwrap();
    tokio::time::sleep(Duration::from_millis(30)).await;
    handle.on_vad_end(vec![0.05f32; 16_000 * 3]).unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    assert!(control_rx.try_recv().is_err());
}

/// Lệnh dừng tiếng Việt không dấu (không mơ hồ) cũng huỷ lượt và tăng `session_id`.
#[tokio::test]
async fn unaccented_vietnamese_stop_commands_interrupt_tts() {
    for reply in [
        "dung lai",
        "dung di",
        "ngung",
        "ngung lai",
        "thoi",
        "thoi di",
        "thoi nhe",
        "du roi",
        "im di",
        "im lang",
        "im lang di",
    ] {
        let (stt, calls) = fake_stt(Some(reply));
        let (handle, mut control_rx) = spawn_actor(PipelineState::TtsSpeaking, stt, None);

        short_segment(&handle).await;

        let flush = control_rx
            .try_recv()
            .unwrap_or_else(|_| panic!("{reply}: phải phát OP_FLUSH"));
        assert_eq!(flush.op_code, OP_FLUSH);
        assert_eq!(flush.seq_id, 1, "{reply}: session_id phải đổi");
        assert_eq!(handle.state(), PipelineState::Idle);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }
}

/// Tiếng đệm không dấu và từ mơ hồ `"dung"` (trùng `"đúng"`) không được huỷ TTS.
#[tokio::test]
async fn unaccented_backchannels_and_ambiguous_dung_do_not_interrupt() {
    for reply in ["vang", "da", "dung roi", "um", "dung"] {
        let (stt, calls) = fake_stt(Some(reply));
        let (handle, mut control_rx) = spawn_actor(PipelineState::TtsSpeaking, stt, None);
        short_segment(&handle).await;
        assert!(
            control_rx.try_recv().is_err(),
            "{reply}: không được huỷ TTS"
        );
        assert_eq!(handle.state(), PipelineState::TtsSpeaking);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }
}

/// Lệnh không dấu trùng mệnh đề có dấu đang phát bị coi là tiếng vọng; lệnh có
/// dấu `"dừng"` không bị chặn nhầm bởi mệnh đề chứa `"đúng"`.
#[tokio::test]
async fn unaccented_echo_rejected_while_accented_stop_beats_different_tone() {
    let tracker_echo = SpokenTracker::new();
    tracker_echo.record_clause("Tôi sẽ dừng lại ở đây nhé.", Some(3));
    let (stt_echo, _) = fake_stt(Some("dung lai"));
    let (handle_echo, mut control_rx_echo) =
        spawn_actor(PipelineState::TtsSpeaking, stt_echo, Some(tracker_echo));
    short_segment(&handle_echo).await;
    assert!(
        control_rx_echo.try_recv().is_err(),
        "\"dung lai\" khớp mệnh đề có dấu \"dừng lại\" phải bị bỏ như tiếng vọng"
    );
    assert_eq!(handle_echo.state(), PipelineState::TtsSpeaking);

    let tracker_tone = SpokenTracker::new();
    tracker_tone.record_clause("Câu trả lời đó đúng rồi.", Some(3));
    let (stt_tone, _) = fake_stt(Some("dừng"));
    let (handle_tone, mut control_rx_tone) =
        spawn_actor(PipelineState::TtsSpeaking, stt_tone, Some(tracker_tone));
    short_segment(&handle_tone).await;
    let flush = control_rx_tone
        .try_recv()
        .expect("\"dừng\" có dấu không được bị chặn nhầm bởi \"đúng\"");
    assert_eq!(flush.op_code, OP_FLUSH);
    assert_eq!(flush.seq_id, 1);
    assert_eq!(handle_tone.state(), PipelineState::Idle);
}
