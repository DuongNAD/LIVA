//! N25: quyết định prefill trước từ bản STT tạm — không cần model.

use liva_native_core::llm::engine::{
    AHEAD_MARK_MAX_AGE, AheadMark, PREFILL_AHEAD_MAX_CHUNK_TOKENS, ahead_reuse_gain,
    effective_ahead_ubatch, merge_ahead_mark,
};
use liva_native_core::webrtc::prefill_ahead::{
    AheadDecision, AheadScheduler, SkipReason, compare_partial_final, decide, enabled_from,
    voice_turn_messages,
};
use liva_native_core::webrtc::session::{TurnAudioAction, TurnAudioBuffer};
use liva_native_core::webrtc::vad::VadEvent;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

#[test]
fn mac_dinh_tat_va_chi_bat_khi_dat_bien() {
    assert!(!enabled_from(None));
    assert!(enabled_from(Some("on")));
}

#[test]
fn chi_bat_dau_khi_dang_nghe_va_ban_tam_doi() {
    let p1 = "mở nhạc cho tôi";
    assert_eq!(decide(true, true, false, p1, None), AheadDecision::Start);
    assert_eq!(
        decide(true, true, false, p1, Some(p1)),
        AheadDecision::Skip(SkipReason::Unchanged)
    );
    assert_eq!(
        decide(true, false, false, p1, None),
        AheadDecision::Skip(SkipReason::NotListening)
    );
    assert_eq!(
        decide(false, true, false, p1, None),
        AheadDecision::Skip(SkipReason::Disabled)
    );
}

#[test]
fn nguoi_dung_noi_tiep_huy_lan_cu_roi_lam_lai() {
    let mut s = AheadScheduler::default();
    let first = s.begin("mở nhạc cho tôi");
    // STT tạm mới tới: quyết định Start, begin huỷ cờ cũ.
    assert_eq!(
        decide(
            true,
            true,
            false,
            "mở nhạc cho tôi nghe bài",
            s.last_started()
        ),
        AheadDecision::Start
    );
    let second = s.begin("mở nhạc cho tôi nghe bài");
    assert!(first.load(Ordering::SeqCst));
    assert!(!second.load(Ordering::SeqCst));
    // Bản cuối tới: huỷ nốt.
    s.cancel();
    assert!(second.load(Ordering::SeqCst));
}

#[test]
fn ban_tam_khac_ban_cuoi_chi_phan_chung_duoc_dung() {
    let m = compare_partial_final("bật đèn phòng khách", "bật đèn phòng ngủ");
    assert!(!m.partial_is_prefix);
    assert_eq!(m.shared_chars, "bật đèn phòng ".chars().count());
    // Tin dựng từ bản cuối, không lẫn bản tạm.
    let msgs = voice_turn_messages(None, "bật đèn phòng ngủ");
    assert_eq!(msgs.last().unwrap()["content"], "bật đèn phòng ngủ");
}

#[test]
fn so_token_dung_lai_nho_prefill_truoc() {
    let mark = AheadMark {
        baseline_reused: 100,
        end_len: 180,
        at: Instant::now(),
    };
    // Lượt thật khớp hết phần đã prefill trước.
    assert_eq!(ahead_reuse_gain(mark, 180), 80);
    // Bản cuối lệch sớm: chỉ phần chung.
    assert_eq!(ahead_reuse_gain(mark, 150), 50);
    // Lệch ngay trong phần vốn đã có: không có lợi.
    assert_eq!(ahead_reuse_gain(mark, 90), 0);
    // Không vượt quá chỗ prefill trước kết thúc (bị huỷ giữa chừng).
    assert_eq!(ahead_reuse_gain(mark, 500), 80);
}

#[test]
fn prefill_truoc_nhieu_lan_giu_moc_dau() {
    let t0 = Instant::now();
    let first = merge_ahead_mark(None, 100, 180, t0);
    // Lần 2: phần chung với KV lần 1 để lại là 180 — không được ghi đè mốc đầu.
    let second = merge_ahead_mark(Some(first), 170, 220, t0 + Duration::from_secs(1));
    assert_eq!(second.baseline_reused, 100);
    assert_eq!(second.end_len, 220);
    assert_eq!(ahead_reuse_gain(second, 220), 120);
}

