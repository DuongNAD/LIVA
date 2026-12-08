//! Runtime opt-in suite for the vision path (mtmd) per implementation_plan.md.
//!
//! Opt-in by design: `LIVA_TEST_MODEL_PATH` (VL GGUF) and `LIVA_TEST_MMPROJ_PATH`
//! must point at a matching local model/projector pair. An explicit `--ignored`
//! run with missing fixtures FAILS with a configuration message — never a
//! silent pass. On Windows the engine intentionally blocks mtmd in debug
//! builds (CRT assert in the mmproj loader), so acceptance runs use `--release`.

use liva_native_core::llm::engine::{LlamaRouterManager, VisionImage};

const N_CTX: usize = 4096;

fn max_prompt_tokens() -> usize {
    N_CTX - liva_native_core::llm::engine::RESERVE_FOR_COMPLETION - 1
}

fn require_fixture(var: &str) -> std::path::PathBuf {
    let Some(path) = std::env::var_os(var) else {
        panic!(
            "{var} is not set. Point it at the local VL GGUF/mmproj fixture; \
             an explicit --ignored run must fail loudly instead of faking a pass."
        )
    };
    let path = std::path::PathBuf::from(path);
    assert!(
        path.is_file(),
        "{var} does not point at a file: {}",
        path.display()
    );
    path
}

/// Fixture pixels only — a solid-color block, no screen content, no personal data.
fn solid_rgb(width: u32, height: u32, r: u8, g: u8, b: u8) -> Vec<u8> {
    let mut data = Vec::with_capacity((width * height * 3) as usize);
    for _ in 0..(width * height) {
        data.extend_from_slice(&[r, g, b]);
    }
    data
}

#[tokio::test]
#[ignore = "requires LIVA_TEST_MODEL_PATH + LIVA_TEST_MMPROJ_PATH (VL model + projector); run with --ignored"]
async fn runtime_vision_budget_rejects_oversized_and_recovers() {
    if cfg!(all(windows, debug_assertions)) {
        panic!(
            "Vision runtime acceptance requires a release build on Windows: the \
             engine blocks debug mtmd on purpose (CRT assert in the mmproj loader). \
             Re-run with: cargo test --release --test vision_budget_runtime -- --ignored"
        );
    }
    let model_path = require_fixture("LIVA_TEST_MODEL_PATH");
    let mmproj_path = require_fixture("LIVA_TEST_MMPROJ_PATH");

    let mut manager = LlamaRouterManager::new(N_CTX, 0).expect("manager");
    manager
        .swap_model(&model_path, Some(N_CTX), Some(0), Some(false))
        .await
        .expect("full VL model load");
    manager.mmproj_path = Some(mmproj_path);

    // 1) Persona + image marker + current question are all mandatory: an
    //    oversized question must be rejected by the real mtmd measurement
    //    (chunks.total_tokens()), never by a text-only estimate, and must
    //    not emit a single token.
    let rgb = solid_rgb(2, 2, 200, 40, 40);
    let emissions = std::sync::atomic::AtomicUsize::new(0);
    let budget_error = manager
        .answer_with_image(
            &format!("mô tả {}trong ảnh này", "chi tiết ".repeat(6_000)),
            VisionImage::Rgb {
                width: 2,
                height: 2,
                data: &rgb,
            },
            0.7,
            0.9,
            |_| {
                emissions.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                true
            },
        )
        .expect_err("oversized mandatory vision prompt must be rejected");
    assert!(
        budget_error.contains("Required prompt content exceeds budget"),
        "unexpected error: {budget_error}"
    );
    assert_eq!(
        emissions.load(std::sync::atomic::Ordering::SeqCst),
        0,
        "a budget-rejected vision request must not emit any token"
    );

    // 2) Corrupted encoded bytes hit the real stb_image decoder through the
    //    FFI binding and must come back as a clean error, not an abort.
    let decode_error = manager
        .answer_with_image(
            "Ảnh này là gì?",
            VisionImage::Encoded(b"this is not a png at all"),
            0.7,
            0.9,
            |_| true,
        )
        .expect_err("corrupted image bytes must be rejected by the decoder");
    assert!(!decode_error.is_empty());

    // 3) A valid request right after both failures still runs end to end and
    //    reports the measured multimodal total inside the strict budget.
    let recovered = manager
        .answer_with_image(
            "Màu chủ đạo của ảnh này là gì? Trả lời một từ.",
            VisionImage::Rgb {
                width: 2,
                height: 2,
                data: &rgb,
            },
            0.7,
            0.9,
            |_| true,
        )
        .expect("valid vision request after errors must succeed");
    assert!(
        recovered.prompt_tokens > 0,
        "mtmd total_tokens must be measured"
    );
    assert!(
        recovered.prompt_tokens <= max_prompt_tokens(),
        "prompt_tokens {} exceeds the strict budget {}",
        recovered.prompt_tokens,
        max_prompt_tokens()
    );
    assert!(!recovered.text.trim().is_empty());
}

