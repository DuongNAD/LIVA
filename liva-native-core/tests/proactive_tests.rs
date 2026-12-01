//! Vòng lặp chủ động (U29): ngân sách tick, bỏ tick khi governor báo quá tải,
//! đúng một lần cho mỗi sự kiện, tắt mặc định. Không cần model, không gọi mạng.
//! Governor và nguồn làm mới đều là bản giả lập.

use liva_native_core::governor::LoadReading;
use liva_native_core::proactive::{
    BudgetLimit, ProactiveConfig, TickBudget, TickOutcome, event_key, spawn_with, tick_once,
};
use liva_native_core::reports::{PushConfig, PushTarget, ReportLevel, record_with};
use liva_native_core::{AppState, handle_command};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

fn state() -> Arc<AppState> {
    let capturer = Arc::new(liva_native_core::vision::capture::MockScreenCapturer::new(
        64,
        64,
        liva_native_core::vision::capture::PixelFormat::Rgba,
    ));
    Arc::new(AppState {
        db: liva_native_core::db::DatabasePool::new_in_memory().expect("in-memory db"),
        crypto: liva_native_core::crypto::EncryptionEngine::new("00000000000000000000000000000000"),
        stt: tokio::sync::Mutex::new(liva_native_core::stt::SttManager::new("non_existent_dir")),
        tts: tokio::sync::Mutex::new(None),
        tts_player: liva_native_core::tts::audio::TtsAudioPlayer::new(None),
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
            capturer,
            liva_native_core::vision::VisionConfig::default(),
        )),
        active_recall: Arc::new(liva_native_core::active_recall::ActiveRecallManager::new()),
        cua: AppState::mock_cua(),
    })
}

async fn list(s: &Arc<AppState>) -> Vec<Value> {
    let v = handle_command(s.clone(), "reports:list", json!({}), None, None)
        .await
        .expect("reports:list");
    v["reports"].as_array().expect("mảng reports").clone()
}

async fn ghi(s: &Arc<AppState>, kind: &str, level: ReportLevel, title: &str) -> i64 {
    record_with(
        s,
        kind,
        level,
        title,
        "nội dung",
        "test",
        PushConfig::default(),
        PushTarget::default(),
    )
    .await
    .expect("record")
}

fn nhan_nhac(rows: &[Value]) -> Vec<&Value> {
    rows.iter()
        .filter(|r| r["kind"] == "proactive_reminder")
        .collect()
}

fn reading(gpu: Option<u8>) -> LoadReading {
    LoadReading {
        fullscreen: false,
        cpu_percent: None,
        cpu_threshold: 80,
        gpu_percent: gpu,
        gpu_threshold: 80,
        forced: false,
    }
}

const T0: i64 = 1_800_000_000_000;

/// Nguồn làm mới giả: đếm số lần được gọi.
fn refresher(count: Arc<AtomicUsize>) -> impl Fn() -> std::future::Ready<()> {
    move || {
        count.fetch_add(1, Ordering::SeqCst);
        std::future::ready(())
    }
}

#[test]
fn mac_dinh_tat_va_khong_spawn() {
    let cfg = ProactiveConfig::from_values(None, None, None, None);
    assert!(!cfg.enabled);
    assert!(!ProactiveConfig::default().enabled);
}

#[tokio::test]
async fn tat_thi_khong_co_task_nen() {
    let s = state();
    assert!(spawn_with(s, ProactiveConfig::default()).is_none());
}

#[tokio::test]
async fn bat_thi_chay_nen_va_dung_sach_khi_abort() {
    let s = state();
    let cfg = ProactiveConfig::from_values(Some("1"), Some("3600"), None, None);
    let handle = spawn_with(s, cfg).expect("bật thì có task");
    assert!(
        !handle.is_finished(),
        "spawn không chặn và task đang chờ tick đầu"
    );
    handle.abort();
    let err = handle.await.expect_err("task bị abort");
    assert!(err.is_cancelled());
}

