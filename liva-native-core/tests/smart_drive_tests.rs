//! N29: Lyra tìm file qua SmartDrive-OS (chỉ `ssd_search`). Không test nào cần
//! Python hay mạng: kết quả mẫu nằm ở `tests/fixtures/smart_drive/` (xem README ở
//! đó) và "server" là closure giả.

use liva_native_core::llm::prompt::chat_prompt::{
    MAX_TOOL_RESULT_CHARS, TOOL_RESULT_TRUNCATED_MARK,
};
use liva_native_core::llm::tool_calling::ExecPolicy;
use liva_native_core::mcp::client::parse_config;
use liva_native_core::smart_drive::{
    DEFAULT_LIMIT, MAX_LIMIT, MAX_PATH_CHARS, NEEDS_CONFIRM_MSG, NEEDS_DRY_RUN_MSG, PlanStore,
    READ_ONLY_TOOLS, SERVER, TOOL_DRIVE_STATUS, TOOL_FIND_FILE, TOOL_TIDY, TOOL_TIDY_APPLY,
    TidyKind, UNREACHABLE_MSG, UserConfirmation, apply_with, apply_with_ttl, drive_status_with,
    dry_run_with, find_file_tool, find_file_with, format_size, parse_args, parse_search,
    resolve_server, run_tidy_apply, truncate_path,
};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const OK: &str = include_str!("fixtures/smart_drive/ssd_search.json");
const EMPTY: &str = include_str!("fixtures/smart_drive/ssd_search_empty.json");
const ERR: &str = include_str!("fixtures/smart_drive/ssd_search_error.json");

type CallLog = Arc<Mutex<Vec<(String, String, Value)>>>;

/// "Server" giả: trả `reply`, ghi lại mọi lời gọi.
fn fake(
    log: CallLog,
    reply: Result<String, String>,
) -> impl Fn(String, String, Value) -> std::future::Ready<Result<String, String>> {
    move |server, tool, args| {
        log.lock().unwrap().push((server, tool, args));
        std::future::ready(reply.clone())
    }
}

#[tokio::test]
async fn chi_goi_ssd_search_voi_ten_server_tu_cau_hinh() {
    let log: CallLog = Arc::default();
    let caller = fake(log.clone(), Ok(OK.to_string()));
    let out = find_file_with(&caller, "sd_cua_toi", &json!({"query": "hoa don"})).await;
    let calls = log.lock().unwrap();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].0, "sd_cua_toi");
    assert_eq!(calls[0].1, "ssd_search");
    assert_eq!(
        READ_ONLY_TOOLS,
        [
            "ssd_search",
            "ssd_status",
            "ssd_audit",
            "ssd_find_duplicates"
        ]
    );
    // Khoá phạm vi: khoá lạ của model (path/root/…) không được chuyển tiếp.
    assert_eq!(
        calls[0].2,
        json!({"query": "hoa don", "limit": DEFAULT_LIMIT, "compact": true})
    );
    assert_eq!(calls[0].2["query"], "hoa don");
    assert_eq!(calls[0].2["limit"], DEFAULT_LIMIT);
    assert!(out.contains("hoa don 2026-03.pdf"), "{out}");
}

#[tokio::test]
async fn ket_qua_rut_gon_toi_da_limit_muc_co_kich_thuoc() {
    let log: CallLog = Arc::default();
    let caller = fake(log, Ok(OK.to_string()));
    let out = find_file_with(&caller, "s", &json!({"query": "hoa don"})).await;
    // fixture có 7 mục, mặc định chỉ hiện 5; tổng khớp 12 lấy từ server.
    assert!(
        out.starts_with("Tìm thấy 12 file khớp «hoa don», hiện 5 đầu:"),
        "{out}"
    );
    assert!(
        out.contains("1. Docs/Tài chính/hoa don 2026-03.pdf (470.8 KB, Docs)"),
        "{out}"
    );
    assert!(
        out.contains("5. Archives/hoa don cu.zip (3.0 GB, Archives)"),
        "{out}"
    );
    assert!(!out.contains("6."), "{out}");
    assert!(!out.contains("ghi chu.txt"), "{out}");
}

