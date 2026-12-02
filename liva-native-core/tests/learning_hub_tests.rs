//! N28: Lyra đọc Sirius/Vega (chỉ công cụ đọc) → sổ báo cáo. Không test nào cần
//! node hay mạng: kết quả mẫu nằm ở `tests/fixtures/learning_hub/` (xem README ở đó)
//! và "server" là closure giả.

use liva_native_core::reports::learning_hub::{
    DeadlineDigest, LearningHubConfig, MAX_ITEM_CHARS, MAX_ITEMS, MAX_MORNING_CHARS,
    READ_ONLY_TOOLS, TodayDigest, VEGA_LIMIT, parse_sirius_deadlines, parse_sirius_today,
    parse_vega_due, plan_morning, plan_reports, refresh_with,
};
use liva_native_core::reports::{PushConfig, PushTarget, ReportLevel};
use liva_native_core::{AppState, handle_command};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

const SIRIUS: &str = include_str!("fixtures/learning_hub/sirius_deadlines.txt");
const SIRIUS_CLEAR: &str = include_str!("fixtures/learning_hub/sirius_deadlines_clear.txt");
const VEGA: &str = include_str!("fixtures/learning_hub/vega_due.txt");
const TODAY: &str = include_str!("fixtures/learning_hub/sirius_today.txt");
const TODAY_EMPTY: &str = include_str!("fixtures/learning_hub/sirius_today_empty.txt");

type CallLog = Arc<Mutex<Vec<(String, String, Value)>>>;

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

fn cfg() -> LearningHubConfig {
    LearningHubConfig::from_values(Some("/hub/s"), Some("/hub/v"), None, None)
}

async fn list(s: &Arc<AppState>) -> Vec<Value> {
    let v = handle_command(s.clone(), "reports:list", json!({}), None, None)
        .await
        .expect("reports:list");
    v["reports"].as_array().expect("mảng reports").clone()
}

/// "Server" giả: trả fixture, ghi lại mọi lời gọi.
fn fake_ok(
    log: CallLog,
) -> impl Fn(String, String, Value) -> std::future::Ready<Result<String, String>> {
    move |server, tool, args| {
        log.lock().unwrap().push((server, tool.clone(), args));
        std::future::ready(match tool.as_str() {
            "sirius_deadlines" => Ok(SIRIUS.to_string()),
            "sirius_today" => Ok(TODAY.to_string()),
            "vega_due" => Ok(VEGA.to_string()),
            other => Err(format!("tool lạ: {other}")),
        })
    }
}

async fn run<C, Fut>(
    s: &Arc<AppState>,
    caller: &C,
) -> liva_native_core::reports::learning_hub::RefreshOutcome
where
    C: Fn(String, String, Value) -> Fut,
    Fut: std::future::Future<Output = Result<String, String>>,
{
    refresh_with(
        s,
        &cfg(),
        caller,
        PushConfig::default(),
        PushTarget::default(),
    )
    .await
}

// ── Phân tích fixture ──────────────────────────────────────────────────────

#[test]
fn sirius_fixture_dem_va_lay_toi_da_ba_muc() {
    let d = parse_sirius_deadlines(SIRIUS).expect("parse");
    assert_eq!((d.overdue, d.urgent), (4, 2));
    assert_eq!(d.pressing(), 6);
    assert_eq!(d.items.len(), MAX_ITEMS);
    assert_eq!(d.items[0], "Nộp bài tập giải tích chương 4");
    // Nhãn có ngoặc riêng giữ nguyên, chỉ cắt cặp ngoặc `(file:dòng)`.
    assert_eq!(d.items[1], "Làm bài (phần 2)");
    // Nhãn dài bị cắt ở ranh giới ký tự (có dấu tiếng Việt) và thêm `…`.
    assert_eq!(d.items[2].chars().count(), MAX_ITEM_CHARS);
    assert!(d.items[2].ends_with('…'));
    assert!(d.items[2].starts_with("Đọc lại ghi chú về chuỗi Fourier"));
}

