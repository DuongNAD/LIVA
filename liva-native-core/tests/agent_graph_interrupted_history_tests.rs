//! N23 (R1-1), phần đồ thị: lượt bị huỷ sau nút `router`.
//!
//! Test `hien_trang_*` mô tả hành vi của `StateGraph::run_internal` khi nút trả
//! `Err`: state của nút đó bị bỏ, checkpoint dừng ở sau nút `router` — có tin
//! `user` của lượt mà không có tin `assistant` nào.

use liva_native_core::agent::graph::{
    INTERRUPTED_TURN_KEY, SpokenTracker, StateGraph, interrupted_turn_recovery,
};
use liva_native_core::agent::memory::SqliteCheckpointer;
use liva_native_core::agent::state::AgentState;
use liva_native_core::crypto::EncryptionEngine;
use liva_native_core::db::DatabasePool;
use serde_json::json;
use std::sync::Arc;

fn checkpointer() -> Arc<SqliteCheckpointer> {
    let db = DatabasePool::new_in_memory().expect("in-memory db");
    Arc::new(SqliteCheckpointer::new(
        Arc::new(db),
        EncryptionEngine::new("n23-interrupted-turn-test-key-32b"),
    ))
}

fn state_user(text: &str) -> AgentState {
    AgentState {
        messages: vec![json!({"role": "user", "content": text})],
        current_node: "router".to_string(),
        context: Default::default(),
    }
}

/// Đồ thị giả của đường thoại: `router` thành công rồi `chat_completion` bị huỷ
/// (trả `Err` giống `LLM_STREAM_ABORT_PREFIX`).
fn graph_bi_huy(cp: Arc<SqliteCheckpointer>, thread: &str) -> StateGraph {
    let mut g = StateGraph::new().with_checkpointer(cp, thread);
    g.add_node("router", |mut s: AgentState| async move {
        s.current_node = "chat_completion".to_string();
        Ok(s)
    });
    g.add_node("chat_completion", |_s: AgentState| async move {
        Err::<AgentState, String>("LLM stream aborted: session cancelled".to_string())
    });
    g.set_entry_point("router");
    g
}

fn graph_voi_mong(
    cp: Arc<SqliteCheckpointer>,
    thread: &str,
    tracker: &SpokenTracker,
) -> StateGraph {
    let mut g = graph_bi_huy(cp, thread);
    g.set_error_recovery(interrupted_turn_recovery(tracker.clone()));
    g
}

#[tokio::test]
async fn bi_ngat_sau_k_menh_de_thi_checkpoint_co_dung_k_menh_de() {
    let cp = checkpointer();
    let tracker = SpokenTracker::new();
    tracker.record_clause("Ngày xưa có một cô bé,", Some(2));
    tracker.record_clause("tên là Lọ Lem.", Some(5));
    tracker.record_clause("Cô sống với dì ghẻ.", Some(9));
    tracker.mark_played(5);
    let g = graph_voi_mong(cp.clone(), "n23-k2", &tracker);

    // Lỗi của nút vẫn được trả nguyên cho người gọi.
    let err = g.run(state_user("kể chuyện cổ tích")).await.unwrap_err();
    assert!(err.contains("session cancelled"));

    let saved = cp.load_checkpoint("n23-k2").await.unwrap().unwrap();
    assert_eq!(saved.messages.len(), 2);
    assert_eq!(saved.messages[0]["role"], "user");
    assert_eq!(saved.messages[1]["role"], "assistant");
    assert_eq!(
        saved.messages[1]["content"],
        "Ngày xưa có một cô bé, tên là Lọ Lem."
    );
    assert_eq!(saved.current_node, "__END__", "lượt đã đóng, không resume");
    // Cờ nằm ngoài nội dung tin; nội dung không có chữ đánh dấu.
    assert_eq!(saved.context[INTERRUPTED_TURN_KEY]["clauses"], 2);
    let content = saved.messages[1]["content"]
        .as_str()
        .unwrap()
        .to_lowercase();
    assert!(!content.contains("ngắt") && !content.contains("interrupted"));
    assert!(saved.messages[1].get("interrupted").is_none());
}

