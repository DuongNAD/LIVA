//! N29: Lyra tìm file qua SmartDrive-OS (chỉ `ssd_search`). Không test nào cần
//! Python hay mạng: kết quả mẫu nằm ở `tests/fixtures/smart_drive/` (xem README ở
//! đó) và "server" là closure giả.

use liva_native_core::llm::prompt::chat_prompt::{
    MAX_TOOL_RESULT_CHARS, TOOL_RESULT_TRUNCATED_MARK,
};
use liva_native_core::mcp::client::parse_config;
use liva_native_core::smart_drive::{
    DEFAULT_LIMIT, MAX_LIMIT, MAX_PATH_CHARS, READ_ONLY_TOOLS, UNREACHABLE_MSG, find_file_tool,
    find_file_with, format_size, parse_args, parse_search, resolve_server, truncate_path,
};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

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
    assert_eq!(READ_ONLY_TOOLS, ["ssd_search"]);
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
