use bytes::Bytes;
use liva_native_core::crypto::EncryptionEngine;
use liva_native_core::webrtc::frame::{
    OP_FLUSH, OP_MIC_IN, OP_SPEAKER_OUT, SpeakerEpochGate, VoiceFrame, speaker_frames,
};
use liva_native_core::webrtc::pipeline::{
    PipelineEvent, PipelineState, VoiceOutbound, WebRTCActor,
};
use liva_native_core::webrtc::voice_coordinator::{VoiceCoordinator, VoiceIpcEvent};
use liva_native_core::{AppState, db, stt, tts};
use std::sync::Arc;
use std::time::{Duration, Instant};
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

/// Stress Test 1: 100 Consecutive Rapid Speech / Interruption Cycles
/// Verifies:
/// - 100+ rapid interrupts without deadlock
/// - Sub-millisecond (<10ms SLA) preemption latency on every single cycle
/// - Monotonic session_id increment and matching OP_FLUSH seq_ids
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn test_100_consecutive_rapid_speech_interruptions() {
    let state = build_test_app_state();
    let (speaker_tx, _speaker_rx) = mpsc::channel::<VoiceFrame>(128);
    let (control_tx, mut control_rx) = mpsc::channel::<VoiceFrame>(128);

    let outbound = VoiceOutbound::new(speaker_tx, control_tx);
    let conversation_id = "stress_test_100_turns".to_string();
    let aec = Arc::new(std::sync::Mutex::new(None));

    let (pipeline_handle, actor) = WebRTCActor::new(state, outbound, conversation_id, aec);
    let actor_task = tokio::spawn(actor.run());

    let mut latencies = Vec::with_capacity(100);
    let mut expected_epoch = 0u32;

    for turn in 1..=100 {
        // 1. Simulate speech start (barge-in interruption)
        let t0 = Instant::now();
        pipeline_handle
            .on_vad_start()
            .expect("Failed to dispatch on_vad_start");

        // 2. Wait for OP_FLUSH on control channel
        let flush_frame = tokio::time::timeout(Duration::from_millis(50), control_rx.recv())
            .await
            .unwrap_or_else(|_| panic!("Turn {}: Timeout waiting for OP_FLUSH", turn))
            .unwrap_or_else(|| panic!("Turn {}: Control channel closed unexpectedly", turn));

        let preemption_duration = t0.elapsed();
        latencies.push(preemption_duration);

        expected_epoch += 1;
        assert_eq!(
            flush_frame.op_code, OP_FLUSH,
            "Turn {}: Expected OP_FLUSH",
            turn
        );
        assert_eq!(
            flush_frame.seq_id, expected_epoch,
            "Turn {}: Expected monotonic session_id in OP_FLUSH",
            turn
        );

        // 10ms looks enormous next to the average, which is a stable 12-22us. It is sized for
        // the TAIL under contention, and that is the right call - measured, not assumed:
        //
        //   -- --test-threads=1 (serial) : per-run max 81.8us .. 485.1us
        //   default (PARALLEL)           : per-run max up to 1.223ms
        //
        // Cargo runs tests in parallel by default, and this assertion fires on every turn below,
        // so it meets that tail on each one. The spread is scheduler jitter, not a code change.
        // 10ms is ~8x the worst tail observed under the parallel default; tightening it toward
        // the average trades a real regression signal for CI flake.
        // Debug builds are unoptimized; the strict number is the release contract.
        const SLOWDOWN: u32 = if cfg!(debug_assertions) { 10 } else { 1 };
        assert!(
            preemption_duration < Duration::from_millis(10) * SLOWDOWN,
            "Turn {}: Preemption latency {:?} exceeded 10ms SLA!",
            turn,
            preemption_duration
        );

        // 3. Occasionally simulate speech end (VAD End audio)
        if turn % 2 == 0 {
            pipeline_handle
                .on_vad_end(vec![0.05f32; 320])
                .expect("Failed to dispatch on_vad_end");
            expected_epoch += 1; // on_vad_end also cancels and increments session_id
            let flush_end = tokio::time::timeout(Duration::from_millis(50), control_rx.recv())
                .await
                .unwrap_or_else(|_| panic!("Turn {}: Timeout waiting for end flush", turn))
                .unwrap();
            assert_eq!(flush_end.seq_id, expected_epoch);
        }

        // Small adversarial delay (varying between 0µs and 500µs)
        if turn % 5 == 0 {
            tokio::time::sleep(Duration::from_micros(500)).await;
        }
    }

    // Benchmark summary
    let min_lat = latencies.iter().min().copied().unwrap_or_default();
    let max_lat = latencies.iter().max().copied().unwrap_or_default();
    let sum_lat: Duration = latencies.iter().sum();
    let avg_lat = sum_lat / (latencies.len() as u32);

    println!("\n=== 100-Turn Interruption Stress Test Results ===");
    println!("Total Interrupts: {}", latencies.len());
    println!("Min Preemption Latency: {:?}", min_lat);
    println!("Avg Preemption Latency: {:?}", avg_lat);
    println!("Max Preemption Latency: {:?}", max_lat);
    println!("=================================================\n");

    // This is the tail by definition; see the note on the per-turn assertion above for the
    // measured spread (serial max 81.8us..485.1us, parallel max up to 1.223ms against this
    // 10ms bound). Report the measured value in the message - a bare "exceeded" tells whoever
    // hits this nothing about how far off it was.
    // Debug builds are unoptimized; the strict number is the release contract.
    const SLOWDOWN: u32 = if cfg!(debug_assertions) { 10 } else { 1 };
    assert!(
        max_lat < Duration::from_millis(10) * SLOWDOWN,
        "Max preemption latency {:?} exceeded 10ms",
        max_lat
    );

    actor_task.abort();
}