#[tokio::test]
async fn bi_ngat_khi_k_bang_0_thi_khong_them_tin_assistant() {
    let cp = checkpointer();
    // Có mệnh đề đã tổng hợp nhưng chưa phát gói nào.
    let tracker = SpokenTracker::new();
    tracker.record_clause("Chưa ai nghe câu này.", Some(3));
    let g = graph_voi_mong(cp.clone(), "n23-k0", &tracker);

    g.run(state_user("kể chuyện")).await.unwrap_err();

    let saved = cp.load_checkpoint("n23-k0").await.unwrap().unwrap();
    assert_eq!(saved.messages.len(), 1);
    assert!(!saved.messages.iter().any(|m| m["role"] == "assistant"));
    assert!(!saved.context.contains_key(INTERRUPTED_TURN_KEY));
}

#[tokio::test]
async fn hien_trang_luot_bi_huy_sau_router_khong_co_tin_assistant() {
    let cp = checkpointer();
    let g = graph_bi_huy(cp.clone(), "n23-hien-trang");
    let err = g.run(state_user("kể chuyện cổ tích")).await.unwrap_err();
    assert!(err.contains("session cancelled"));

    let saved = cp
        .load_checkpoint("n23-hien-trang")
        .await
        .unwrap()
        .expect("router đã lưu checkpoint");
    assert_eq!(saved.current_node, "chat_completion");
    assert_eq!(saved.messages.len(), 1, "chỉ có tin user của lượt");
    assert!(
        !saved.messages.iter().any(|m| m["role"] == "assistant"),
        "hiện trạng: không có tin assistant nào cho lượt bị huỷ"
    );
}

// =========================================================================
// M44 (N23 post-LLM TTS interruption): LLM đã sinh xong và lưu bản đầy đủ
// vào checkpoint + đóng turn_ledger='completed', nhưng TTS vẫn đang phát và
// người dùng ngắt lời (qua N24 SpeechSustained hoặc N35 lệnh dừng "Dừng.").
// =========================================================================

fn build_post_llm_app_state() -> Arc<liva_native_core::AppState> {
    let db = DatabasePool::new_in_memory().expect("in-memory db");
    let stt_manager = liva_native_core::stt::SttManager::new("non-existent-model");
    let mock_capturer = Arc::new(liva_native_core::vision::capture::MockScreenCapturer::new(
        64,
        64,
        liva_native_core::vision::capture::PixelFormat::Rgba,
    ));
    Arc::new(liva_native_core::AppState {
        db,
        crypto: EncryptionEngine::new("n23-post-llm-reconcile-key-32-by"),
        stt: tokio::sync::Mutex::new(stt_manager),
        tts: tokio::sync::Mutex::new(None),
        tts_player: liva_native_core::tts::audio::TtsAudioPlayer::new(None),
        llm: liva_native_core::AppState::mock_llm(),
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
        cua: liva_native_core::AppState::mock_cua(),
    })
}

async fn seed_completed_llm_turn(
    state_shared: &Arc<liva_native_core::AppState>,
    thread_id: &str,
    turn_id: &str,
    full_reply: &str,
) -> Arc<SqliteCheckpointer> {
    use liva_native_core::db::turn_ledger::{TurnClose, TurnOutcome, close_turn, open_turn};

    let cp = Arc::new(SqliteCheckpointer::new(
        Arc::new(state_shared.db.clone()),
        state_shared.crypto.clone(),
    ));
    let completed_state = AgentState {
        messages: vec![
            json!({"role": "user", "content": "kể chuyện cổ tích"}),
            json!({"role": "assistant", "content": full_reply}),
        ],
        current_node: "__END__".to_string(),
        context: Default::default(),
    };
    cp.save_checkpoint(thread_id, &completed_state)
        .await
        .expect("seed completed checkpoint");

    let tid = turn_id.to_string();
    state_shared
        .db
        .spawn_writer(move |conn| {
            open_turn(conn, &tid, "voice", 1_000)?;
            close_turn(
                conn,
                &tid,
                &TurnClose {
                    ended_at_ms: 1_250,
                    outcome: TurnOutcome::Completed,
                    model_id: Some("gemma-4-e4b".to_string()),
                    prompt_tokens: Some(42),
                    reused_prefix_tokens: None,
                    completion_tokens: Some(18),
                    dropped_slices: None,
                    partial_reply: None,
                    err_kind: None,
                },
            )?;
            Ok(())
        })
        .await
        .expect("seed completed turn_ledger");
    cp
}