#[test]
fn dau_vet_qua_cu_bat_dau_lai() {
    let t0 = Instant::now();
    let old = merge_ahead_mark(None, 100, 180, t0);
    let later = t0 + AHEAD_MARK_MAX_AGE + Duration::from_secs(1);
    let fresh = merge_ahead_mark(Some(old), 30, 90, later);
    assert_eq!(fresh.baseline_reused, 30);
}

#[test]
fn co_khuc_prefill_truoc_duoc_kep_de_huy_nhanh() {
    assert_eq!(PREFILL_AHEAD_MAX_CHUNK_TOKENS, 64);
    assert_eq!(effective_ahead_ubatch(512, 4096), 64);
    assert_eq!(effective_ahead_ubatch(32, 4096), 32);
    assert_eq!(effective_ahead_ubatch(0, 2048), 64);
    assert_eq!(effective_ahead_ubatch(512, 16), 16);
}

#[test]
fn nguoi_dung_noi_tiep_phat_speech_resumed_va_mo_lai_speculative_prefill() {
    let mut buffer = TurnAudioBuffer::new(320);

    // 1. Bắt đầu nói (>= MIN_TURN_SAMPLES = 1600)
    let started = buffer.ingest(&vec![0.5; 1600], &[VadEvent::SpeechStart]);
    assert_eq!(started, vec![TurnAudioAction::Started]);

    // 2. Khoảng lặng 4 khung (128ms) → bắn SpeculativePrefill
    let spec1 = buffer.ingest(
        &vec![0.0; 160],
        &[VadEvent::SpeculativeProbe {
            consecutive_silence_frames: 4,
        }],
    );
    assert!(matches!(
        spec1.as_slice(),
        [TurnAudioAction::SpeculativePrefill {
            silence_frames: 4,
            ..
        }]
    ));

    // 3. Người dùng nói tiếp trong cùng lượt → phát SpeechResumed để huỷ prefill cũ
    let resumed = buffer.ingest(&vec![0.6; 800], &[VadEvent::SpeechResumed]);
    assert_eq!(resumed, vec![TurnAudioAction::SpeechResumed]);

    // 4. Nói tiếp thêm lần nữa không phát SpeechResumed trùng lặp
    let dup = buffer.ingest(&vec![0.6; 800], &[VadEvent::SpeechResumed]);
    assert!(dup.is_empty());

    // 5. Khoảng lặng mới 4 khung → cho phép bắn lại SpeculativePrefill với đoạn dài hơn
    let spec2 = buffer.ingest(
        &vec![0.0; 160],
        &[VadEvent::SpeculativeProbe {
            consecutive_silence_frames: 4,
        }],
    );
    assert!(matches!(
        spec2.as_slice(),
        [TurnAudioAction::SpeculativePrefill {
            silence_frames: 4,
            audio,
        }] if audio.len() > 2500
    ));
}

#[test]
fn noi_tiep_trong_luc_giu_luot_cung_phat_speech_resumed_huy_prefill() {
    let mut buffer = TurnAudioBuffer::new(320);
    buffer.set_turn_extension(true, 1000);

    let _ = buffer.ingest(&vec![0.5; 1600], &[VadEvent::SpeechStart]);
    let spec = buffer.ingest(
        &vec![0.0; 160],
        &[VadEvent::SpeculativeProbe {
            consecutive_silence_frames: 4,
        }],
    );
    assert_eq!(spec.len(), 1);

    // Smart Turn báo "chưa xong" → SpeechEnd giữ lượt thay vì kết thúc
    buffer.note_turn_incomplete(true);
    let hold = buffer.ingest(&vec![0.0; 160], &[VadEvent::SpeechEnd]);
    assert!(hold.is_empty());
    assert!(buffer.is_holding());

    // Người dùng nói tiếp trong lúc giữ lượt → huỷ prefill cũ bằng SpeechResumed
    // (không phát Started mới)
    let resumed = buffer.ingest(&vec![0.7; 800], &[VadEvent::SpeechStart]);
    assert_eq!(resumed, vec![TurnAudioAction::SpeechResumed]);
    assert!(!buffer.is_holding());
}