#[tokio::test]
async fn mo_loi_dung_mot_lan_cho_moi_su_kien() {
    let s = state();
    let urgent = ghi(
        &s,
        "learning_deadline",
        ReportLevel::Urgent,
        "Có 2 hạn chót gấp",
    )
    .await;
    ghi(
        &s,
        "learning_daily",
        ReportLevel::Info,
        "Hôm nay có 3 thẻ cần ôn",
    )
    .await;

    let mut budget = TickBudget::new(100, 100);
    let calls = Arc::new(AtomicUsize::new(0));
    let rf = refresher(calls.clone());
    let gate = || reading(Some(10));
    let target = PushTarget::default();

    // Không ai gõ gì: chỉ gọi tick.
    let out = tick_once(
        &s,
        &mut budget,
        T0,
        &gate,
        &rf,
        PushConfig::default(),
        &target,
    )
    .await;
    assert_eq!(
        out,
        TickOutcome::Ran {
            reminded: 1,
            errors: 0
        }
    );

    let rows = list(&s).await;
    let nhac = nhan_nhac(&rows);
    assert_eq!(nhac.len(), 1);
    assert_eq!(nhac[0]["level"], "important");
    assert_eq!(nhac[0]["source"], event_key(urgent));
    assert!(
        nhac[0]["title"]
            .as_str()
            .unwrap()
            .contains("Có 2 hạn chót gấp")
    );

    // Chạy thêm nhiều tick: sự kiện cũ không được nhắc lại.
    for i in 1..=5 {
        let out = tick_once(
            &s,
            &mut budget,
            T0 + i * 1000,
            &gate,
            &rf,
            PushConfig::default(),
            &target,
        )
        .await;
        assert_eq!(
            out,
            TickOutcome::Ran {
                reminded: 0,
                errors: 0
            }
        );
    }
    assert_eq!(nhan_nhac(&list(&s).await).len(), 1);
    assert_eq!(
        calls.load(Ordering::SeqCst),
        6,
        "mỗi tick làm mới nguồn một lần"
    );

    // Sự kiện MỚI thì nhắc đúng một lần nữa. Lời nhắc (important) không tự sinh sự kiện.
    let urgent2 = ghi(
        &s,
        "learning_deadline",
        ReportLevel::Urgent,
        "Có 1 hạn chót gấp",
    )
    .await;
    for i in 10..13 {
        tick_once(
            &s,
            &mut budget,
            T0 + i * 1000,
            &gate,
            &rf,
            PushConfig::default(),
            &target,
        )
        .await;
    }
    let rows = list(&s).await;
    let nhac = nhan_nhac(&rows);
    assert_eq!(nhac.len(), 2);
    assert!(nhac.iter().any(|r| r["source"] == event_key(urgent2)));
}

#[tokio::test]
async fn urgent_cu_van_duoc_nhac_khi_co_hon_50_tin_moi_hon() {
    let s = state();
    let cu = ghi(&s, "learning_deadline", ReportLevel::Urgent, "Hạn chót cũ").await;
    for i in 0..60 {
        ghi(&s, "noise", ReportLevel::Info, &format!("tin {i}")).await;
    }
    let mut budget = TickBudget::new(10, 10);
    let rf = refresher(Arc::new(AtomicUsize::new(0)));
    let out = tick_once(
        &s,
        &mut budget,
        T0,
        &|| reading(None),
        &rf,
        PushConfig::default(),
        &PushTarget::default(),
    )
    .await;
    assert_eq!(
        out,
        TickOutcome::Ran {
            reminded: 1,
            errors: 0
        }
    );
    let rows = list(&s).await;
    assert!(
        nhan_nhac(&rows)
            .iter()
            .any(|r| r["source"] == event_key(cu))
    );
}

#[tokio::test]
async fn khong_co_urgent_chua_doc_thi_im_lang() {
    let s = state();
    let id = ghi(
        &s,
        "learning_deadline",
        ReportLevel::Urgent,
        "Có 1 hạn chót gấp",
    )
    .await;
    ghi(
        &s,
        "model_load_failed",
        ReportLevel::Important,
        "Chưa nạp model",
    )
    .await;
    handle_command(
        s.clone(),
        "reports:mark_read",
        json!({ "id": id }),
        None,
        None,
    )
    .await
    .expect("mark_read");

    let mut budget = TickBudget::new(10, 10);
    let rf = refresher(Arc::new(AtomicUsize::new(0)));
    let out = tick_once(
        &s,
        &mut budget,
        T0,
        &|| reading(None),
        &rf,
        PushConfig::default(),
        &PushTarget::default(),
    )
    .await;
    assert_eq!(
        out,
        TickOutcome::Ran {
            reminded: 0,
            errors: 0
        }
    );
    assert!(nhan_nhac(&list(&s).await).is_empty());
}