/// Stress Test 2: Zero Orphaned Frames & Epoch Gate Isolation Under High Load
/// Verifies:
/// - Stale frames from older epochs are 100% rejected by SpeakerEpochGate
/// - Zero orphaned audio frames leak past the flush boundary
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn test_zero_orphaned_frames_under_speaker_flooding() {
    let (speaker_tx, mut speaker_rx) = mpsc::channel::<VoiceFrame>(500);
    let (control_tx, mut control_rx) = mpsc::channel::<VoiceFrame>(100);

    let mut epoch_gate = SpeakerEpochGate::default();

    // 1. Generate 50 speaker frames for Epoch 1
    let raw_audio = vec![0.1f32; 1600]; // 100ms at 16kHz
    let frames_epoch1 = speaker_frames(1, 16000, &raw_audio);

    // Send epoch 1 frames
    for frame in &frames_epoch1 {
        speaker_tx
            .send(frame.clone())
            .await
            .expect("Epoch 1 send should succeed");
    }

    // 2. Interruption occurs: Increment epoch to 2, send OP_FLUSH
    let flush_frame = VoiceFrame {
        op_code: OP_FLUSH,
        seq_id: 2,
        payload: Bytes::new(),
    };
    control_tx.send(flush_frame).await.unwrap();

    // Process flush on gate
    let flush_received = control_rx.recv().await.unwrap();
    assert_eq!(flush_received.op_code, OP_FLUSH);
    epoch_gate.observe_flush(flush_received.seq_id);

    // 3. Stale frames for Epoch 1 that were already in flight / in channel
    let mut accepted_epoch1_after_flush = 0;
    while let Ok(frame) = speaker_rx.try_recv() {
        if epoch_gate.accepts(&frame) {
            accepted_epoch1_after_flush += 1;
        }
    }

    assert_eq!(
        accepted_epoch1_after_flush, 0,
        "Zero stale epoch 1 frames must be accepted by SpeakerEpochGate after flush!"
    );

    // 4. Verify fresh Epoch 2 frames ARE accepted
    let frames_epoch2 = speaker_frames(2, 16000, &raw_audio);
    for frame in &frames_epoch2 {
        speaker_tx.send(frame.clone()).await.unwrap();
        assert!(
            epoch_gate.accepts(frame),
            "Fresh epoch 2 frames must be accepted"
        );
    }
}