#[test]
fn sirius_khong_co_gap_thi_khong_bao_cao() {
    let d = parse_sirius_deadlines(SIRIUS_CLEAR).expect("parse");
    assert_eq!((d.overdue, d.urgent, d.items.len()), (0, 0, 0));
    assert!(plan_reports(Some(&d), None).is_empty());
}

#[test]
fn vega_fixture_dem_the_va_lay_ba_the_dau() {
    let v = parse_vega_due(VEGA).expect("parse");
    assert_eq!((v.overdue, v.due_today, v.new_cards), (5, 7, 10));
    assert_eq!(v.to_review(), 12);
    assert_eq!(v.items.len(), MAX_ITEMS);
    assert!(v.items[0].starts_with("Định nghĩa đạo hàm riêng"));
    assert!(!v.items[0].contains("Hook"));
    assert!(v.items[0].chars().count() <= MAX_ITEM_CHARS);
    assert_eq!(v.items[1], "Công thức Bayes");
}

#[test]
fn dinh_dang_la_thi_loi_chu_khong_doan() {
    assert!(parse_sirius_deadlines("không phải kết quả").is_err());
    assert!(parse_sirius_deadlines("").is_err());
    assert!(parse_vega_due("Queue items (0):").is_err());
}

// ── Quy tắc mức báo cáo ────────────────────────────────────────────────────

#[test]
fn qua_han_hoac_duoi_24h_la_urgent_voi_tieu_de_chung_chung() {
    let d = parse_sirius_deadlines(SIRIUS).unwrap();
    let plans = plan_reports(Some(&d), None);
    assert_eq!(plans.len(), 1);
    let p = &plans[0];
    assert_eq!(p.level, ReportLevel::Urgent);
    assert_eq!(p.title, "Có 6 hạn chót gấp");
    // Tiêu đề có thể bị đẩy Telegram: tuyệt đối không có nội dung việc.
    for it in &d.items {
        assert!(!p.title.contains(it.as_str()));
        assert!(p.body.contains(it.as_str()));
    }

    // Chỉ có việc dưới 24 giờ cũng là urgent.
    let only_urgent = DeadlineDigest {
        overdue: 0,
        urgent: 1,
        items: vec![],
    };
    let plans = plan_reports(Some(&only_urgent), None);
    assert_eq!(plans[0].level, ReportLevel::Urgent);
    assert_eq!(plans[0].title, "Có 1 hạn chót gấp");
}

#[test]
fn the_can_on_la_info() {
    let v = parse_vega_due(VEGA).unwrap();
    let plans = plan_reports(None, Some(&v));
    assert_eq!(plans.len(), 1);
    assert_eq!(plans[0].level, ReportLevel::Info);
    assert_eq!(plans[0].title, "Hôm nay có 12 thẻ cần ôn");
    assert!(!plans[0].title.contains("Bayes"));
}

// ── Làm mới với server giả ────────────────────────────────────────────────