#[tokio::test]
async fn ngan_sach_tick_theo_gio_va_ngay() {
    let s = state();
    let mut budget = TickBudget::new(2, 3);
    let calls = Arc::new(AtomicUsize::new(0));
    let rf = refresher(calls.clone());
    let gate = || reading(None);
    let target = PushTarget::default();
    let mut outs = Vec::new();
    for at in [T0, T0 + 1000, T0 + 2000] {
        outs.push(
            tick_once(
                &s,
                &mut budget,
                at,
                &gate,
                &rf,
                PushConfig::default(),
                &target,
            )
            .await,
        );
    }
    assert!(matches!(outs[0], TickOutcome::Ran { .. }));
    assert!(matches!(outs[1], TickOutcome::Ran { .. }));
    assert_eq!(outs[2], TickOutcome::SkippedBudget(BudgetLimit::Hour));
    assert_eq!(
        calls.load(Ordering::SeqCst),
        2,
        "tick bị bỏ không làm mới nguồn"
    );

    // Sang giờ sau: được thêm một tick, rồi chạm trần ngày (3).
    let h1 = T0 + 61 * 60 * 1000;
    let out = tick_once(
        &s,
        &mut budget,
        h1,
        &gate,
        &rf,
        PushConfig::default(),
        &target,
    )
    .await;
    assert!(matches!(out, TickOutcome::Ran { .. }));
    let out = tick_once(
        &s,
        &mut budget,
        h1 + 1,
        &gate,
        &rf,
        PushConfig::default(),
        &target,
    )
    .await;
    assert_eq!(out, TickOutcome::SkippedBudget(BudgetLimit::Day));
    assert_eq!(calls.load(Ordering::SeqCst), 3);
}

/// Ghi log có trường vào bộ đệm để chứng minh bằng log.
#[derive(Clone, Default)]
struct Buf(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Buf {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Buf {
    type Writer = Buf;
    fn make_writer(&'a self) -> Buf {
        self.clone()
    }
}

#[tokio::test]
async fn governor_bao_qua_tai_thi_bo_tick_khong_ton_ngan_sach_va_log_co_truong() {
    let buf = Buf::default();
    let sub = tracing_subscriber::fmt()
        .with_writer(buf.clone())
        .with_ansi(false)
        .with_max_level(tracing::Level::INFO)
        .finish();
    // Giữ thêm một dispatcher rỗng còn sống TRƯỚC khi đặt subscriber của test.
    // tracing-core (0.1.36, `callsite.rs`, `has_just_one`): khi chỉ có MỘT
    // dispatcher sống, interest của một callsite được tính bằng dispatcher mặc
    // định của luồng chạm callsite đó đầu tiên. Các test khác trong bộ chạy song
    // song, không có subscriber, cũng gọi `tick_once` và chạm callsite
    // `proactive_tick = "ran"` trước → interest bị lưu là `never` cho cả tiến
    // trình và dòng log của test này biến mất (hỏng ổn định khi chạy cả bộ
    // `agent::proactive_tests`, đạt khi chạy riêng). Có hai dispatcher sống thì
    // interest được tính trên danh sách đã đăng ký, trong đó có subscriber này.
    let _dispatcher_giu_cho = tracing::Dispatch::new(tracing::subscriber::NoSubscriber::default());
    let _guard = tracing::subscriber::set_default(sub);

    let s = state();
    ghi(
        &s,
        "learning_deadline",
        ReportLevel::Urgent,
        "Có 1 hạn chót gấp",
    )
    .await;

    let mut budget = TickBudget::new(1, 1);
    let calls = Arc::new(AtomicUsize::new(0));
    let rf = refresher(calls.clone());
    let target = PushTarget::default();

    // GPU ngoài 95% ≥ ngưỡng 80% → bỏ tick, nhiều lần liền.
    let busy = || reading(Some(95));
    for i in 0..3 {
        let out = tick_once(
            &s,
            &mut budget,
            T0 + i,
            &busy,
            &rf,
            PushConfig::default(),
            &target,
        )
        .await;
        assert!(matches!(out, TickOutcome::SkippedLoad(r) if r.gpu_percent == Some(95)));
    }
    assert_eq!(calls.load(Ordering::SeqCst), 0, "bỏ tick thì không làm mới");
    assert!(
        nhan_nhac(&list(&s).await).is_empty(),
        "quá tải thì không mở lời"
    );

    // Hết quá tải: ngân sách (1/giờ) còn nguyên nên tick chạy được và mở lời.
    let idle = || reading(Some(5));
    let out = tick_once(
        &s,
        &mut budget,
        T0 + 10,
        &idle,
        &rf,
        PushConfig::default(),
        &target,
    )
    .await;
    assert_eq!(
        out,
        TickOutcome::Ran {
            reminded: 1,
            errors: 0
        }
    );

    let log = String::from_utf8(buf.0.lock().unwrap().clone()).unwrap();
    let skipped = log.lines().filter(|l| l.contains("skipped_load")).count();
    assert_eq!(skipped, 3, "log:\n{log}");
    let line = log.lines().find(|l| l.contains("skipped_load")).unwrap();
    for field in [
        "proactive_tick=",
        "gpu_percent=95",
        "gpu_threshold=80",
        "cpu_threshold=80",
    ] {
        assert!(line.contains(field), "thiếu `{field}` trong: {line}");
    }
    assert!(
        log.lines()
            .any(|l| l.contains("proactive_tick=\"ran\"") && l.contains("reminded=1")),
        "log:\n{log}"
    );
}