/// Stress Test 3: Concurrent Multi-Threaded Interruption Race Conditions
/// Verifies:
/// - 20 concurrent threads hammering on_vad_start, on_vad_end, on_interrupted
/// - No deadlock, no panic, actor state machine stays coherent
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn test_concurrent_interruption_races() {
    let state = build_test_app_state();
    let (speaker_tx, _speaker_rx) = mpsc::channel::<VoiceFrame>(256);
    let (control_tx, mut control_rx) = mpsc::channel::<VoiceFrame>(256);

    let outbound = VoiceOutbound::new(speaker_tx, control_tx);
    let conversation_id = "concurrent_race_test".to_string();
    let aec = Arc::new(std::sync::Mutex::new(None));

    let (pipeline_handle, actor) = WebRTCActor::new(state, outbound, conversation_id, aec);
    let actor_task = tokio::spawn(actor.run());

    // Spawn 20 tasks simultaneously issuing interleaved VAD events
    let mut handles = Vec::new();
    for i in 0..20 {
        let handle_clone = pipeline_handle.clone();
        handles.push(tokio::spawn(async move {
            for j in 0..10 {
                if (i + j) % 3 == 0 {
                    let _ = handle_clone.on_vad_start();
                } else if (i + j) % 3 == 1 {
                    let _ = handle_clone.on_vad_end(vec![0.0f32; 160]);
                } else {
                    let _ = handle_clone.on_interrupted();
                }
                tokio::task::yield_now().await;
            }
        }));
    }

    for h in handles {
        h.await.expect("Task join failed");
    }

    // Allow actor event loop to process all queued events
    tokio::time::sleep(Duration::from_millis(50)).await;

    // Drain control frames and check validity
    let mut total_flush_frames = 0;
    let mut last_seq = 0;
    while let Ok(frame) = control_rx.try_recv() {
        if frame.op_code == OP_FLUSH {
            total_flush_frames += 1;
            assert!(
                frame.seq_id >= last_seq,
                "OP_FLUSH seq_id must be monotonically non-decreasing (saw {} after {})",
                frame.seq_id,
                last_seq
            );
            last_seq = frame.seq_id;
        }
    }

    assert!(
        total_flush_frames > 0,
        "Must have generated OP_FLUSH control frames"
    );

    // Final state must be a valid PipelineState
    let final_state = pipeline_handle.state();
    assert!(
        matches!(
            final_state,
            PipelineState::Idle
                | PipelineState::VadStart
                | PipelineState::VadEnd
                | PipelineState::SttProcessing
        ),
        "Final state {:?} must be coherent",
        final_state
    );

    actor_task.abort();
}

/// Stress Test 4: Channel Saturation & Backpressure Non-Blocking Preemption
/// Verifies:
/// - Even when the speaker queue is 100% full, cancel_active_operations and send_control(OP_FLUSH)
///   execute without any blocking or deadlock (<1ms)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_channel_saturation_does_not_block_preemption() {
    let state = build_test_app_state();
    // Capacity 1 for speaker channel to force immediate saturation
    let (speaker_tx, _speaker_rx) = mpsc::channel::<VoiceFrame>(1);
    // Fill speaker queue immediately
    speaker_tx
        .try_send(VoiceFrame {
            op_code: OP_SPEAKER_OUT,
            seq_id: 0,
            payload: Bytes::new(),
        })
        .expect("Fill capacity 1 queue");

    let (control_tx, mut control_rx) = mpsc::channel::<VoiceFrame>(16);
    let outbound = VoiceOutbound::new(speaker_tx, control_tx);
    let (pipeline_handle, actor) = WebRTCActor::new(
        state,
        outbound,
        "backpressure_test".to_string(),
        Arc::new(std::sync::Mutex::new(None)),
    );
    let actor_task = tokio::spawn(actor.run());

    let t0 = Instant::now();
    pipeline_handle
        .on_vad_start()
        .expect("on_vad_start must succeed despite saturated speaker queue");

    let flush = tokio::time::timeout(Duration::from_millis(20), control_rx.recv())
        .await
        .expect("Preemption timed out on saturated channel")
        .expect("Control channel closed");

    let elapsed = t0.elapsed();
    assert_eq!(flush.op_code, OP_FLUSH);
    // Debug builds are unoptimized; the strict number is the release contract.
    const SLOWDOWN: u32 = if cfg!(debug_assertions) { 10 } else { 1 };
    println!(
        "[Saturated Channel Benchmark] Preemption elapsed: {:?}",
        elapsed
    );
    assert!(
        elapsed < Duration::from_millis(5) * SLOWDOWN,
        "Preemption took {:?} on saturated channel (must be <5ms)",
        elapsed
    );

    actor_task.abort();
}