async fn wait_for_ledger_outcome(
    db: &DatabasePool,
    turn_id: &str,
    expected_outcome: &str,
) -> (String, Option<String>, Option<String>) {
    for _ in 0..80 {
        let tid = turn_id.to_string();
        let row: (String, Option<String>, Option<String>) = db
            .spawn_writer(move |conn| {
                conn.query_row(
                    "SELECT outcome, err_kind, partial_reply FROM turn_ledger WHERE turn_id = ?1",
                    [&tid],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
            })
            .await
            .expect("query turn_ledger");
        if row.0 == expected_outcome {
            return row;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    let tid = turn_id.to_string();
    db.spawn_writer(move |conn| {
        conn.query_row(
            "SELECT outcome, err_kind, partial_reply FROM turn_ledger WHERE turn_id = ?1",
            [&tid],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
    })
    .await
    .expect("query turn_ledger final")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn post_llm_ngat_loi_n35_stop_sau_k_menh_de_dong_bo_checkpoint_va_turn_ledger() {
    use liva_native_core::webrtc::frame::{OP_FLUSH, VoiceFrame};
    use liva_native_core::webrtc::pipeline::{
        PipelineState, StopStt, VoiceOutbound, WebRTCActor, record_sent_clause,
    };
    use liva_native_core::webrtc::vad::DEFAULT_BARGE_IN_MIN_MS;
    use std::time::Duration;
    use tokio::sync::mpsc;

    let state_shared = build_post_llm_app_state();
    let thread_id = "n23-post-llm-n35-k1";
    let turn_id = "turn-post-llm-k1";
    let full = "Ngày xưa có một cô bé, tên là Lọ Lem. Cô sống với dì ghẻ.";
    let cp = seed_completed_llm_turn(&state_shared, thread_id, turn_id, full).await;

    let tracker = SpokenTracker::new();
    record_sent_clause(&tracker, "Ngày xưa có một cô bé,", 0, 2);
    record_sent_clause(&tracker, "tên là Lọ Lem.", 2, 5);
    record_sent_clause(&tracker, "Cô sống với dì ghẻ.", 5, 9);
    tracker.mark_tts_finished();
    tracker.record_turn_completed(Some(turn_id.to_string()), None);

    let (speaker_tx, _speaker_rx) = mpsc::channel::<VoiceFrame>(64);
    let (control_tx, mut control_rx) = mpsc::channel::<VoiceFrame>(64);
    let stop_stt: StopStt = Arc::new(|_| Ok(Some("Dừng.".to_string())));

    let (handle, actor) = WebRTCActor::new(
        Arc::clone(&state_shared),
        VoiceOutbound::new(speaker_tx, control_tx),
        thread_id.to_string(),
        Arc::new(std::sync::Mutex::new(None)),
    );
    let actor = actor
        .with_barge_in_hold(Duration::from_millis(DEFAULT_BARGE_IN_MIN_MS))
        .with_state_for_test(PipelineState::TtsSpeaking)
        .with_stop_stt_for_test(stop_stt)
        .with_tracker_for_test(tracker);
    let actor_task = tokio::spawn(actor.run());

    // Người dùng mới nghe xong mệnh đề 1 (seq 1) rồi nói "Dừng." (N35)
    handle.on_ack_playing(0, 1).expect("ack clause 1");
    handle.on_vad_start().expect("vad start");
    tokio::time::sleep(Duration::from_millis(25)).await;
    handle.on_vad_end(vec![0.05f32; 1600]).expect("vad end");

    let flush = tokio::time::timeout(Duration::from_secs(2), control_rx.recv())
        .await
        .expect("flush timeout")
        .expect("flush frame");
    assert_eq!(flush.op_code, OP_FLUSH);

    // Chờ nhánh đồng bộ hậu-LLM cập nhật checkpoint & turn_ledger
    let mut reconciled = None;
    for _ in 0..80 {
        let saved = cp.load_checkpoint(thread_id).await.unwrap().unwrap();
        if saved.messages.len() == 2 && saved.messages[1]["content"] == "Ngày xưa có một cô bé,"
        {
            reconciled = Some(saved);
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let saved = reconciled.expect("checkpoint phải được rút về đúng 1 mệnh đề đã nghe");
    assert_eq!(saved.current_node, "__END__");
    assert_eq!(saved.context[INTERRUPTED_TURN_KEY]["clauses"], 1);
    let content = saved.messages[1]["content"].as_str().unwrap();
    assert!(!content.contains("Lọ Lem") && !content.contains("dì ghẻ"));
    assert!(!content.to_lowercase().contains("ngắt"));
    assert!(saved.messages[1].get("interrupted").is_none());

    let (outcome, err_kind, partial_reply) =
        wait_for_ledger_outcome(&state_shared.db, turn_id, "aborted").await;
    assert_eq!(outcome, "aborted");
    // Lệnh dừng N35 đi qua `handle_interrupted` ⇒ `VoiceCancelReason::SessionCancelled` (N13j).
    assert_eq!(err_kind.as_deref(), Some("session_cancelled"));
    let enc = partial_reply.expect("partial_reply phải được ghi khi k=1");
    assert!(
        enc.starts_with("v2:"),
        "partial_reply phải mã hoá, không plaintext"
    );
    assert_eq!(
        state_shared.crypto.try_decrypt(&enc).as_deref(),
        Ok("Ngày xưa có một cô bé,")
    );

    actor_task.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn post_llm_ngat_loi_n24_sustained_khi_k_bang_0_go_tin_assistant_chua_nghe() {
    use liva_native_core::webrtc::frame::{OP_FLUSH, VoiceFrame};
    use liva_native_core::webrtc::pipeline::{
        PipelineState, VoiceOutbound, WebRTCActor, record_sent_clause,
    };
    use liva_native_core::webrtc::vad::DEFAULT_BARGE_IN_MIN_MS;
    use std::time::Duration;
    use tokio::sync::mpsc;

    let state_shared = build_post_llm_app_state();
    let thread_id = "n23-post-llm-n24-k0";
    let turn_id = "turn-post-llm-k0";
    let cp = seed_completed_llm_turn(
        &state_shared,
        thread_id,
        turn_id,
        "Mệnh đề một. Mệnh đề hai.",
    )
    .await;

    let tracker = SpokenTracker::new();
    record_sent_clause(&tracker, "Mệnh đề một.", 0, 2);
    record_sent_clause(&tracker, "Mệnh đề hai.", 2, 5);
    tracker.mark_tts_finished();
    tracker.record_turn_completed(Some(turn_id.to_string()), None);

    let (speaker_tx, _speaker_rx) = mpsc::channel::<VoiceFrame>(64);
    let (control_tx, mut control_rx) = mpsc::channel::<VoiceFrame>(64);
    let (handle, actor) = WebRTCActor::new(
        Arc::clone(&state_shared),
        VoiceOutbound::new(speaker_tx, control_tx),
        thread_id.to_string(),
        Arc::new(std::sync::Mutex::new(None)),
    );
    let actor = actor
        .with_barge_in_hold(Duration::from_millis(DEFAULT_BARGE_IN_MIN_MS))
        .with_state_for_test(PipelineState::TtsSpeaking)
        .with_tracker_for_test(tracker);
    let actor_task = tokio::spawn(actor.run());

    // Chưa có ack nào (k = 0); người dùng nói đè vượt ngưỡng N24 (`SpeechSustained`)
    handle.on_vad_start().expect("vad start");
    handle.on_speech_sustained().expect("speech sustained");

    let flush = tokio::time::timeout(Duration::from_secs(2), control_rx.recv())
        .await
        .expect("flush timeout")
        .expect("flush frame");
    assert_eq!(flush.op_code, OP_FLUSH);

    let mut popped = None;
    for _ in 0..80 {
        let saved = cp.load_checkpoint(thread_id).await.unwrap().unwrap();
        if saved.messages.len() == 1 {
            popped = Some(saved);
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    let saved = popped.expect("khi k = 0 phải gỡ tin assistant chưa nghe khỏi checkpoint");
    assert_eq!(saved.messages[0]["role"], "user");
    assert!(!saved.context.contains_key(INTERRUPTED_TURN_KEY));

    let (outcome, err_kind, partial_reply) =
        wait_for_ledger_outcome(&state_shared.db, turn_id, "aborted").await;
    assert_eq!(outcome, "aborted");
    // Ngắt lời bằng giọng lúc `TtsSpeaking` ⇒ `VoiceCancelReason::BargeIn` ⇒ `barge_in` (N13j).
    assert_eq!(err_kind.as_deref(), Some("barge_in"));
    assert!(partial_reply.is_none(), "k = 0 giữ partial_reply = NULL");

    actor_task.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn post_llm_ngat_loi_khi_da_nghe_du_va_khong_ngat_n24_n35_giu_nguyen_checkpoint() {
    use liva_native_core::webrtc::frame::{OP_FLUSH, VoiceFrame};
    use liva_native_core::webrtc::pipeline::{
        PipelineState, StopStt, VoiceOutbound, WebRTCActor, record_sent_clause,
    };
    use liva_native_core::webrtc::vad::DEFAULT_BARGE_IN_MIN_MS;
    use std::time::Duration;
    use tokio::sync::mpsc;

    // 1. Đã nghe đủ 100% mệnh đề (tts_finished = true, ack tới seq cuối) rồi bị ngắt -> giữ nguyên
    let state_all = build_post_llm_app_state();
    let thread_all = "n23-post-llm-all-heard";
    let turn_all = "turn-post-llm-all";
    let full = "Câu một. Câu hai.";
    let cp_all = seed_completed_llm_turn(&state_all, thread_all, turn_all, full).await;

    let tracker_all = SpokenTracker::new();
    record_sent_clause(&tracker_all, "Câu một.", 0, 2);
    record_sent_clause(&tracker_all, "Câu hai.", 2, 5);
    tracker_all.mark_tts_finished();
    tracker_all.record_turn_completed(Some(turn_all.to_string()), None);

    let (stx, _srx) = mpsc::channel::<VoiceFrame>(64);
    let (ctx, mut crx) = mpsc::channel::<VoiceFrame>(64);
    let (handle_all, actor_all) = WebRTCActor::new(
        Arc::clone(&state_all),
        VoiceOutbound::new(stx, ctx),
        thread_all.to_string(),
        Arc::new(std::sync::Mutex::new(None)),
    );
    let task_all = tokio::spawn(
        actor_all
            .with_barge_in_hold(Duration::from_millis(DEFAULT_BARGE_IN_MIN_MS))
            .with_state_for_test(PipelineState::TtsSpeaking)
            .with_tracker_for_test(tracker_all)
            .run(),
    );
    handle_all.on_ack_playing(0, 4).expect("ack all");
    handle_all.on_vad_start().expect("vad start");
    handle_all.on_speech_sustained().expect("speech sustained");
    let flush = tokio::time::timeout(Duration::from_secs(2), crx.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(flush.op_code, OP_FLUSH);
    tokio::time::sleep(Duration::from_millis(120)).await;
    let saved_all = cp_all.load_checkpoint(thread_all).await.unwrap().unwrap();
    assert_eq!(saved_all.messages.len(), 2);
    assert_eq!(saved_all.messages[1]["content"], full);
    assert!(!saved_all.context.contains_key(INTERRUPTED_TURN_KEY));
    let (outcome_all, _, partial_all) =
        wait_for_ledger_outcome(&state_all.db, turn_all, "completed").await;
    assert_eq!(outcome_all, "completed");
    assert!(partial_all.is_none());
    task_all.abort();

    // 2. Backchannel N35 ("ừ") trong TtsSpeaking không huỷ -> checkpoint giữ nguyên
    let state_bc = build_post_llm_app_state();
    let thread_bc = "n23-post-llm-backchannel";
    let turn_bc = "turn-post-llm-bc";
    let cp_bc = seed_completed_llm_turn(&state_bc, thread_bc, turn_bc, full).await;
    let tracker_bc = SpokenTracker::new();
    record_sent_clause(&tracker_bc, "Câu một.", 0, 2);
    record_sent_clause(&tracker_bc, "Câu hai.", 2, 5);
    tracker_bc.mark_tts_finished();
    tracker_bc.record_turn_completed(Some(turn_bc.to_string()), None);

    let (stx2, _srx2) = mpsc::channel::<VoiceFrame>(64);
    let (ctx2, mut crx2) = mpsc::channel::<VoiceFrame>(64);
    let bc_stt: StopStt = Arc::new(|_| Ok(Some("ừ".to_string())));
    let (handle_bc, actor_bc) = WebRTCActor::new(
        Arc::clone(&state_bc),
        VoiceOutbound::new(stx2, ctx2),
        thread_bc.to_string(),
        Arc::new(std::sync::Mutex::new(None)),
    );
    let task_bc = tokio::spawn(
        actor_bc
            .with_barge_in_hold(Duration::from_millis(DEFAULT_BARGE_IN_MIN_MS))
            .with_state_for_test(PipelineState::TtsSpeaking)
            .with_stop_stt_for_test(bc_stt)
            .with_tracker_for_test(tracker_bc)
            .run(),
    );
    handle_bc.on_vad_start().expect("vad start");
    tokio::time::sleep(Duration::from_millis(25)).await;
    handle_bc.on_vad_end(vec![0.05f32; 1600]).expect("vad end");
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(
        crx2.try_recv().is_err(),
        "backchannel không được phát OP_FLUSH"
    );
    let saved_bc = cp_bc.load_checkpoint(thread_bc).await.unwrap().unwrap();
    assert_eq!(saved_bc.messages.len(), 2);
    assert_eq!(saved_bc.messages[1]["content"], full);
    assert!(!saved_bc.context.contains_key(INTERRUPTED_TURN_KEY));
    task_bc.abort();

    // 3. Ở Idle (lượt trước đã kết thúc tự nhiên), on_vad_start không sửa ngược checkpoint
    let state_idle = build_post_llm_app_state();
    let thread_idle = "n23-post-llm-idle";
    let turn_idle = "turn-post-llm-idle";
    let cp_idle = seed_completed_llm_turn(&state_idle, thread_idle, turn_idle, full).await;
    let tracker_idle = SpokenTracker::new();
    record_sent_clause(&tracker_idle, "Câu một.", 0, 2);
    tracker_idle.record_turn_completed(Some(turn_idle.to_string()), None);

    let (stx3, _srx3) = mpsc::channel::<VoiceFrame>(64);
    let (ctx3, mut crx3) = mpsc::channel::<VoiceFrame>(64);
    let (handle_idle, actor_idle) = WebRTCActor::new(
        Arc::clone(&state_idle),
        VoiceOutbound::new(stx3, ctx3),
        thread_idle.to_string(),
        Arc::new(std::sync::Mutex::new(None)),
    );
    let task_idle = tokio::spawn(
        actor_idle
            .with_state_for_test(PipelineState::Idle)
            .with_tracker_for_test(tracker_idle)
            .run(),
    );
    handle_idle.on_vad_start().expect("vad start in idle");
    let flush3 = tokio::time::timeout(Duration::from_secs(2), crx3.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(flush3.op_code, OP_FLUSH);
    tokio::time::sleep(Duration::from_millis(120)).await;
    let saved_idle = cp_idle.load_checkpoint(thread_idle).await.unwrap().unwrap();
    assert_eq!(saved_idle.messages.len(), 2);
    assert_eq!(saved_idle.messages[1]["content"], full);
    assert!(!saved_idle.context.contains_key(INTERRUPTED_TURN_KEY));
    task_idle.abort();
}
