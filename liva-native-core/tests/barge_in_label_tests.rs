//! N13j: phân biệt ngắt lời bằng giọng (`barge_in`) với đổi phiên / ngắt lệnh
//! (`session_cancelled`) trong pipeline WebRTC và ghi `err_kind` vào `turn_ledger`.

use liva_native_core::agent::graph::{
    ConversationMemoryScope, SpokenTracker, build_pipeline_graph_with_tracker,
};
use liva_native_core::agent::state::AgentState;
use liva_native_core::crypto::EncryptionEngine;
use liva_native_core::webrtc::frame::{OP_FLUSH, VoiceFrame};
use liva_native_core::webrtc::pipeline::{
    PipelineState, VoiceCancelReason, VoiceOutbound, WebRTCActor, WebRTCPipelineHandle,
};
use liva_native_core::{AppState, db, stt, tts};
use serde_json::json;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::time::Duration;
use tokio::sync::mpsc;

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

fn spawn_actor(
    state: PipelineState,
    hold: Duration,
    tracker: SpokenTracker,
) -> (WebRTCPipelineHandle, mpsc::Receiver<VoiceFrame>) {
    let (speaker_tx, _speaker_rx) = mpsc::channel::<VoiceFrame>(128);
    let (control_tx, control_rx) = mpsc::channel::<VoiceFrame>(128);
    let (handle, actor) = WebRTCActor::new(
        build_test_app_state(),
        VoiceOutbound::new(speaker_tx, control_tx),
        "barge_in_label_test".to_string(),
        Arc::new(std::sync::Mutex::new(None)),
    );
    let actor = actor
        .with_barge_in_hold(hold)
        .with_tracker_for_test(tracker)
        .with_state_for_test(state);
    tokio::spawn(actor.run());
    (handle, control_rx)
}

#[tokio::test]
async fn speech_sustained_during_tts_marks_barge_in_cancel_reason() {
    let tracker = SpokenTracker::new();
    let (handle, mut control_rx) = spawn_actor(
        PipelineState::TtsSpeaking,
        Duration::from_millis(300),
        tracker.clone(),
    );

    handle.on_vad_start().unwrap();
    tokio::time::sleep(Duration::from_millis(30)).await;
    handle.on_speech_sustained().unwrap();
    tokio::time::sleep(Duration::from_millis(60)).await;

    assert_eq!(handle.state(), PipelineState::VadStart);
    assert_eq!(handle.last_cancel_reason(), VoiceCancelReason::BargeIn);
    assert!(
        tracker.is_barge_in_cancel(),
        "SpeechSustained lúc TtsSpeaking phải đánh dấu barge_in vào tracker"
    );
    let flush = control_rx.try_recv().expect("phải phát OP_FLUSH");
    assert_eq!(flush.op_code, OP_FLUSH);

    // Khi VadEnd tới sau VadStart của chính cú ngắt lời này, nhãn trên handle vẫn phải là BargeIn.
    handle.on_vad_end(vec![0.05f32; 1600]).unwrap();
    tokio::time::sleep(Duration::from_millis(60)).await;
    assert_eq!(handle.last_cancel_reason(), VoiceCancelReason::BargeIn);
    assert!(tracker.is_barge_in_cancel());
}

#[tokio::test]
async fn immediate_vad_start_during_llm_or_zero_hold_tts_marks_barge_in() {
    let llm_tracker = SpokenTracker::new();
    let (llm_handle, mut llm_ctrl) = spawn_actor(
        PipelineState::LlmGenerating,
        Duration::from_millis(300),
        llm_tracker.clone(),
    );

    llm_handle.on_vad_start().unwrap();
    tokio::time::sleep(Duration::from_millis(60)).await;

    assert_eq!(llm_handle.state(), PipelineState::VadStart);
    assert_eq!(llm_handle.last_cancel_reason(), VoiceCancelReason::BargeIn);
    assert!(llm_tracker.is_barge_in_cancel());
    assert_eq!(llm_ctrl.try_recv().expect("OP_FLUSH").op_code, OP_FLUSH);

    let tts_tracker = SpokenTracker::new();
    let (tts_handle, mut tts_ctrl) = spawn_actor(
        PipelineState::TtsSpeaking,
        Duration::ZERO,
        tts_tracker.clone(),
    );

    tts_handle.on_vad_start().unwrap();
    tokio::time::sleep(Duration::from_millis(60)).await;

    assert_eq!(tts_handle.state(), PipelineState::VadStart);
    assert_eq!(tts_handle.last_cancel_reason(), VoiceCancelReason::BargeIn);
    assert!(tts_tracker.is_barge_in_cancel());
    assert_eq!(tts_ctrl.try_recv().expect("OP_FLUSH").op_code, OP_FLUSH);
}