/// Đọc VRAM đang dùng toàn GPU và của riêng tiến trình hiện tại (MiB) qua `nvidia-smi`.
fn read_nvidia_vram_mib() -> (Option<u64>, Option<u64>) {
    let total_used = std::process::Command::new("nvidia-smi")
        .args(["--query-gpu=memory.used", "--format=csv,noheader,nounits"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .next()
                .and_then(|l| l.trim().parse::<u64>().ok())
        });

    let my_pid = std::process::id();
    let proc_used = std::process::Command::new("nvidia-smi")
        .args([
            "--query-compute-apps=pid,used_gpu_memory",
            "--format=csv,noheader,nounits",
        ])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| {
            String::from_utf8_lossy(&o.stdout).lines().find_map(|line| {
                let mut parts = line.split(',');
                let pid: u32 = parts.next()?.trim().parse().ok()?;
                if pid != my_pid {
                    return None;
                }
                parts.next()?.trim().parse::<u64>().ok()
            })
        });

    (total_used, proc_used)
}

/// K87 (N74) — Kiểm thử vòng đời thật trên GPU:
/// gỡ projector `mmproj` khỏi RAM/VRAM khi `VisualGovernor::should_unload_vlm()` trả `true`,
/// sau đó lượt `vision:ask` kế tiếp tự nạp lại sạch và trả lời đúng (lặp n = 3 chu kỳ),
/// in bảng số đo VRAM (`nvidia-smi`) trước/sau và thời gian nạp lại.
#[tokio::test]
#[ignore = "requires LIVA_TEST_MODEL_PATH + LIVA_TEST_MMPROJ_PATH + release CUDA build; run with --ignored --nocapture"]
async fn k87_vlm_unload_reload_vram_lifecycle() {
    use liva_native_core::governor::VisualGovernor;
    use liva_native_core::llm::{LlmService, VlmUnloadOutcome};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    if cfg!(all(windows, debug_assertions)) {
        panic!(
            "K87 runtime acceptance requires a release build on Windows: \
             cargo test --release --features cuda --test vision_budget_runtime k87_vlm_unload_reload_vram_lifecycle -- --ignored --nocapture"
        );
    }

    let model_path = require_fixture("LIVA_TEST_MODEL_PATH");
    let mmproj_path = require_fixture("LIVA_TEST_MMPROJ_PATH");
    let n_gpu_layers: u32 = std::env::var("LIVA_TEST_GPU_LAYERS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(99);
    let cycles: usize = std::env::var("LIVA_K87_CYCLES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(3)
        .max(3);

    let mut manager = LlamaRouterManager::new(N_CTX, n_gpu_layers).expect("manager");
    manager
        .swap_model(&model_path, Some(N_CTX), Some(n_gpu_layers), Some(false))
        .await
        .expect("full VL model load");
    manager.set_mmproj_path(Some(mmproj_path.clone()));

    let router = Arc::new(tokio::sync::Mutex::new(manager));
    let (tx, rx) = tokio::sync::mpsc::channel(4);
    let handle = liva_llm::LlmActorHandle::new(tx);
    drop(rx);
    let llm = LlmService::new(handle, Arc::clone(&router));
    let gov = VisualGovernor::new(Duration::from_millis(120));

    // Đo mốc nền khi chỉ có LLM (mmproj chưa nạp)
    tokio::time::sleep(Duration::from_millis(300)).await;
    let (base_gpu_mib, base_proc_mib) = read_nvidia_vram_mib();
    assert_eq!(llm.is_vlm_projector_loaded(), Some(false));
    println!(
        "K87_BASELINE: n_gpu_layers={n_gpu_layers} gpu_used_mib={base_gpu_mib:?} proc_used_mib={base_proc_mib:?}"
    );

    let rgb = solid_rgb(64, 64, 220, 30, 30);

    for cycle in 1..=cycles {
        // 1. Lượt hỏi lạnh (mmproj đang None -> phải tự nạp lại sạch)
        gov.acquire_visual_slot();
        assert!(!gov.should_unload_vlm());
        let t_cold = Instant::now();
        let cold_answer = {
            let mut mgr = router.lock().await;
            assert!(
                mgr.engine.as_ref().is_some_and(|e| e.mtmd.is_none()),
                "chu kỳ {cycle}: trước lượt hỏi lạnh mmproj phải đang None"
            );
            mgr.answer_with_image(
                "Ảnh này có màu chủ đạo là màu gì? Trả lời ngắn gọn một từ tiếng Anh hoặc tiếng Việt.",
                VisionImage::Rgb {
                    width: 64,
                    height: 64,
                    data: &rgb,
                },
                0.0,
                0.9,
                |_| true,
            )
            .expect("vision ask cold reload must succeed")
        };
        let cold_ms = t_cold.elapsed().as_millis();
        assert!(
            !cold_answer.text.trim().is_empty(),
            "chu kỳ {cycle}: câu trả lời sau nạp lại rỗng"
        );
        assert_eq!(llm.is_vlm_projector_loaded(), Some(true));

        // 2. Lượt hỏi ấm (mmproj đã sẵn) để tách riêng thời gian nạp lại khỏi suy luận
        let t_warm = Instant::now();
        let warm_answer = {
            let mut mgr = router.lock().await;
            assert!(mgr.engine.as_ref().is_some_and(|e| e.mtmd.is_some()));
            mgr.answer_with_image(
                "Ảnh này có màu chủ đạo là màu gì? Trả lời ngắn gọn một từ tiếng Anh hoặc tiếng Việt.",
                VisionImage::Rgb {
                    width: 64,
                    height: 64,
                    data: &rgb,
                },
                0.0,
                0.9,
                |_| true,
            )
            .expect("vision ask warm must succeed")
        };
        let warm_ms = t_warm.elapsed().as_millis();
        assert!(!warm_answer.text.trim().is_empty());

        // Đo VRAM trước khi gỡ (mmproj đang nằm trên GPU)
        tokio::time::sleep(Duration::from_millis(250)).await;
        let (before_gpu_mib, before_proc_mib) = read_nvidia_vram_mib();

        // 3. Nhả slot -> trong cửa sổ cooldown không được gỡ
        gov.release_visual_slot();
        assert_eq!(
            llm.unload_vlm_projector_guarded(&gov).await,
            VlmUnloadOutcome::SkippedByGovernor,
            "chu kỳ {cycle}: không được gỡ trong cửa sổ cooldown"
        );
        assert_eq!(llm.is_vlm_projector_loaded(), Some(true));

        // 4. Hết cooldown -> should_unload_vlm() == true -> giải phóng thật mmproj
        tokio::time::sleep(Duration::from_millis(180)).await;
        assert!(gov.should_unload_vlm());
        let t_unload = Instant::now();
        let outcome = llm.unload_vlm_projector_guarded(&gov).await;
        let unload_ms = t_unload.elapsed().as_millis();
        assert_eq!(
            outcome,
            VlmUnloadOutcome::Unloaded,
            "chu kỳ {cycle}: phải giải phóng thật mmproj"
        );
        assert_eq!(llm.is_vlm_projector_loaded(), Some(false));
        {
            let mgr = router.lock().await;
            assert!(
                mgr.mmproj_path.is_some(),
                "chu kỳ {cycle}: mmproj_path phải được giữ nguyên để nạp lại"
            );
            assert!(mgr.engine.as_ref().is_some_and(|e| e.mtmd.is_none()));
        }

        // Đo VRAM sau khi gỡ
        tokio::time::sleep(Duration::from_millis(350)).await;
        let (after_gpu_mib, after_proc_mib) = read_nvidia_vram_mib();
        let reload_overhead_ms = cold_ms.saturating_sub(warm_ms);
        let delta_gpu_mib = match (before_gpu_mib, after_gpu_mib) {
            (Some(b), Some(a)) => Some(b as i64 - a as i64),
            _ => None,
        };
        let delta_proc_mib = match (before_proc_mib, after_proc_mib) {
            (Some(b), Some(a)) => Some(b as i64 - a as i64),
            _ => None,
        };

        println!(
            "K87_CYCLE_{cycle}: cold_ask_ms={cold_ms} warm_ask_ms={warm_ms} reload_overhead_ms={reload_overhead_ms} unload_ms={unload_ms} gpu_before={before_gpu_mib:?}MiB gpu_after={after_gpu_mib:?}MiB delta_gpu={delta_gpu_mib:?}MiB proc_before={before_proc_mib:?}MiB proc_after={after_proc_mib:?}MiB delta_proc={delta_proc_mib:?}MiB answer={:?}",
            cold_answer.text.trim()
        );

        if n_gpu_layers > 0
            && let (Some(b), Some(a)) = (before_proc_mib, after_proc_mib)
        {
            assert!(
                b > a + 100,
                "chu kỳ {cycle}: VRAM tiến trình phải giảm >100 MiB sau khi gỡ mmproj (trước={b} MiB, sau={a} MiB)"
            );
        }
    }

    // Xác minh lượt hỏi cuối cùng sau lần gỡ thứ `cycles` vẫn nạp lại & trả lời sạch
    gov.acquire_visual_slot();
    let t_final = Instant::now();
    let final_answer = {
        let mut mgr = router.lock().await;
        mgr.answer_with_image(
            "Ảnh này có màu chủ đạo là màu gì? Trả lời ngắn gọn một từ.",
            VisionImage::Rgb {
                width: 64,
                height: 64,
                data: &rgb,
            },
            0.0,
            0.9,
            |_| true,
        )
        .expect("final vision ask after last unload must succeed")
    };
    let final_ms = t_final.elapsed().as_millis();
    gov.release_visual_slot();
    assert!(!final_answer.text.trim().is_empty());
    assert_eq!(llm.is_vlm_projector_loaded(), Some(true));
    println!(
        "K87_FINAL_RELOAD: ask_ms={final_ms} answer={:?}",
        final_answer.text.trim()
    );
}