#[test]
fn limit_bi_ke_vao_khoang_hop_le() {
    assert_eq!(
        parse_args(&json!({"query": "a"})).unwrap().limit,
        DEFAULT_LIMIT
    );
    assert_eq!(
        parse_args(&json!({"query": "a", "limit": 0}))
            .unwrap()
            .limit,
        1
    );
    assert_eq!(
        parse_args(&json!({"query": "a", "limit": 999}))
            .unwrap()
            .limit,
        MAX_LIMIT
    );
    assert!(parse_args(&json!({"query": "a", "limit": "x"})).is_err());
    assert!(parse_args(&json!({"query": "   "})).is_err());
    assert!(parse_args(&json!({})).is_err());
}

#[test]
fn muc_thieu_size_va_size_bang_0_deu_doc_duoc() {
    let d = parse_search(OK, MAX_LIMIT).unwrap();
    assert_eq!(d.hits.len(), 7);
    assert_eq!(d.hits[5].size, Some(0));
    assert_eq!(d.hits[6].size, None);
    assert_eq!(d.hits[6].category, None);
    assert_eq!(format_size(0), "0 B");
    assert_eq!(format_size(1023), "1023 B");
    assert_eq!(format_size(1024), "1.0 KB");
}

#[test]
fn duong_dan_dai_cat_dung_ranh_gioi_utf8_giu_duoi() {
    let long = format!("{}/ten_cuoi.pdf", "ệ€".repeat(300));
    let out = truncate_path(&long);
    assert_eq!(out.chars().count(), MAX_PATH_CHARS);
    assert!(out.starts_with('…'));
    assert!(out.ends_with("ten_cuoi.pdf"));
    // Ngắn thì giữ nguyên; ký tự điều khiển đổi thành khoảng trắng.
    assert_eq!(truncate_path("a/b.txt"), "a/b.txt");
    assert_eq!(truncate_path("a\nb"), "a b");
}

#[tokio::test]
async fn ket_qua_rat_dai_bi_tran_n26_chan() {
    let matches: Vec<Value> = (0..MAX_LIMIT)
        .map(|i| json!({"path": format!("{}{i}", "ệ".repeat(500)), "size": 1, "cat": "Docs"}))
        .collect();
    let reply = json!({"total_count": 10, "matches": matches}).to_string();
    let caller = fake(Arc::default(), Ok(reply));
    let out = find_file_with(&caller, "s", &json!({"query": "x", "limit": 10})).await;
    let body = out.strip_suffix(TOOL_RESULT_TRUNCATED_MARK).unwrap_or(&out);
    assert!(
        body.chars().count() <= MAX_TOOL_RESULT_CHARS + 1,
        "{}",
        body.chars().count()
    );
    // 10 mục × (100 ký tự đường dẫn + phần phụ) vẫn có thể dưới trần: không ép cắt.
    assert!(
        out.chars().count()
            <= MAX_TOOL_RESULT_CHARS + TOOL_RESULT_TRUNCATED_MARK.chars().count() + 1
    );
}

#[tokio::test]
async fn khong_khop_tra_loi_ro_rang() {
    let caller = fake(Arc::default(), Ok(EMPTY.to_string()));
    let out = find_file_with(&caller, "s", &json!({"query": "khong ton tai"})).await;
    assert_eq!(out, "Không tìm thấy file nào khớp «khong ton tai».");
}