#[tokio::test]
async fn direct_vad_end_while_assistant_active_marks_barge_in() {
    let tracker = SpokenTracker::new();
    let (handle, mut control_rx) = spawn_actor(
        PipelineState::LlmGenerating,
        Duration::from_millis(300),
        tracker.clone(),
    );

    handle.on_vad_end(vec![0.05f32; 1600]).unwrap();
    tokio::time::sleep(Duration::from_millis(60)).await;

    assert_eq!(handle.last_cancel_reason(), VoiceCancelReason::BargeIn);
    assert!(tracker.is_barge_in_cancel());
    assert_eq!(control_rx.try_recv().expect("OP_FLUSH").op_code, OP_FLUSH);
}

#[tokio::test]
async fn interrupt_and_speak_text_keep_session_cancelled_not_barge_in() {
    let int_tracker = SpokenTracker::new();
    let (int_handle, _) = spawn_actor(
        PipelineState::TtsSpeaking,
        Duration::from_millis(300),
        int_tracker.clone(),
    );

    int_handle.on_interrupted().unwrap();
    tokio::time::sleep(Duration::from_millis(60)).await;

    assert_eq!(
        int_handle.last_cancel_reason(),
        VoiceCancelReason::SessionCancelled
    );
    assert!(!int_tracker.is_barge_in_cancel());

    let speak_tracker = SpokenTracker::new();
    let (speak_handle, _) = spawn_actor(
        PipelineState::LlmGenerating,
        Duration::from_millis(300),
        speak_tracker.clone(),
    );

    speak_handle.speak_text("Chuyển câu.".to_string()).unwrap();
    tokio::time::sleep(Duration::from_millis(60)).await;

    assert_eq!(
        speak_handle.last_cancel_reason(),
        VoiceCancelReason::SessionCancelled
    );
    assert!(!speak_tracker.is_barge_in_cancel());
}

async fn run_aborted_graph_and_read_ledger_row(barge_in: bool) -> (String, Option<String>) {
    let state_shared = build_test_app_state();
    let scope = ConversationMemoryScope::new("test_user", "n13j_ledger_conv").unwrap();
    let (tx, _rx) = mpsc::channel(16);
    // Phiên hiện hành = 2 != session_id = 1 của đồ thị ⇒ bị huỷ khi vào chat_completion.
    let active_id = Arc::new(AtomicU64::new(2));
    let tracker = SpokenTracker::new();
    tracker.mark_cancel_reason(barge_in);

    let graph = build_pipeline_graph_with_tracker(
        Arc::clone(&state_shared),
        scope,
        tx,
        None,
        1,
        active_id,
        tracker,
    );

    let mut init = AgentState::default();
    init.messages.push(json!({
        "role": "user",
        "content": "Xin chào LIVA"
    }));
    let _ = graph.run(init).await.unwrap_err();

    for _ in 0..60 {
        let row: Option<(String, Option<String>)> = {
            let conn = state_shared.db.readers.get().unwrap();
            conn.query_row(
                "SELECT outcome, err_kind FROM turn_ledger WHERE ended_at IS NOT NULL",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .ok()
        };
        if let Some(found) = row {
            return found;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("turn_ledger chưa đóng lượt sau 3 giây");
}

#[tokio::test]
async fn graph_barge_in_vs_non_barge_in_writes_distinct_err_kind_in_turn_ledger() {
    assert_eq!(
        run_aborted_graph_and_read_ledger_row(true).await,
        ("aborted".to_string(), Some("barge_in".to_string()))
    );
    let (outcome, kind) = run_aborted_graph_and_read_ledger_row(false).await;
    assert_eq!(outcome, "aborted");
    assert_ne!(kind.as_deref(), Some("barge_in"));
}