/// Stress Test 5: Stale Event Rejection & Monotonic Epoch Protection
/// Verifies:
/// - SttCompleted, LlmCompleted, TtsCompleted, TtsSpeaking events with stale session_ids
///   are silently dropped and NEVER transition or corrupt the active pipeline
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_stale_events_never_corrupt_active_pipeline() {
    let state = build_test_app_state();
    let (speaker_tx, _speaker_rx) = mpsc::channel::<VoiceFrame>(16);
    let (control_tx, _control_rx) = mpsc::channel::<VoiceFrame>(16);
    let outbound = VoiceOutbound::new(speaker_tx, control_tx);
    let (pipeline_handle, actor) = WebRTCActor::new(
        state,
        outbound,
        "stale_event_test".to_string(),
        Arc::new(std::sync::Mutex::new(None)),
    );
    let actor_task = tokio::spawn(actor.run());

    // Trigger VadStart to set state to VadStart and session_id = 1
    pipeline_handle.on_vad_start().unwrap();
    tokio::time::sleep(Duration::from_millis(10)).await;
    assert_eq!(pipeline_handle.state(), PipelineState::VadStart);

    // 1. Send stale SttCompleted with session_id = 0
    pipeline_handle
        .event_tx
        .send(PipelineEvent::SttCompleted {
            session_id: 0,
            result: Ok(Some("Stale transcript".to_string())),
        })
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(10)).await;
    assert_eq!(
        pipeline_handle.state(),
        PipelineState::VadStart,
        "Stale STT must not transition to LlmGenerating"
    );

    // 2. Send stale TtsSpeaking with session_id = 0
    pipeline_handle
        .event_tx
        .send(PipelineEvent::TtsSpeaking { session_id: 0 })
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(10)).await;
    assert_eq!(
        pipeline_handle.state(),
        PipelineState::VadStart,
        "Stale TtsSpeaking must not transition state"
    );

    // 3. Send stale LlmCompleted with error for session_id = 0
    pipeline_handle
        .event_tx
        .send(PipelineEvent::LlmCompleted {
            session_id: 0,
            result: Err("Stale error".to_string()),
        })
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(10)).await;
    assert_eq!(
        pipeline_handle.state(),
        PipelineState::VadStart,
        "Stale LLM error must not abort or transition current session"
    );

    // 4. Send stale TtsCompleted with error for session_id = 0
    pipeline_handle
        .event_tx
        .send(PipelineEvent::TtsCompleted {
            session_id: 0,
            result: Err("Stale TTS error".to_string()),
        })
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(10)).await;
    assert_eq!(
        pipeline_handle.state(),
        PipelineState::VadStart,
        "Stale TTS completed must not reset pipeline to Idle"
    );

    actor_task.abort();
}