#[tokio::test]
async fn refresh_chi_goi_tool_doc_va_ghi_dung_bao_cao() {
    let s = state();
    let log: CallLog = Arc::default();
    let caller = fake_ok(log.clone());
    let out = run(&s, &caller).await;
    assert!(out.enabled);
    assert_eq!((out.recorded, out.duplicates), (3, 0));
    assert!(out.errors.is_empty());

    // Chỉ ba tool chỉ đọc, đúng tên server cấu hình, đúng tham số.
    let calls = log.lock().unwrap().clone();
    assert_eq!(calls.len(), 3);
    let mut names: Vec<&str> = calls.iter().map(|c| c.1.as_str()).collect();
    names.sort_unstable();
    assert_eq!(names, ["sirius_deadlines", "sirius_today", "vega_due"]);
    for (_, tool, _) in &calls {
        assert!(
            READ_ONLY_TOOLS.contains(&tool.as_str()),
            "tool ngoài danh sách: {tool}"
        );
    }
    let today = calls.iter().find(|c| c.1 == "sirius_today").unwrap();
    assert_eq!(today.0, "sirius");
    assert_eq!(today.2, json!({ "hub": "/hub/s" }));
    let sirius = calls.iter().find(|c| c.1 == "sirius_deadlines").unwrap();
    assert_eq!(sirius.0, "sirius");
    assert_eq!(sirius.2["hub"], "/hub/s");
    let vega = calls.iter().find(|c| c.1 == "vega_due").unwrap();
    assert_eq!(vega.0, "vega");
    assert_eq!(vega.2["hub"], "/hub/v");
    assert_eq!(vega.2["limit"], VEGA_LIMIT);

    let reports = list(&s).await;
    assert_eq!(reports.len(), 3);
    let urgent: Vec<_> = reports.iter().filter(|r| r["level"] == "urgent").collect();
    assert_eq!(urgent.len(), 1, "hạn chót gấp tạo đúng một báo cáo urgent");
    assert_eq!(urgent[0]["title"], "Có 6 hạn chót gấp");
    assert!(
        urgent[0]["body"]
            .as_str()
            .unwrap()
            .contains("Nộp bài tập giải tích chương 4")
    );
    let info: Vec<_> = reports.iter().filter(|r| r["level"] == "info").collect();
    assert_eq!(info.len(), 2, "learning_daily và learning_morning");
    // Nội dung hub chỉ nằm trong body, không lọt tiêu đề.
    for r in &reports {
        assert!(!r["title"].as_str().unwrap().contains("Bayes"));
        assert!(!r["title"].as_str().unwrap().contains("giải tích"));
    }
}

#[tokio::test]
async fn chay_lai_cung_noi_dung_trong_ngay_khong_ghi_lai() {
    let s = state();
    let log: CallLog = Arc::default();
    let caller = fake_ok(log);
    let first = run(&s, &caller).await;
    assert_eq!(first.recorded, 3);
    let second = run(&s, &caller).await;
    assert_eq!((second.recorded, second.duplicates), (0, 3));
    assert_eq!(list(&s).await.len(), 3);

    // Nội dung đổi (thêm hạn gấp) thì báo cáo hạn chót là báo cáo mới; báo cáo
    // buổi sáng vẫn chỉ một mỗi ngày dù thân đổi.
    let changed = |_: String, tool: String, _: Value| {
        std::future::ready(match tool.as_str() {
            "sirius_deadlines" => Ok(SIRIUS.replace("## Quá hạn: 4 mục", "## Quá hạn: 5 mục")),
            "sirius_today" => Ok(TODAY.to_string()),
            _ => Ok(VEGA.to_string()),
        })
    };
    let third = run(&s, &changed).await;
    assert_eq!((third.recorded, third.duplicates), (1, 2));
    assert_eq!(list(&s).await.len(), 4);
}

// ── Tóm tắt buổi sáng ──────────────────────────────────────────────────────

#[test]
fn sirius_today_dem_buoi_va_lay_ba_muc_dau() {
    let t = parse_sirius_today(TODAY).expect("parse");
    assert_eq!(t.plan_count, 5); // bỏ buổi "Nghỉ"
    assert_eq!(t.items.len(), MAX_ITEMS);
    assert!(t.items.iter().all(|i| i.chars().count() <= MAX_ITEM_CHARS));
    assert!(t.items[0].starts_with("Giải tích nhiều biến"));
    assert!(t.items[0].ends_with('…'));
    assert_eq!(t.items[1], "Xác suất, 60 phút");
    assert_eq!(
        (t.studied_minutes, t.minimum_minutes),
        (Some(45), Some(120))
    );

    let e = parse_sirius_today(TODAY_EMPTY).expect("parse");
    assert_eq!(e.plan_count, 0);
    assert!(e.items.is_empty());
    assert_eq!((e.studied_minutes, e.minimum_minutes), (Some(0), Some(120)));
}

#[test]
fn sirius_today_la_hoac_rong_thi_loi() {
    assert!(parse_sirius_today("").is_err());
    assert!(parse_sirius_today("không phải kết quả\n- Chính: x").is_err());
}