/// Kiểm tra bằng model thật (C49 / N25) trên 4 điều kiện nghiệm thu:
/// (1) Số token phải prefill sau `stt_done` giảm trên cùng bộ câu;
/// (2) Bản STT tạm khác bản cuối → câu trả lời vẫn đúng, chỉ dùng lại tiền tố chung;
/// (3) Người dùng nói tiếp → prefill trước dừng trong khoảng một khúc (<= 64 token);
/// (4) p50 `stt_done -> first_token` giảm (đo cả CUDA lẫn CPU trên cùng commit).
///
/// Chạy tay trên WIN1:
/// - CUDA: `LIVA_N25_MODEL_PATH=<gguf> LIVA_N25_GPU_LAYERS=99 cargo test -j 2 --release --features cuda -p liva-native-core --test harness speculative_prefill_tests::n25_real_model_measurement_and_invariants -- --ignored --nocapture`
/// - CPU : `LIVA_N25_MODEL_PATH=<gguf> LIVA_N25_GPU_LAYERS=0  cargo test -j 2 --release -p liva-native-core --test harness speculative_prefill_tests::n25_real_model_measurement_and_invariants -- --ignored --nocapture`
#[test]
#[ignore = "cần file model GGUF thật (đặt LIVA_N25_MODEL_PATH) để đo N25 trên WIN1"]
fn n25_real_model_measurement_and_invariants() {
    use liva_native_core::llm::chat_messages_from_state;
    use liva_native_core::llm::engine::LlamaRouterManager;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;

    let model_path = PathBuf::from(
        std::env::var("LIVA_N25_MODEL_PATH")
            .expect("Set LIVA_N25_MODEL_PATH to gemma-4-E4B-it-qat-Q4_K_M.gguf"),
    );
    assert!(
        model_path.exists(),
        "Model not found: {}",
        model_path.display()
    );
    let gpu_layers: u32 = std::env::var("LIVA_N25_GPU_LAYERS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let cancel_delay_ms: u64 = std::env::var("LIVA_N25_CANCEL_DELAY_MS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(if gpu_layers > 0 { 10 } else { 200 });

    let mut mgr = LlamaRouterManager::new(4096, gpu_layers).expect("LlamaRouterManager::new");
    mgr.swap_model_blocking(&model_path, Some(4096), Some(gpu_layers), Some(false))
        .expect("load real GGUF model");

    // Warm up persona KV cache so baseline matches steady-state voice turns.
    let warm_msgs = chat_messages_from_state(&voice_turn_messages(None, "Xin chào."));
    let mut warm_toks = 0usize;
    let _ = mgr
        .generate_budgeted_completion(&warm_msgs, 0.0, 0.9, |_| {
            warm_toks += 1;
            warm_toks < 8
        })
        .expect("warmup turn");

    // -------------------------------------------------------------------------
    // PART A (Criteria #1 & #4): 12 Vietnamese voice turns — OFF vs ON
    // Each turn has a shared multi-turn context + a realistic partial STT (~80%
    // of utterance) followed by the completed final STT.
    // -------------------------------------------------------------------------
    let turns: &[(&str, &str)] = &[
        (
            "Hôm nay thời tiết ở Hà Nội có mưa không và tôi có nên mang theo áo mưa",
            "Hôm nay thời tiết ở Hà Nội có mưa không và tôi có nên mang theo áo mưa khi đi làm buổi chiều không?",
        ),
        (
            "Hãy giúp tôi tóm tắt ngắn gọn ba lợi ích chính của việc uống đủ nước lọc",
            "Hãy giúp tôi tóm tắt ngắn gọn ba lợi ích chính của việc uống đủ nước lọc mỗi buổi sáng sau khi thức dậy.",
        ),
        (
            "Tôi đang chuẩn bị nấu một nồi phở bò cho bốn người ăn vào cuối tuần này",
            "Tôi đang chuẩn bị nấu một nồi phở bò cho bốn người ăn vào cuối tuần này, cần những gia vị chính nào?",
        ),
        (
            "Giải thích ngắn gọn giúp tôi sự khác nhau cơ bản giữa bộ nhớ RAM và ổ cứng",
            "Giải thích ngắn gọn giúp tôi sự khác nhau cơ bản giữa bộ nhớ RAM và ổ cứng SSD trong máy tính cá nhân.",
        ),
        (
            "Cuối tuần này tôi định đi du lịch ngắn ngày ở Ninh Bình cùng gia đình nhỏ",
            "Cuối tuần này tôi định đi du lịch ngắn ngày ở Ninh Bình cùng gia đình nhỏ, nên đi điểm nào trước?",
        ),
        (
            "Nhắc tôi một mẹo nhỏ để giữ tập trung tốt hơn khi làm việc trên máy tính",
            "Nhắc tôi một mẹo nhỏ để giữ tập trung tốt hơn khi làm việc trên máy tính vào buổi chiều hay buồn ngủ.",
        ),
        (
            "Nếu điện thoại của tôi bị tụt pin rất nhanh dù ít sử dụng thì nguyên nhân",
            "Nếu điện thoại của tôi bị tụt pin rất nhanh dù ít sử dụng thì nguyên nhân thường gặp nhất là gì?",
        ),
        (
            "Khi học một ngôn ngữ lập trình mới như Rust thì người mới bắt đầu nên chú ý",
            "Khi học một ngôn ngữ lập trình mới như Rust thì người mới bắt đầu nên chú ý nhất vào khái niệm nào?",
        ),
        (
            "Mùa đông miền Bắc trời hanh khô dễ đau họng thì buổi tối trước khi đi ngủ",
            "Mùa đông miền Bắc trời hanh khô dễ đau họng thì buổi tối trước khi đi ngủ nên uống nước gì cho dễ chịu?",
        ),
        (
            "Tôi muốn đặt đồng hồ báo thức lúc sáu giờ sáng và tập thể dục mười lăm phút",
            "Tôi muốn đặt đồng hồ báo thức lúc sáu giờ sáng và tập thể dục mười lăm phút, bài khởi động nào hợp lý?",
        ),
        (
            "Trong một buổi họp nhóm trực tuyến có nhiều người nói cùng lúc thì cách ghi chú",
            "Trong một buổi họp nhóm trực tuyến có nhiều người nói cùng lúc thì cách ghi chú nào gọn và dễ theo dõi nhất?",
        ),
        (
            "Hãy kể ngắn gọn một lý do vì sao bầu trời vào buổi trưa nắng lại có màu xanh",
            "Hãy kể ngắn gọn một lý do vì sao bầu trời vào buổi trưa nắng lại có màu xanh dương mà không phải màu tím.",
        ),
    ];

    // Add 2 turns of realistic prior conversation history so each voice turn carries
    // ~140 tokens of conversation history + user utterance (realistic voice session).
    let base_history = vec![
        serde_json::json!({"role": "system", "content": liva_native_core::llm::persona::PERSONA_LIVA}),
        serde_json::json!({"role": "user", "content": "Hôm nay lịch làm việc của tôi có hai buổi họp kỹ thuật vào buổi sáng và một buổi kiểm thử phần cứng cốc Lyra vào buổi chiều."}),
        serde_json::json!({"role": "assistant", "content": "Tôi đã ghi nhớ lịch hôm nay của bạn gồm hai buổi họp kỹ thuật buổi sáng và buổi kiểm thử cốc Lyra buổi chiều."}),
        serde_json::json!({"role": "user", "content": "Nếu tôi hỏi câu ngắn trong lúc bận tay, bạn nhớ trả lời gọn một đến hai câu tiếng Việt tự nhiên thôi nhé."}),
        serde_json::json!({"role": "assistant", "content": "Vâng, tôi sẽ luôn trả lời ngắn gọn một đến hai câu bằng tiếng Việt tự nhiên."}),
    ];

    fn percentile(sorted: &[f64], p: f64) -> f64 {
        let idx = ((sorted.len() as f64 - 1.0) * p).round() as usize;
        sorted[idx.min(sorted.len() - 1)]
    }

    let mut off_prefill_tokens = Vec::new();
    let mut off_ft_ms = Vec::new();
    let mut off_prefill_ms = Vec::new();

    let mut on_prefill_tokens = Vec::new();
    let mut on_ft_ms = Vec::new();
    let mut on_prefill_ms = Vec::new();
    let mut on_ahead_tokens = Vec::new();

    println!(
        "\n=== N25 BENCHMARK (gpu_layers={}, turns={}) ===",
        gpu_layers,
        turns.len()
    );

    // Run interleaved OFF and ON per turn (resetting KV to persona-only before each
    // trial via a short reset prompt so neither mode inherits the other's turn KV!).
    let reset_msgs = chat_messages_from_state(&voice_turn_messages(None, "Chào Lyra."));
    for (idx, (partial, final_text)) in turns.iter().enumerate() {
        let final_msgs =
            chat_messages_from_state(&voice_turn_messages(Some(base_history.clone()), final_text));
        let partial_msgs =
            chat_messages_from_state(&voice_turn_messages(Some(base_history.clone()), partial));

        // --- OFF trial ---
        let _ = mgr
            .prefill_ahead_budgeted(&reset_msgs, &|| false)
            .expect("reset KV for OFF");
        let t0_off = Instant::now();
        let mut ft_off: Option<f64> = None;
        let mut off_toks = 0usize;
        let out_off = mgr
            .generate_budgeted_completion(&final_msgs, 0.0, 0.9, |_| {
                if ft_off.is_none() {
                    ft_off = Some(t0_off.elapsed().as_secs_f64() * 1000.0);
                }
                off_toks += 1;
                off_toks < 12
            })
            .expect("OFF turn");
        let ft_off_ms = ft_off.unwrap_or_else(|| t0_off.elapsed().as_secs_f64() * 1000.0);
        let tok_off = out_off
            .prompt_tokens
            .saturating_sub(out_off.reused_prefix_tokens);
        off_prefill_tokens.push(tok_off);
        off_ft_ms.push(ft_off_ms);
        off_prefill_ms.push(out_off.prefill_ms.unwrap_or(0) as f64);

        // --- ON trial ---
        let _ = mgr
            .prefill_ahead_budgeted(&reset_msgs, &|| false)
            .expect("reset KV for ON");
        let ahead_rep = mgr
            .prefill_ahead_budgeted(&partial_msgs, &|| false)
            .expect("ON prefill_ahead");
        assert!(
            !ahead_rep.cancelled,
            "uninterrupted prefill_ahead must complete"
        );
        assert!(
            ahead_rep.prefilled_tokens > 0,
            "turn {} prefill_ahead must decode > 0 tokens",
            idx
        );
        on_ahead_tokens.push(ahead_rep.prefilled_tokens);

        let t0_on = Instant::now();
        let mut ft_on: Option<f64> = None;
        let mut on_toks = 0usize;
        let out_on = mgr
            .generate_budgeted_completion(&final_msgs, 0.0, 0.9, |_| {
                if ft_on.is_none() {
                    ft_on = Some(t0_on.elapsed().as_secs_f64() * 1000.0);
                }
                on_toks += 1;
                on_toks < 12
            })
            .expect("ON turn");
        let ft_on_ms = ft_on.unwrap_or_else(|| t0_on.elapsed().as_secs_f64() * 1000.0);
        let tok_on = out_on
            .prompt_tokens
            .saturating_sub(out_on.reused_prefix_tokens);
        on_prefill_tokens.push(tok_on);
        on_ft_ms.push(ft_on_ms);
        on_prefill_ms.push(out_on.prefill_ms.unwrap_or(0) as f64);

        println!(
            "turn {:02}: OFF prefill_tok={:3} prefill_ms={:4} ft_ms={:6.1} | ON ahead_tok={:3} ({}ms, {}/{} chunks) after_stt_tok={:3} prefill_ms={:4} ft_ms={:6.1}",
            idx + 1,
            tok_off,
            out_off.prefill_ms.unwrap_or(0),
            ft_off_ms,
            ahead_rep.prefilled_tokens,
            ahead_rep.elapsed_ms,
            ahead_rep.chunks_completed,
            ahead_rep.chunks_total,
            tok_on,
            out_on.prefill_ms.unwrap_or(0),
            ft_on_ms
        );
        assert!(
            tok_on < tok_off,
            "Criterion #1 failed on turn {}: ON after-STT prefill tokens ({}) must be < OFF ({})",
            idx + 1,
            tok_on,
            tok_off
        );
    }

    let mut off_ft_sorted = off_ft_ms.clone();
    let mut on_ft_sorted = on_ft_ms.clone();
    off_ft_sorted.sort_by(|a, b| a.total_cmp(b));
    on_ft_sorted.sort_by(|a, b| a.total_cmp(b));
    let mut off_pf_sorted = off_prefill_ms.clone();
    let mut on_pf_sorted = on_prefill_ms.clone();
    off_pf_sorted.sort_by(|a, b| a.total_cmp(b));
    on_pf_sorted.sort_by(|a, b| a.total_cmp(b));

    let off_tok_sum: usize = off_prefill_tokens.iter().sum();
    let on_tok_sum: usize = on_prefill_tokens.iter().sum();
    let off_ft_p50 = percentile(&off_ft_sorted, 0.50);
    let on_ft_p50 = percentile(&on_ft_sorted, 0.50);
    let off_ft_p95 = percentile(&off_ft_sorted, 0.95);
    let on_ft_p95 = percentile(&on_ft_sorted, 0.95);
    println!(
        "SUMMARY (gpu_layers={}): total_after_stt_tokens OFF={} -> ON={} (saved {} = {:.1}%) | prefill_ms p50 {:.1} -> {:.1} | stt_done->first_token p50 {:.1}ms -> {:.1}ms (p95 {:.1}ms -> {:.1}ms)",
        gpu_layers,
        off_tok_sum,
        on_tok_sum,
        off_tok_sum.saturating_sub(on_tok_sum),
        100.0 * (off_tok_sum.saturating_sub(on_tok_sum) as f64) / (off_tok_sum as f64),
        percentile(&off_pf_sorted, 0.50),
        percentile(&on_pf_sorted, 0.50),
        off_ft_p50,
        on_ft_p50,
        off_ft_p95,
        on_ft_p95
    );
    assert!(
        on_ft_p50 < off_ft_p50,
        "Criterion #4 failed: ON p50 stt_done->first_token ({:.1}ms) must be < OFF ({:.1}ms)",
        on_ft_p50,
        off_ft_p50
    );

    // -------------------------------------------------------------------------
    // PART B (Criterion #2): Divergent partial STT vs final STT — 5 pairs
    // -------------------------------------------------------------------------
    let divergent_pairs: &[(&str, &str, &[&str], &[&str])] = &[
        (
            "Thủ đô của nước Pháp là thành phố nào",
            "Thủ đô của nước Nhật Bản là thành phố nào? Trả lời ngắn gọn đúng tên thành phố.",
            &["tokyo", "tô-ky-ô"],
            &["paris"],
        ),
        (
            "Kết quả của phép tính hai cộng hai bằng",
            "Kết quả của phép tính năm cộng bảy bằng bao nhiêu? Trả lời bằng chữ số.",
            &["12"],
            &["bằng 4"],
        ),
        (
            "Hãy nhắc lại yêu cầu bật đèn phòng khách",
            "Hãy nhắc lại yêu cầu tắt điều hòa phòng ngủ giúp tôi.",
            &["điều hòa", "điều hoà", "phòng ngủ"],
            &["phòng khách"],
        ),
        (
            "Hành tinh lớn nhất trong hệ Mặt Trời là Sao",
            "Hành tinh nằm gần Mặt Trời nhất là sao nào? Trả lời ngắn gọn.",
            &["thủy", "thuỷ", "mercury"],
            &["sao mộc", "jupiter"],
        ),
        (
            "Con sông dài nhất ở miền Nam Việt Nam là sông",
            "Thành phố lớn nhất ở miền Bắc Việt Nam là thủ đô nào? Trả lời ngắn gọn.",
            &["hà nội", "ha noi"],
            &["mê kông", "sài gòn"],
        ),
    ];

    println!("\n=== PART B: DIVERGENT PARTIAL VS FINAL (5 PAIRS) ===");
    for (idx, (partial, final_text, must_contain_any, must_not_contain)) in
        divergent_pairs.iter().enumerate()
    {
        let _ = mgr
            .prefill_ahead_budgeted(&reset_msgs, &|| false)
            .expect("reset KV");
        let p_msgs =
            chat_messages_from_state(&voice_turn_messages(Some(base_history.clone()), partial));
        let f_msgs =
            chat_messages_from_state(&voice_turn_messages(Some(base_history.clone()), final_text));

        let rep = mgr
            .prefill_ahead_budgeted(&p_msgs, &|| false)
            .expect("divergent prefill_ahead");
        let mut div_toks = 0usize;
        let out = mgr
            .generate_budgeted_completion(&f_msgs, 0.0, 0.9, |_| {
                div_toks += 1;
                div_toks < 48
            })
            .expect("divergent final");
        let low = out.text.to_lowercase();
        let has_expected = must_contain_any.iter().any(|kw| low.contains(kw));
        let has_forbidden = must_not_contain.iter().any(|kw| low.contains(kw));
        println!(
            "div {:02}: partial_tokens={} reused_prefix={} after_stt_tok={} | reply={:?}",
            idx + 1,
            rep.prompt_tokens,
            out.reused_prefix_tokens,
            out.prompt_tokens.saturating_sub(out.reused_prefix_tokens),
            out.text.trim()
        );
        assert!(
            out.reused_prefix_tokens < rep.prompt_tokens,
            "divergent pair {}: divergent tail must be truncated (reused {} < partial {})",
            idx + 1,
            out.reused_prefix_tokens,
            rep.prompt_tokens
        );
        assert!(
            has_expected && !has_forbidden,
            "Criterion #2 failed on pair {}: reply={:?}, expected any {:?}, forbidden {:?}",
            idx + 1,
            out.text,
            must_contain_any,
            must_not_contain
        );
    }

    // -------------------------------------------------------------------------
    // PART C (Criterion #3): Mid-prefill cancellation within 1 chunk (<= 64 tok)
    // -------------------------------------------------------------------------
    println!("\n=== PART C: MID-PREFILL CANCELLATION (CHUNK CAP = 64) ===");
    let _ = mgr
        .prefill_ahead_budgeted(&reset_msgs, &|| false)
        .expect("reset KV for cancel test");

    // Build a long fresh prompt tail (~700-900 tokens -> ~12-14 chunks of 64 tokens).
    let long_partial = "Tôi đang mô tả chi tiết kế hoạch kiểm thử hệ thống trợ lý giọng nói trên máy Windows và cốc thông minh Raspberry Pi gồm các bước thu âm micro khử vọng phần cứng phát hiện giọng nói nhận dạng tiếng Việt tổng hợp giọng nói độ trễ thấp và đồng bộ khẩu hình khuôn mặt trên màn hình tròn độ phân giải cao. ".repeat(12);
    let long_msgs = chat_messages_from_state(&voice_turn_messages(
        Some(base_history.clone()),
        &long_partial,
    ));

    let cancel_flag = Arc::new(AtomicBool::new(false));
    let cancel_at_holder = Arc::new(std::sync::Mutex::new(None::<Instant>));
    let flag_bg = Arc::clone(&cancel_flag);
    let at_bg = Arc::clone(&cancel_at_holder);
    let stopper = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(cancel_delay_ms));
        *at_bg.lock().unwrap() = Some(Instant::now());
        flag_bg.store(true, Ordering::SeqCst);
    });

    let cancel_rep = mgr
        .prefill_ahead_budgeted(&long_msgs, &|| cancel_flag.load(Ordering::SeqCst))
        .expect("cancelled prefill_ahead returns Ok(report)");
    let finished_at = Instant::now();
    stopper.join().expect("stopper thread");
    let cancel_to_stop_ms = cancel_at_holder
        .lock()
        .unwrap()
        .map(|t| finished_at.saturating_duration_since(t).as_secs_f64() * 1000.0)
        .unwrap_or(0.0);

    println!(
        "CANCEL_RESULT: cancelled={} chunks={}/{} chunk_cap={} prefilled_tok={} elapsed_ms={} cancel_to_stop_ms={:.2}",
        cancel_rep.cancelled,
        cancel_rep.chunks_completed,
        cancel_rep.chunks_total,
        cancel_rep.chunk_cap,
        cancel_rep.prefilled_tokens,
        cancel_rep.elapsed_ms,
        cancel_to_stop_ms
    );
    assert!(
        cancel_rep.chunks_total >= 4,
        "long partial must span >= 4 chunks (got {})",
        cancel_rep.chunks_total
    );
    assert!(
        cancel_rep.cancelled && cancel_rep.chunks_completed < cancel_rep.chunks_total,
        "Criterion #3 failed: expected mid-tail cancellation (cancelled={}, {}/{})",
        cancel_rep.cancelled,
        cancel_rep.chunks_completed,
        cancel_rep.chunks_total
    );

    // Follow-up real turn after cancelled prefill must succeed cleanly and reuse
    // all chunks already decoded before cancellation!
    let follow_final = format!("{} Tóm tắt giúp tôi trong một câu ngắn.", long_partial);
    let follow_msgs =
        chat_messages_from_state(&voice_turn_messages(Some(base_history), &follow_final));
    let mut follow_toks = 0usize;
    let follow_out = mgr
        .generate_budgeted_completion(&follow_msgs, 0.0, 0.9, |_| {
            follow_toks += 1;
            follow_toks < 32
        })
        .expect("follow-up after cancelled prefill");
    println!(
        "POST_CANCEL_FOLLOWUP: reused_prefix={} prompt_tokens={} reply={:?}",
        follow_out.reused_prefix_tokens,
        follow_out.prompt_tokens,
        follow_out.text.trim()
    );
    assert!(
        !follow_out.text.trim().is_empty(),
        "post-cancel follow-up reply must be non-empty"
    );
}