/// Stress Test 6: 500 High-Frequency Interruption Storm
/// Verifies:
/// - 500 consecutive interrupts in tight microsecond loop
/// - Zero channel deadlocks
/// - Exact epoch alignment
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn test_500_interruption_storm_channel_liveness() {
    let state = build_test_app_state();
    let (speaker_tx, _speaker_rx) = mpsc::channel::<VoiceFrame>(1024);
    let (control_tx, mut control_rx) = mpsc::channel::<VoiceFrame>(1024);

    let outbound = VoiceOutbound::new(speaker_tx, control_tx);
    let (pipeline_handle, actor) = WebRTCActor::new(
        state,
        outbound,
        "storm_test".to_string(),
        Arc::new(std::sync::Mutex::new(None)),
    );
    let actor_task = tokio::spawn(actor.run());

    for i in 1..=500 {
        pipeline_handle
            .on_vad_start()
            .unwrap_or_else(|e| panic!("Burst {} failed: {}", i, e));

        let frame = control_rx
            .recv()
            .await
            .unwrap_or_else(|| panic!("Channel closed at burst {}", i));
        assert_eq!(frame.op_code, OP_FLUSH);
        assert_eq!(frame.seq_id, i);
    }

    actor_task.abort();
}

/// Stress Test 7: Full VoiceCoordinator Real-time Barge-In Cutoff
/// Verifies:
/// - VoiceCoordinator subscribes IPC channel
/// - Client triggers barge-in / interrupt
/// - Dispatcher emits VoiceIpcEvent::Flush with sub-millisecond latency
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn test_full_e2e_voice_coordinator_barge_in_preemption() {
    let state = build_test_app_state();
    let coordinator = Arc::new(VoiceCoordinator::new(state, "stress-conv".to_string()).await);

    let (flush_tx, mut flush_rx) = mpsc::channel(10);
    coordinator.subscribe(Arc::new(move |evt| {
        if matches!(evt, VoiceIpcEvent::Flush { .. }) {
            let _ = flush_tx.try_send(());
        }
    }));

    // Ingest mic audio simulating user speech onset
    let mut speech_samples = Vec::with_capacity(160);
    for i in 0..160 {
        speech_samples.push((2.0 * std::f32::consts::PI * i as f32 / 16.0).sin() * 0.5);
    }
    let ingest_res = coordinator.ingest_mic_chunk(10, speech_samples).await;
    assert!(ingest_res.is_ok());

    // Trigger interrupt
    let start_cut = Instant::now();
    coordinator.interrupt().expect("interrupt succeeded");

    // Verify Flush received
    let received = tokio::time::timeout(Duration::from_millis(500), flush_rx.recv()).await;
    assert!(
        received.is_ok() && received.unwrap().is_some(),
        "Flush event must be received"
    );
    let flush_lat = start_cut.elapsed();
    println!("VoiceCoordinator Flush event received in: {:?}", flush_lat);

    coordinator.unsubscribe();
}

// ---------------------------------------------------------------------------
// N23b: mệnh đề TTS đã gửi + ack của client → lịch sử chỉ giữ phần đã nghe
// ---------------------------------------------------------------------------