#[test]
fn bao_cao_buoi_sang_duoi_tran_va_noi_ro_nguon_thieu() {
    let t = parse_sirius_today(TODAY).unwrap();
    let d = parse_sirius_deadlines(SIRIUS).unwrap();
    let v = parse_vega_due(VEGA).unwrap();
    let p = plan_morning(Some(&t), Some(&d), Some(&v)).expect("có báo cáo");
    assert_eq!(p.kind, "learning_morning");
    assert_eq!(p.level, ReportLevel::Info);
    assert!(p.body.chars().count() <= MAX_MORNING_CHARS);
    assert!(p.body.contains("Kế hoạch hôm nay: 5 mục"));
    assert!(p.body.contains("Thẻ cần ôn: 12"));
    assert!(p.body.contains("Hạn chót gấp: 6"));
    // Fixture dài (5 việc) nhưng chỉ 3 mục đầu vào thân.
    assert!(p.body.contains("- Xác suất, 60 phút"));
    assert!(!p.body.contains("Python"));
    assert!(!p.title.contains("Giải tích"));

    // Thiếu Vega: vẫn có phần còn lại và nói rõ phần thiếu.
    let p = plan_morning(Some(&t), Some(&d), None).unwrap();
    assert!(p.body.contains("Thẻ cần ôn: không có dữ liệu"));
    assert!(p.body.contains("Hạn chót gấp: 6"));

    assert!(plan_morning(None, None, None).is_none());
}

#[test]
fn than_qua_tran_thi_bi_cat_o_ranh_gioi_ky_tu() {
    let t = TodayDigest {
        plan_count: 3,
        items: vec!["Ư".repeat(MAX_MORNING_CHARS * 2); 3],
        ..Default::default()
    };
    let p = plan_morning(Some(&t), None, None).unwrap();
    assert_eq!(p.body.chars().count(), MAX_MORNING_CHARS);
    assert!(p.body.ends_with('…'));

    let ngay_nghi = TodayDigest::default();
    let p = plan_morning(Some(&ngay_nghi), None, None).unwrap();
    assert!(p.body.contains("Kế hoạch hôm nay: không có mục nào"));
}

#[tokio::test]
async fn nguon_thieu_van_chi_mot_bao_cao_moi_ngay() {
    let s = state();
    let half = |_: String, tool: String, _: Value| {
        std::future::ready(match tool.as_str() {
            "vega_due" => Err("chưa sẵn sàng".to_string()),
            "sirius_today" => Ok(TODAY.to_string()),
            _ => Ok(SIRIUS.to_string()),
        })
    };
    run(&s, &half).await;
    run(&s, &half).await; // cùng nội dung thiếu: không ghi lại
    let count = |r: &Vec<Value>| {
        r.iter()
            .filter(|r| r["title"] == "Tóm tắt buổi sáng")
            .count()
    };
    assert_eq!(count(&list(&s).await), 1);
    // Vega lên rồi: báo cáo đầy đủ cũng không ghi thêm trong cùng ngày.
    run(&s, &fake_ok(Arc::default())).await;
    assert_eq!(count(&list(&s).await), 1);
}

#[tokio::test]
async fn sirius_today_dai_chi_con_toi_da_max_items_muc_trong_bao_cao() {
    let s = state();
    let caller = fake_ok(Arc::default());
    run(&s, &caller).await;
    let reports = list(&s).await;
    let morning: Vec<_> = reports
        .iter()
        .filter(|r| r["title"] == "Tóm tắt buổi sáng")
        .collect();
    assert_eq!(morning.len(), 1);
    let body = morning[0]["body"].as_str().unwrap();
    assert!(body.chars().count() <= MAX_MORNING_CHARS);
    assert!(!body.contains("Lập trình Python"));
}

#[tokio::test]
async fn moi_ngay_mot_bao_cao_buoi_sang_du_noi_dung_doi() {
    let s = state();
    run(&s, &fake_ok(Arc::default())).await;
    let other_day_plan = |_: String, tool: String, _: Value| {
        std::future::ready(match tool.as_str() {
            "sirius_deadlines" => Ok(SIRIUS.to_string()),
            "sirius_today" => Ok(TODAY_EMPTY.to_string()),
            _ => Ok(VEGA.to_string()),
        })
    };
    let again = run(&s, &other_day_plan).await;
    assert_eq!(again.recorded, 0);
    let morning = list(&s)
        .await
        .into_iter()
        .filter(|r| r["title"] == "Tóm tắt buổi sáng")
        .count();
    assert_eq!(morning, 1);
}