#[tokio::test]
async fn server_loi_thieu_hoac_qua_gio_tra_chua_noi_duoc_smartdrive() {
    for reply in [
        Err("không có server MCP tên 's'".to_string()),
        Err("quá 10 giây".to_string()),
        Err("công cụ trả về lỗi".to_string()),
        Ok("không phải JSON".to_string()),
        Ok(r#"{"khong_co_matches":true}"#.to_string()),
        Ok(ERR.to_string()),
    ] {
        let caller = fake(Arc::default(), reply.clone());
        let out = find_file_with(&caller, "s", &json!({"query": "x"})).await;
        assert_eq!(out, UNREACHABLE_MSG, "reply={reply:?}");
        // Đường dẫn trong thông báo lỗi của server không được lọt ra.
        assert!(!out.contains("secret"), "{out}");
    }
}

#[tokio::test]
async fn tham_so_sai_khong_goi_server() {
    let log: CallLog = Arc::default();
    let caller = fake(log.clone(), Ok(OK.to_string()));
    let out = find_file_with(&caller, "s", &json!({"limit": 3})).await;
    assert!(out.starts_with("Không tìm file được:"), "{out}");
    assert!(log.lock().unwrap().is_empty());
}

#[test]
fn bat_tat_theo_cau_hinh_server_mcp() {
    let with = parse_config(
        r#"{"mcpServers":{"smartdrive":{"command":"python","args":["-m","x"]},"khac":{"command":"c"}}}"#,
    )
    .unwrap();
    let names: Vec<String> = with.into_keys().collect();
    assert_eq!(resolve_server(&names, None).as_deref(), Some("smartdrive"));
    // Tên tuỳ chỉnh qua biến môi trường.
    assert_eq!(
        resolve_server(&names, Some(" khac ")).as_deref(),
        Some("khac")
    );
    assert_eq!(resolve_server(&names, Some("khong_co")), None);

    // Không khai báo hoặc `disabled: true` → tắt.
    let without = parse_config(r#"{"mcpServers":{"khac":{"command":"c"}}}"#).unwrap();
    let names: Vec<String> = without.into_keys().collect();
    assert_eq!(resolve_server(&names, None), None);
    let disabled =
        parse_config(r#"{"mcpServers":{"smartdrive":{"command":"c","disabled":true}}}"#).unwrap();
    let names: Vec<String> = disabled.into_keys().collect();
    assert_eq!(resolve_server(&names, None), None);
}

#[test]
fn mo_ta_tool_chi_co_query_va_limit() {
    let t = find_file_tool();
    assert_eq!(t.name, "find_file");
    let schema = serde_json::to_value(&t.input_schema).unwrap();
    let props = schema["properties"].as_object().expect("properties");
    let mut keys: Vec<_> = props.keys().cloned().collect();
    keys.sort();
    assert_eq!(keys, ["limit", "query"]);
}

// ── N29b: công cụ đọc thêm, chạy thử và xác nhận hai pha ────────────────────

const STATUS: &str = include_str!("fixtures/smart_drive/ssd_status.json");
const AUDIT: &str = include_str!("fixtures/smart_drive/ssd_audit.json");
const DUPS: &str = include_str!("fixtures/smart_drive/ssd_find_duplicates.json");
const CLEAN_DRY: &str = include_str!("fixtures/smart_drive/ssd_clean_dry_run.json");
const CLEAN_REAL: &str = include_str!("fixtures/smart_drive/ssd_clean_applied.json");
const ORG_DRY: &str = include_str!("fixtures/smart_drive/ssd_organize_dry_run.json");
const ORG_REAL: &str = include_str!("fixtures/smart_drive/ssd_organize_applied.json");

/// "Server" giả chọn câu trả lời theo tên tool, ghi lại mọi lời gọi. Lời gọi
/// chạy thật (`dry_run=false` hay `apply=true`) trả bản `applied`.
fn fake_server(
    log: CallLog,
) -> impl Fn(String, String, Value) -> std::future::Ready<Result<String, String>> {
    move |server, tool, args| {
        log.lock()
            .unwrap()
            .push((server, tool.clone(), args.clone()));
        let real =
            args.get("dry_run") == Some(&json!(false)) || args.get("apply") == Some(&json!(true));
        let body = match (tool.as_str(), real) {
            ("ssd_status", _) => STATUS,
            ("ssd_audit", _) => AUDIT,
            ("ssd_find_duplicates", _) => DUPS,
            ("ssd_clean", false) => CLEAN_DRY,
            ("ssd_clean", true) => CLEAN_REAL,
            ("ssd_auto_organize", false) => ORG_DRY,
            ("ssd_auto_organize", true) => ORG_REAL,
            _ => return std::future::ready(Err("tool lạ".into())),
        };
        std::future::ready(Ok(body.to_string()))
    }
}

fn is_real(args: &Value) -> bool {
    args.get("dry_run") == Some(&json!(false)) || args.get("apply") == Some(&json!(true))
}

#[test]
fn chinh_sach_mac_dinh_doc_va_chay_thu_tu_chay_chay_that_phai_hoi() {
    for ten in [TOOL_FIND_FILE, TOOL_DRIVE_STATUS, TOOL_TIDY] {
        assert_eq!(
            ExecPolicy::default_for_tool(SERVER, ten),
            ExecPolicy::Auto,
            "{ten}"
        );
    }
    assert_eq!(
        ExecPolicy::default_for_tool(SERVER, TOOL_TIDY_APPLY),
        ExecPolicy::ProposeOnly
    );
    // Tên tool thô của server không bao giờ tự chạy qua đường của model.
    for ten in ["ssd_clean", "ssd_auto_organize", "ssd_status"] {
        assert_eq!(
            ExecPolicy::default_for_tool(SERVER, ten),
            ExecPolicy::ProposeOnly
        );
    }
}

#[tokio::test]
async fn drive_status_ba_loai_rut_gon_va_chi_gui_tham_so_hang_so() {
    let log: CallLog = Arc::default();
    let caller = fake_server(log.clone());
    // Khoá lạ (path/root/sub_dir) cài vào để chắc chắn không lọt xuống server.
    let evil = json!({"path": "/etc", "root": "/", "sub_dir": "../..", "directory": "/"});
    let mut a = evil.clone();
    a["kind"] = json!("status");
    let s = drive_status_with(&caller, "sd", &a).await;
    assert!(
        s.starts_with("Tình trạng ổ: unhealthy (cần chú ý). 4 cảnh báo:"),
        "{s}"
    );
    assert!(
        s.contains("Ổ đầy 96%") && !s.contains("cảnh báo bốn"),
        "{s}"
    );
    let mut a = evil.clone();
    a["kind"] = json!("audit");
    let s = drive_status_with(&caller, "sd", &a).await;
    assert!(s.contains("1200 file, 5.0 GB"), "{s}");
    assert!(s.contains("- Media: 100 file, 4.0 GB"), "{s}");
    assert!(!s.contains("Other"), "{s}"); // chỉ 3 nhóm đầu
    let mut a = evil;
    a["kind"] = json!("duplicates");
    a["limit"] = json!(999);
    let s = drive_status_with(&caller, "sd", &a).await;
    assert!(
        s.starts_with("Có 4 nhóm file trùng (9 file), thu hồi được 3.0 MB."),
        "{s}"
    );
    assert!(s.contains("2. 3 file") && s.contains("Media/x.mp4"), "{s}");
    let calls = log.lock().unwrap();
    let sent: Vec<(&str, &Value)> = calls.iter().map(|c| (c.1.as_str(), &c.2)).collect();
    assert_eq!(
        sent,
        [
            ("ssd_status", &json!({})),
            ("ssd_audit", &json!({"compact": true})),
            ("ssd_find_duplicates", &json!({"limit": 3})), // 999 kẹp về 3
        ]
    );
}

#[tokio::test]
async fn drive_status_loi_tra_thong_bao_chung_va_kind_sai_khong_goi_server() {
    let log: CallLog = Arc::default();
    let caller = fake(log.clone(), Err("lỗi /secret/path".into()));
    let s = drive_status_with(&caller, "sd", &json!({"kind": "audit"})).await;
    assert!(!s.contains("secret"), "{s}");
    assert_eq!(log.lock().unwrap().len(), 1);
    let s = drive_status_with(&caller, "sd", &json!({"kind": "xoa_het"})).await;
    assert!(s.starts_with("Không xem được tình trạng ổ"), "{s}");
    assert_eq!(log.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn pha_1_luon_gui_co_chay_thu_va_khong_bao_gio_gui_khoa_cua_model() {
    for (action, reply_tool) in [("clean", "ssd_clean"), ("organize", "ssd_auto_organize")] {
        let log: CallLog = Arc::default();
        let caller = fake_server(log.clone());
        let store = PlanStore::new();
        // Model cố ép chạy thật và đổi phạm vi: tất cả phải bị bỏ qua.
        let args = json!({
            "action": action, "dry_run": false, "apply": true, "clean": true,
            "tier": 3, "path": "/", "root": "/", "sub_dir": "/", "subzone_projects": true
        });
        let out = dry_run_with(&caller, "sd", &store, &args).await;
        let calls = log.lock().unwrap();
        assert_eq!(calls.len(), 1, "{action}");
        assert_eq!(calls[0].1, reply_tool);
        assert!(!is_real(&calls[0].2), "{action}: {}", calls[0].2);
        let expected = if action == "clean" {
            json!({"dry_run": true})
        } else {
            json!({"apply": false})
        };
        assert_eq!(calls[0].2, expected);
        assert!(out.contains("chưa thay đổi gì"), "{out}");
        assert!(store.has_plan(if action == "clean" {
            TidyKind::Clean
        } else {
            TidyKind::Organize
        }));
    }
}

#[tokio::test]
async fn ke_hoach_chay_thu_rut_gon_so_dem_cung_vai_muc() {
    let caller = fake_server(Arc::default());
    let out = dry_run_with(&caller, "s", &PlanStore::new(), &json!({"action": "clean"})).await;
    assert!(
        out.starts_with("Chạy thử dọn file rác: 42 mục, hiện "),
        "{out}"
    );
    assert!(out.contains("Dự kiến giải phóng 50.0 MB"), "{out}");
    assert!(out.contains("Temp files: 30 mục"), "{out}");
    assert!(
        out.contains("ví dụ: logs/x.log") && !out.contains("logs/z.log"),
        "{out}"
    ); // 5 mẫu đầu
    let out = dry_run_with(
        &caller,
        "s",
        &PlanStore::new(),
        &json!({"action": "organize"}),
    )
    .await;
    assert!(
        out.starts_with("Chạy thử sắp xếp file: 7 mục, hiện 2 đầu:"),
        "{out}"
    );
    assert!(
        out.contains("chuyển tới /bia/gia/02_Media/b.jpg (02_Media)"),
        "{out}"
    );
}

#[tokio::test]
async fn chua_xac_nhan_thi_server_khong_nhan_loi_goi_chay_that() {
    let log: CallLog = Arc::default();
    let caller = fake_server(log.clone());
    let store = PlanStore::new();
    for action in ["clean", "organize"] {
        // Mọi cách model có thể đi: pha 1 với cờ ép, rồi đường thực thi pha 2.
        dry_run_with(
            &caller,
            "sd",
            &store,
            &json!({"action": action, "dry_run": false, "apply": true}),
        )
        .await;
    }
    let r = run_tidy_apply();
    assert_eq!(r.content.len(), 1);
    assert_eq!(
        serde_json::to_value(&r.content[0]).unwrap()["text"],
        NEEDS_CONFIRM_MSG
    );
    assert!(
        !log.lock().unwrap().iter().any(|c| is_real(&c.2)),
        "có lời gọi chạy thật khi chưa xác nhận"
    );
    assert_eq!(log.lock().unwrap().len(), 2); // chỉ hai lần chạy thử
}

#[tokio::test]
async fn co_xac_nhan_thi_dung_mot_loi_goi_that_cung_tham_so_ke_hoach() {
    for (kind, action) in [(TidyKind::Clean, "clean"), (TidyKind::Organize, "organize")] {
        let log: CallLog = Arc::default();
        let caller = fake_server(log.clone());
        let store = PlanStore::new();
        dry_run_with(&caller, "sd", &store, &json!({"action": action})).await;
        let msg = apply_with(
            &caller,
            "sd",
            &store,
            kind,
            UserConfirmation::granted_by_user(),
        )
        .await;
        assert!(msg.starts_with("Đã "), "{msg}");
        let calls = log.lock().unwrap();
        let real: Vec<_> = calls.iter().filter(|c| is_real(&c.2)).collect();
        assert_eq!(real.len(), 1, "{action}");
        assert_eq!(calls.len(), 2);
        assert_eq!(real[0].0, "sd");
        assert_eq!(real[0].1, kind.tool());
        // Cùng tham số của kế hoạch, chỉ cờ chạy thử đảo lại.
        let mut flipped = calls[0].2.clone();
        match kind {
            TidyKind::Clean => flipped["dry_run"] = json!(false),
            TidyKind::Organize => flipped["apply"] = json!(true),
        }
        assert_eq!(real[0].2, flipped);
        if kind == TidyKind::Clean {
            assert_eq!(real[0].2, json!({"dry_run": false}));
            assert!(real[0].2.get("apply").is_none()); // `apply` sẽ thắng `dry_run` ở server
        }
        // Thả guard trước khi gọi lại: `fake_server` và dòng đếm bên dưới đều khoá `log`,
        // giữ guard qua đó là tự khoá chết (Mutex của std không re-entrant).
        drop(calls);
        // Kế hoạch dùng một lần: xác nhận lần hai không gọi thêm.
        let again = apply_with(
            &caller,
            "sd",
            &store,
            kind,
            UserConfirmation::granted_by_user(),
        )
        .await;
        assert_eq!(again, NEEDS_DRY_RUN_MSG);
        assert_eq!(log.lock().unwrap().len(), 2);
    }
}

#[tokio::test]
async fn khong_co_duong_chay_that_neu_bo_qua_pha_1() {
    let log: CallLog = Arc::default();
    let caller = fake_server(log.clone());
    let store = PlanStore::new();
    let m = apply_with(
        &caller,
        "sd",
        &store,
        TidyKind::Clean,
        UserConfirmation::granted_by_user(),
    )
    .await;
    assert_eq!(m, NEEDS_DRY_RUN_MSG);
    // Pha 1 loại khác không mở khoá pha 2 của loại này.
    dry_run_with(&caller, "sd", &store, &json!({"action": "organize"})).await;
    let m = apply_with(
        &caller,
        "sd",
        &store,
        TidyKind::Clean,
        UserConfirmation::granted_by_user(),
    )
    .await;
    assert_eq!(m, NEEDS_DRY_RUN_MSG);
    assert!(!log.lock().unwrap().iter().any(|c| is_real(&c.2)));
}

#[tokio::test]
async fn pha_1_that_bai_hoac_server_khong_chay_thu_thi_khong_ghi_ke_hoach() {
    // Server (lạ) trả kết quả "đã chạy thật" cho lời gọi chạy thử → không được tin.
    let log: CallLog = Arc::default();
    let caller = fake(log.clone(), Ok(CLEAN_REAL.to_string()));
    let store = PlanStore::new();
    let out = dry_run_with(&caller, "sd", &store, &json!({"action": "clean"})).await;
    assert!(out.starts_with("Chưa chạy thử được"), "{out}");
    assert!(!store.has_plan(TidyKind::Clean));
    // Lỗi server, tham số thiếu.
    let caller = fake(log.clone(), Err("x".into()));
    dry_run_with(&caller, "sd", &store, &json!({"action": "clean"})).await;
    let before = log.lock().unwrap().len();
    let out = dry_run_with(&caller, "sd", &store, &json!({"action": "xoa_het"})).await;
    assert!(out.starts_with("Không chạy thử được"), "{out}");
    assert_eq!(log.lock().unwrap().len(), before);
    assert!(!store.has_plan(TidyKind::Clean));
}

#[tokio::test]
async fn find_file_khoa_pham_vi_bo_qua_path_va_root_cua_model() {
    let log: CallLog = Arc::default();
    let caller = fake(log.clone(), Ok(OK.to_string()));
    let args =
        json!({"query": "hoa don", "path": "/", "root": "/etc", "sub_dir": "..", "directory": "/"});
    find_file_with(&caller, "sd", &args).await;
    let calls = log.lock().unwrap();
    assert_eq!(
        calls[0].2,
        json!({"query": "hoa don", "limit": DEFAULT_LIMIT, "compact": true})
    );
}

#[tokio::test]
async fn ke_hoach_het_han_thi_phai_chay_thu_lai() {
    // Hạn 0 → mọi kế hoạch đều quá hạn: không gọi server, đòi chạy thử lại.
    let log: CallLog = Arc::default();
    let caller = fake_server(log.clone());
    let store = PlanStore::new();
    dry_run_with(&caller, "sd", &store, &json!({"action": "clean"})).await;
    assert!(store.has_plan(TidyKind::Clean));
    let m = apply_with_ttl(
        &caller,
        "sd",
        &store,
        TidyKind::Clean,
        UserConfirmation::granted_by_user(),
        Duration::ZERO,
    )
    .await;
    assert_eq!(m, NEEDS_DRY_RUN_MSG);
    assert!(!store.has_plan(TidyKind::Clean)); // kế hoạch hết hạn bị bỏ
    assert!(!log.lock().unwrap().iter().any(|c| is_real(&c.2)));

    // Còn hạn thì chạy thật được đúng một lần.
    dry_run_with(&caller, "sd", &store, &json!({"action": "clean"})).await;
    let m = apply_with_ttl(
        &caller,
        "sd",
        &store,
        TidyKind::Clean,
        UserConfirmation::granted_by_user(),
        Duration::from_secs(300),
    )
    .await;
    assert!(m.starts_with("Đã "), "{m}");
    assert_eq!(
        log.lock().unwrap().iter().filter(|c| is_real(&c.2)).count(),
        1
    );
}