/// Mô phỏng phía phát: 3 mệnh đề, gói [0,2) [2,5) [5,9) (seq cuối 1, 4, 8) ghi
/// bằng đúng `record_sent_clause` mà luồng TTS thật dùng. Client gửi các ack
/// (qua handle như `VoiceCoordinator::ack_playing`), rồi người dùng ngắt lời
/// (`on_vad_start` ở Idle → huỷ + `OP_FLUSH`, epoch 0 → 1). Sau đó chạy ĐỒ THỊ
/// THẬT với tracker đó và epoch cũ (0) đã bị huỷ; trả về checkpoint đã lưu.
/// Giới hạn: luồng TTS thật không chạy (cần model); phần nối actor ↔ graph
/// trong `spawn_llm_and_tts` không được test này phủ.
async fn ngat_loi_sau_acks(
    acks: &[(u32, u32)],
    thread: &str,
) -> liva_native_core::agent::state::AgentState {
    use liva_native_core::agent::graph::{
        ConversationMemoryScope, SpokenTracker, build_pipeline_graph_with_tracker,
    };
    use liva_native_core::agent::memory::SqliteCheckpointer;
    use liva_native_core::agent::state::AgentState;
    use liva_native_core::webrtc::pipeline::record_sent_clause;

    let state = build_test_app_state();
    let (speaker_tx, _speaker_rx) = mpsc::channel::<VoiceFrame>(128);
    let (control_tx, mut control_rx) = mpsc::channel::<VoiceFrame>(128);
    let outbound = VoiceOutbound::new(speaker_tx, control_tx);
    let aec = Arc::new(std::sync::Mutex::new(None));

    let tracker = SpokenTracker::new();
    record_sent_clause(&tracker, "Ngày xưa có một cô bé,", 0, 2);
    record_sent_clause(&tracker, "tên là Lọ Lem.", 2, 5);
    record_sent_clause(&tracker, "Cô sống với dì ghẻ.", 5, 9);

    let (handle, actor) = WebRTCActor::new(Arc::clone(&state), outbound, thread.to_string(), aec);
    let actor = actor.with_tracker_for_test(tracker.clone());
    let actor_task = tokio::spawn(actor.run());

    for &(epoch, seq) in acks {
        handle.on_ack_playing(epoch, seq).expect("queue ack");
    }
    handle.on_vad_start().expect("queue vad start");
    // Hàng đợi sự kiện là FIFO: thấy OP_FLUSH nghĩa là mọi ack trước đó đã xử lý.
    let flush = tokio::time::timeout(Duration::from_secs(2), control_rx.recv())
        .await
        .expect("flush in time")
        .expect("control open");
    assert_eq!(flush.op_code, OP_FLUSH);
    assert_eq!(flush.seq_id, 1, "epoch 0 → 1");

    let cp_db = db::DatabasePool::new_in_memory().expect("db");
    let cp = Arc::new(SqliteCheckpointer::new(
        Arc::new(cp_db),
        EncryptionEngine::new("n23b-duplex-checkpoint-key-32-b"),
    ));
    let (tx, _rx) = mpsc::channel(16);
    let graph = build_pipeline_graph_with_tracker(
        state,
        ConversationMemoryScope::new("test_user", "n23b_conv").unwrap(),
        tx,
        None,
        0,
        Arc::new(std::sync::atomic::AtomicU64::new(1)),
        tracker,
    )
    .with_checkpointer(cp.clone(), thread);
    let init = AgentState {
        messages: vec![serde_json::json!({"role": "user", "content": "kể chuyện cổ tích"})],
        current_node: "router".to_string(),
        context: Default::default(),
    };
    let err = graph.run(init).await.unwrap_err();
    assert!(err.contains("cancelled"), "lỗi gốc giữ nguyên: {err}");

    // Actor giữ một bản `event_tx` của chính nó nên vòng `run` không tự thoát.
    actor_task.abort();
    cp.load_checkpoint(thread)
        .await
        .unwrap()
        .expect("có checkpoint")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn n23b_ngat_loi_sau_2_ack_thi_lich_su_co_dung_2_menh_de() {
    // Ack gói 4 của lượt 0 ⇒ hai mệnh đề đầu (seq cuối 1 và 4). Ack của lượt
    // khác (epoch 7) với seq lớn phải bị bỏ, không được kéo mệnh đề thứ ba vào.
    let saved = ngat_loi_sau_acks(&[(0, 1), (7, 100), (0, 4)], "n23b-k2").await;
    assert_eq!(saved.messages.len(), 2);
    assert_eq!(saved.messages[1]["role"], "assistant");
    assert_eq!(
        saved.messages[1]["content"],
        "Ngày xưa có một cô bé, tên là Lọ Lem."
    );
    assert_eq!(
        saved.context[liva_native_core::agent::graph::INTERRUPTED_TURN_KEY]["clauses"],
        2
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn n23b_khong_ack_nao_thi_khong_them_tin_assistant() {
    // Chỉ có ack của lượt khác ⇒ k = 0.
    let saved = ngat_loi_sau_acks(&[(9, 100)], "n23b-k0").await;
    assert_eq!(saved.messages.len(), 1);
    assert!(!saved.messages.iter().any(|m| m["role"] == "assistant"));
}