#[tokio::test]
async fn sirius_today_loi_thi_hai_nguon_kia_van_ghi() {
    let s = state();
    let caller = |_: String, tool: String, _: Value| {
        std::future::ready(match tool.as_str() {
            "sirius_deadlines" => Ok(SIRIUS.to_string()),
            "vega_due" => Ok(VEGA.to_string()),
            _ => Err("quá 20 giây".to_string()),
        })
    };
    let out = run(&s, &caller).await;
    assert_eq!(out.errors.len(), 1);
    assert!(out.errors[0].starts_with("sirius_today:"));
    // learning_deadline + learning_daily + learning_morning (thiếu kế hoạch).
    assert_eq!(out.recorded, 3);
    let reports = list(&s).await;
    let morning = reports
        .iter()
        .find(|r| r["title"] == "Tóm tắt buổi sáng")
        .expect("báo cáo buổi sáng");
    let body = morning["body"].as_str().unwrap();
    assert!(body.contains("Kế hoạch hôm nay: không có dữ liệu"));
    assert!(body.contains("Thẻ cần ôn: 12"));
    assert!(body.contains("Hạn chót gấp: 6"));
}

#[tokio::test]
async fn server_loi_khong_panic_va_nguon_con_lai_van_chay() {
    let s = state();
    // Cả hai lỗi: không panic, không ghi gì, errors nêu từng nguồn.
    let down = |_: String, _: String, _: Value| {
        std::future::ready(Err::<String, String>("không nối được server".into()))
    };
    let out = run(&s, &down).await;
    assert!(out.enabled);
    assert_eq!(out.recorded, 0);
    assert_eq!(out.errors.len(), 3);
    assert!(out.errors[0].starts_with("sirius:"));
    assert!(out.errors[1].starts_with("sirius_today:"));
    assert!(out.errors[2].starts_with("vega:"));
    assert!(list(&s).await.is_empty());

    // Chỉ Sirius hỏng: Vega vẫn ghi báo cáo info (learning_daily + learning_morning).
    let half = |_: String, tool: String, _: Value| {
        std::future::ready(if tool == "vega_due" {
            Ok(VEGA.to_string())
        } else {
            Err("quá 20 giây".to_string())
        })
    };
    let out = run(&s, &half).await;
    assert_eq!((out.recorded, out.errors.len()), (2, 2));

    // Trả văn bản lạ cũng chỉ là lỗi nguồn.
    let junk = |_: String, _: String, _: Value| std::future::ready(Ok("???".to_string()));
    let out = run(&s, &junk).await;
    assert_eq!(out.errors.len(), 3);
}

#[tokio::test]
async fn khong_dat_hub_thi_tat_va_khong_goi_gi() {
    let s = state();
    let log: CallLog = Arc::default();
    let caller = fake_ok(log.clone());
    let off = LearningHubConfig::from_values(None, Some("   "), None, None);
    let out = refresh_with(
        &s,
        &off,
        &caller,
        PushConfig::default(),
        PushTarget::default(),
    )
    .await;
    assert!(!out.enabled);
    assert!(log.lock().unwrap().is_empty());
    assert!(list(&s).await.is_empty());
}

#[tokio::test]
async fn lenh_refresh_learning_chay_duoc_va_tat_khi_thieu_hub() {
    // Test tiến trình chung: không đụng biến môi trường (có thể song song với
    // test khác); chỉ kiểm lệnh có handler và dạng kết quả khi tắt hoặc lỗi nguồn.
    let s = state();
    let v = handle_command(s, "reports:refresh_learning", json!({}), None, None)
        .await
        .expect("lệnh phải trả kết quả, không lỗi");
    assert!(v["enabled"].is_boolean());
    assert!(v["errors"].is_array());
}
