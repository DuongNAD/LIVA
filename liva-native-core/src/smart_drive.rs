//! Lyra tìm file, xem tình trạng ổ và dọn file qua SmartDrive-OS (MCP stdio) — N29.
//!
//! Công cụ cho model (server ảo [`SERVER`]; tên server MCP thật lấy từ
//! `mcp_config.json`, không hard-code đường dẫn):
//!
//! | Công cụ | Gọi server | Chính sách mặc định |
//! |---|---|---|
//! | `find_file` | `ssd_search` | tự chạy (chỉ đọc) |
//! | `drive_status` | `ssd_status` / `ssd_audit` / `ssd_find_duplicates` | tự chạy (chỉ đọc) |
//! | `tidy_drive` (pha 1) | `ssd_clean` với `dry_run=true`, hoặc `ssd_auto_organize` với `apply=false` | tự chạy (chỉ chạy thử) |
//! | `tidy_drive_apply` (pha 2) | cùng hai tool, chạy thật | **`ask`** |
//!
//! `drive_status` gộp ba tool đọc thành một công cụ (tham số `kind`) để catalog
//! không phình thêm hai mục — model nhỏ chọn công cụ kém đi khi danh sách dài.
//! Tương tự `tidy_drive` gộp dọn rác và sắp xếp (tham số `action`); chính sách
//! tính theo TÊN công cụ nên pha chạy thật buộc phải là công cụ riêng.
//!
//! Kết quả thô KHÔNG đi tiếp tới LLM: lõi rút thành số đếm cùng vài mục đầu, mỗi
//! mục cắt theo ranh giới UTF-8 rồi áp trần của N26 (`cap_tool_result`).
//!
//! ## Hai pha cho thao tác ghi
//!
//! - **Pha 1** ([`dry_run_with`]) luôn dựng tham số chạy thử từ hằng số, kiểm câu
//!   trả lời đúng là chạy thử, rồi mới ghi kế hoạch vào [`PlanStore`] (hạn
//!   [`PLAN_TTL`], dùng một lần).
//! - **Pha 2** ([`apply_with`]) cần cả kế hoạch chạy thử còn hạn lẫn một
//!   [`UserConfirmation`]; tham số chạy thật là của kế hoạch với cờ chạy thử đảo
//!   lại, không lấy gì từ model. Hiện **chưa có** đường để người dùng xác nhận
//!   (xem `tool_calling::PROPOSAL_ASK_TTL_MS`: lõi chưa nhận quyết định đồng ý),
//!   nên đường thực thi của công cụ ([`run_tidy_apply`]) chỉ trả
//!   [`NEEDS_CONFIRM_MSG`] và KHÔNG gọi server. [`apply_with`] sẵn để nối khi có
//!   cổng xác nhận.
//!
//! ## Khoá phạm vi
//!
//! Server tự quyết thư mục gốc đã đánh chỉ mục (`_resolve_safe_path`, cấu hình ở
//! phía SmartDrive-OS). LIVA **không bao giờ** chuyển tiếp `path`, `root`,
//! `sub_dir`, `directory`, `tier`, `clean`, `subzone_projects`, `apply`, `dry_run`
//! hay khoá lạ nào của model: tham số gửi đi dựng từ hằng số hoặc từ giá trị đã
//! kẹp (`query`, `limit`).
//!
//! ## Nguồn tham số (đã đọc, không đoán)
//!
//! Đọc từ `~/Documents/tool/smart-drive-os/smart_drive/mcp/server.py` (MIT):
//! - `handle_ssd_clean`: `dry_run` mặc định **true**; nếu có khoá `apply` thì
//!   `apply` thắng (`dry_run = not apply`), nên LIVA không bao giờ gửi `apply`
//!   cho tool này. Nhận thêm `sub_dir`/`directory`, `tier` (1–3): không gửi. Kết
//!   quả: `dry_run`, `detected_count`, `freed_bytes`, `deleted_count`,
//!   `quarantined_count`; khi chạy thử còn `breakdown_by_type`, `sample_preview`.
//! - `handle_ssd_auto_organize`: **không có `dry_run`**; chỉ `apply` (mặc định
//!   false), `clean`, `subzone_projects`. Chạy thử trả `status:"dry_run"`,
//!   `plan_count`, `actions[{src_path,dest_path,target_taxonomy}]`; chạy thật trả
//!   `status:"applied"` và `result`. LIVA không gửi `clean` (kéo theo xoá rác).
//! - `handle_ssd_status` (không tham số): `status`, `is_healthy`, `warnings`
//!   (cấu trúc `HealthReport` ở `core/sentinel.py`).
//! - `handle_ssd_audit`: `compact` (mặc định true), `sub_dir` (không gửi); kết quả
//!   `total_files`, `total_logical_bytes`, `total_slack_bytes`,
//!   `total_recoverable_slack`, `categories`.
//! - `handle_ssd_find_duplicates`: `limit` (1–100), `offset`, `min_size`, `sub_dir`;
//!   kết quả `duplicate_group_count`, `duplicate_file_count`,
//!   `total_reclaimable_bytes`, `duplicate_groups[{files,reclaimable_bytes}]`.
//!
//! Chưa đọc `core/purge_engine.py` và `core/classifier.py` (cờ chạy thử đã rõ ở
//! `server.py`). Chưa chạy với SmartDrive-OS thật.
//!
//! ## Dạng kết quả `ssd_search` (`handle_ssd_search`)
//!
//! Qua MCP, `ssd_search` trả một khối `text` là JSON gọn:
//! `{"query","total_count","offset","limit","returned","has_more","next_offset",
//! "elapsed_ms","matches":[{"path","size","cat"}],"truncated_to_token_limit"}`
//! (chế độ `compact`, mặc định). Khi chưa có cơ sở dữ liệu tìm kiếm, server trả
//! thêm khoá `error` cùng `matches` rỗng.
//!
//! ## Cấu hình
//!
//! | Biến | Ý nghĩa |
//! |---|---|
//! | `LIVA_SMARTDRIVE_MCP_SERVER` | tên server SmartDrive trong `mcp_config.json` (mặc định `smartdrive`) |
//!
//! Server có mặt (và không `disabled`) trong cấu hình thì các công cụ trên xuất
//! hiện trong catalog; không có thì không xuất hiện.
//!
//! ## Quyền riêng tư
//!
//! Đường dẫn file là dữ liệu cá nhân: log chỉ ghi số mục, không ghi đường dẫn
//! hay truy vấn; lỗi do server báo không được chép lại nguyên văn.

use crate::llm::prompt::chat_prompt::cap_tool_result;
use crate::mcp::client::{default_config_path, global_registry, load_config};
use crate::mcp::protocol::{CallToolRequest, CallToolResult, Tool, ToolContent};
use serde_json::{Value, json};
use std::future::Future;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Tên "server" ảo của tool trong catalog của vòng tool-calling.
pub const SERVER: &str = "smart_drive";
/// Tên tool Lyra thấy.
pub const TOOL_FIND_FILE: &str = "find_file";
/// Công cụ gộp ba tool đọc: tình trạng, kiểm kê, file trùng.
pub const TOOL_DRIVE_STATUS: &str = "drive_status";
/// Công cụ pha 1: chạy thử dọn rác / sắp xếp (không ghi).
pub const TOOL_TIDY: &str = "tidy_drive";
/// Công cụ pha 2: chạy thật (chính sách `ask`).
pub const TOOL_TIDY_APPLY: &str = "tidy_drive_apply";
/// Tool SmartDrive được phép gọi (chỉ đọc, `readOnlyHint: true` trong `server.py`).
pub const TOOL_SSD_SEARCH: &str = "ssd_search";
pub const TOOL_SSD_STATUS: &str = "ssd_status";
pub const TOOL_SSD_AUDIT: &str = "ssd_audit";
pub const TOOL_SSD_DUPLICATES: &str = "ssd_find_duplicates";
/// Tool SmartDrive có thể ghi/xoá: chỉ đi qua [`dry_run_with`] / [`apply_with`].
pub const TOOL_SSD_CLEAN: &str = "ssd_clean";
pub const TOOL_SSD_ORGANIZE: &str = "ssd_auto_organize";
/// Danh sách trắng: mọi lời gọi đi qua [`call_read_only`] và bị chặn nếu ngoài đây.
pub const READ_ONLY_TOOLS: [&str; 4] = [
    TOOL_SSD_SEARCH,
    TOOL_SSD_STATUS,
    TOOL_SSD_AUDIT,
    TOOL_SSD_DUPLICATES,
];
/// Công cụ của model tự chạy mặc định (đọc, hoặc chỉ chạy thử). `tidy_drive_apply`
/// cố ý vắng mặt.
pub const AUTO_TOOLS: [&str; 3] = [TOOL_FIND_FILE, TOOL_DRIVE_STATUS, TOOL_TIDY];
/// Tool ghi: chỉ gọi được qua đường hai pha.
pub const PLAN_TOOLS: [&str; 2] = [TOOL_SSD_CLEAN, TOOL_SSD_ORGANIZE];

/// Số mục tối đa hiện cho `drive_status` (nhóm, cảnh báo, danh mục).
pub const MAX_STATUS_ITEMS: usize = 3;
/// Số mục đầu của kế hoạch chạy thử đưa cho Lyra đọc.
pub const MAX_PLAN_ITEMS: usize = 5;
/// Hạn của kế hoạch chạy thử (bằng hạn câu hỏi `ask`): quá hạn thì phải chạy thử lại.
pub const PLAN_TTL: Duration = Duration::from_secs(300);
/// Pha 2 khi chưa được người dùng xác nhận: không gọi server.
pub const NEEDS_CONFIRM_MSG: &str = "Việc này sẽ thay đổi file thật nên cần chủ dự án xác nhận \
     kế hoạch chạy thử trước; chưa làm gì.";
/// Pha 2 khi chưa có kế hoạch chạy thử còn hạn.
pub const NEEDS_DRY_RUN_MSG: &str =
    "Chưa có kế hoạch chạy thử còn hạn nên chưa làm thật; hãy chạy thử trước.";

/// Số mục mặc định.
pub const DEFAULT_LIMIT: usize = 5;
/// Số mục tối đa (đặt trần dù model xin nhiều hơn).
pub const MAX_LIMIT: usize = 10;
/// Độ dài truy vấn tối đa, tính theo KÝ TỰ.
pub const MAX_QUERY_CHARS: usize = 200;
/// Độ dài đường dẫn tối đa trong kết quả, tính theo KÝ TỰ (giữ phần đuôi: tên file).
pub const MAX_PATH_CHARS: usize = 100;
/// Trần thời gian cho một lời gọi (gồm cả lúc nối server).
pub const CALL_TIMEOUT: Duration = Duration::from_secs(10);

/// Câu trả lời khi không nối được SmartDrive (server thiếu, lỗi, quá giờ).
pub const UNREACHABLE_MSG: &str = "Chưa nối được SmartDrive nên chưa tìm file được.";

const DEFAULT_SERVER_NAME: &str = "smartdrive";

// ── Cấu hình ────────────────────────────────────────────────────────────────

/// Tên server SmartDrive muốn dùng: `wanted` (đã cắt khoảng trắng) hoặc mặc định.
pub fn wanted_server_name(wanted: Option<&str>) -> String {
    wanted
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(DEFAULT_SERVER_NAME)
        .to_string()
}

/// Thuần: tool bật khi tên server nằm trong danh sách server của cấu hình.
pub fn resolve_server<S: AsRef<str>>(configured: &[S], wanted: Option<&str>) -> Option<String> {
    let name = wanted_server_name(wanted);
    configured
        .iter()
        .any(|c| c.as_ref() == name)
        .then_some(name)
}

/// Tên server SmartDrive nếu có trong cấu hình MCP hiện tại, ngược lại `None`
/// (tool tắt). Đọc lại file ở mỗi lần gọi, nên sửa cấu hình có hiệu lực ngay.
pub fn configured_server() -> Option<String> {
    let names: Vec<String> = load_config(&default_config_path())
        .ok()?
        .into_keys()
        .collect();
    resolve_server(
        &names,
        std::env::var("LIVA_SMARTDRIVE_MCP_SERVER").ok().as_deref(),
    )
}

/// Mô tả tool cho catalog của vòng tool-calling.
pub fn find_file_tool() -> Tool {
    Tool {
        name: TOOL_FIND_FILE.to_string(),
        description: "Tìm file trên ổ đĩa của người dùng theo tên hoặc từ khoá (chỉ đọc, \
                      chỉ trong thư mục đã đánh chỉ mục); trả về đường dẫn và kích thước."
            .to_string(),
        input_schema: serde_json::from_value(json!({
            "type": "object",
            "properties": {
                "query": { "type": "string", "description": "Tên file hoặc từ khoá cần tìm." },
                "limit": {
                    "type": "integer",
                    "description": "Số kết quả tối đa (mặc định 5, tối đa 10)."
                }
            },
            "required": ["query"]
        }))
        .unwrap_or_default(),
    }
}

// ── Tham số ─────────────────────────────────────────────────────────────────

/// Tham số đã chuẩn hoá của `find_file`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FindFileArgs {
    pub query: String,
    pub limit: usize,
}

/// Đọc tham số từ JSON của model: `query` bắt buộc (không rỗng), `limit` tuỳ chọn
/// và bị kẹp vào `1..=`[`MAX_LIMIT`].
pub fn parse_args(args: &Value) -> Result<FindFileArgs, String> {
    let query = args
        .get("query")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "thiếu tham số 'query' (chuỗi không rỗng)".to_string())?;
    let query: String = query
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(MAX_QUERY_CHARS)
        .collect();
    let limit = match args.get("limit") {
        None | Some(Value::Null) => DEFAULT_LIMIT,
        Some(v) => v
            .as_u64()
            .map(|n| n.clamp(1, MAX_LIMIT as u64) as usize)
            .ok_or_else(|| "'limit' phải là số nguyên dương".to_string())?,
    };
    Ok(FindFileArgs { query, limit })
}

// ── Phân tích và rút gọn ────────────────────────────────────────────────────

/// Một file khớp, đã rút gọn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileHit {
    pub path: String,
    pub size: Option<u64>,
    pub category: Option<String>,
}

/// Kết quả `ssd_search` đã rút gọn.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SearchDigest {
    /// Tổng số khớp theo server.
    pub total: u64,
    /// Tối đa `limit` mục đầu.
    pub hits: Vec<FileHit>,
}

/// Cắt đường dẫn theo KÝ TỰ (ranh giới UTF-8), giữ phần đuôi và thêm `…` ở đầu
/// nếu bị cắt; ký tự điều khiển đổi thành khoảng trắng.
pub fn truncate_path(p: &str) -> String {
    let cleaned: String = p
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let cleaned = cleaned.trim();
    let n = cleaned.chars().count();
    if n <= MAX_PATH_CHARS {
        return cleaned.to_string();
    }
    let tail: String = cleaned.chars().skip(n - (MAX_PATH_CHARS - 1)).collect();
    format!("…{tail}")
}

/// Kích thước dễ đọc: `512 B`, `1.5 KB`, `3.2 MB`, `1.0 GB`.
pub fn format_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    let b = bytes as f64;
    if bytes < 1024 {
        format!("{bytes} B")
    } else if b < KB * KB {
        format!("{:.1} KB", b / KB)
    } else if b < KB * KB * KB {
        format!("{:.1} MB", b / (KB * KB))
    } else {
        format!("{:.1} GB", b / (KB * KB * KB))
    }
}

/// Phân tích khối text JSON của `ssd_search` và rút còn tối đa `limit` mục.
///
/// Lỗi (không kèm nội dung server) nếu không phải JSON, thiếu `matches`, hoặc
/// server báo khoá `error`.
pub fn parse_search(text: &str, limit: usize) -> Result<SearchDigest, String> {
    let v: Value = serde_json::from_str(text.trim())
        .map_err(|_| "kết quả ssd_search không phải JSON".to_string())?;
    if v.get("error").is_some() {
        return Err("SmartDrive báo lỗi (có thể chưa đánh chỉ mục)".into());
    }
    let matches = v
        .get("matches")
        .and_then(Value::as_array)
        .ok_or_else(|| "không nhận ra định dạng kết quả ssd_search".to_string())?;
    let hits: Vec<FileHit> = matches
        .iter()
        .filter_map(|m| {
            let path = m.get("path").and_then(Value::as_str)?;
            Some(FileHit {
                path: truncate_path(path),
                size: m.get("size").and_then(Value::as_u64),
                category: m
                    .get("cat")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(|s| truncate_path(s).chars().take(30).collect()),
            })
        })
        .take(limit)
        .collect();
    let total = v
        .get("total_count")
        .and_then(Value::as_u64)
        .unwrap_or(hits.len() as u64)
        .max(hits.len() as u64);
    Ok(SearchDigest { total, hits })
}

/// Dựng văn bản đưa vào prompt (đã qua trần N26).
pub fn render(query: &str, d: &SearchDigest) -> String {
    if d.hits.is_empty() {
        return cap_tool_result(&format!("Không tìm thấy file nào khớp «{query}»."));
    }
    let mut out = format!(
        "Tìm thấy {} file khớp «{query}», hiện {} đầu:\n",
        d.total,
        d.hits.len()
    );
    for (i, h) in d.hits.iter().enumerate() {
        out.push_str(&format!("{}. {}", i + 1, h.path));
        let mut extra = Vec::new();
        if let Some(s) = h.size {
            extra.push(format_size(s));
        }
        if let Some(c) = &h.category {
            extra.push(c.clone());
        }
        if !extra.is_empty() {
            out.push_str(&format!(" ({})", extra.join(", ")));
        }
        out.push('\n');
    }
    cap_tool_result(out.trim_end())
}

// ── Gọi tool chỉ đọc ───────────────────────────────────────────────────────

/// Gọi một tool qua `caller`, chỉ khi nó nằm trong [`READ_ONLY_TOOLS`].
pub async fn call_read_only<C, Fut>(
    caller: &C,
    server: &str,
    tool: &str,
    args: Value,
) -> Result<String, String>
where
    C: Fn(String, String, Value) -> Fut,
    Fut: Future<Output = Result<String, String>>,
{
    if !READ_ONLY_TOOLS.contains(&tool) {
        return Err(format!("tool '{tool}' không nằm trong danh sách chỉ đọc"));
    }
    caller(server.to_string(), tool.to_string(), args).await
}

/// Caller thật: MCP client dùng chung của lõi, có trần thời gian. Lỗi do tool
/// báo không kèm nội dung (có thể chứa đường dẫn cá nhân).
pub async fn registry_caller(server: String, tool: String, args: Value) -> Result<String, String> {
    let registry = global_registry();
    let call = registry.call_tool(
        &server,
        CallToolRequest {
            name: tool,
            arguments: args,
        },
    );
    let res = tokio::time::timeout(CALL_TIMEOUT, call)
        .await
        .map_err(|_| format!("quá {} giây", CALL_TIMEOUT.as_secs()))??;
    if res.is_error {
        return Err("công cụ trả về lỗi".into());
    }
    let text: Vec<String> = res
        .content
        .into_iter()
        .filter_map(|c| match c {
            ToolContent::Text { text } => Some(text),
            _ => None,
        })
        .collect();
    Ok(text.join("\n"))
}

/// Chạy `find_file` với caller do người gọi đưa vào (test không cần Python/mạng).
///
/// Luôn trả về văn bản để đưa cho model: tham số sai → lời nhắc rõ; server
/// thiếu/lỗi/quá giờ → [`UNREACHABLE_MSG`]. Không bao giờ panic hay treo quá
/// [`CALL_TIMEOUT`] (do caller thật áp).
pub async fn find_file_with<C, Fut>(caller: &C, server: &str, args: &Value) -> String
where
    C: Fn(String, String, Value) -> Fut,
    Fut: Future<Output = Result<String, String>>,
{
    let parsed = match parse_args(args) {
        Ok(p) => p,
        Err(e) => return format!("Không tìm file được: {e}."),
    };
    let res = call_read_only(
        caller,
        server,
        TOOL_SSD_SEARCH,
        json!({ "query": parsed.query, "limit": parsed.limit, "compact": true }),
    )
    .await
    .and_then(|t| parse_search(&t, parsed.limit));
    match res {
        Ok(d) => {
            tracing::info!("smart_drive: {} mục", d.hits.len());
            render(&parsed.query, &d)
        }
        Err(e) => {
            tracing::warn!("smart_drive: không dùng được ssd_search: {e}");
            UNREACHABLE_MSG.to_string()
        }
    }
}

/// Chạy `find_file` bằng MCP client thật và cấu hình hiện tại.
pub async fn run_find_file(args: &Value) -> CallToolResult {
    let Some(server) = configured_server() else {
        return CallToolResult::success(UNREACHABLE_MSG);
    };
    CallToolResult::success(find_file_with(&registry_caller, &server, args).await)
}

// ── drive_status (chỉ đọc, gộp ssd_status / ssd_audit / ssd_find_duplicates) ─

/// Mô tả `drive_status` cho catalog.
pub fn drive_status_tool() -> Tool {
    Tool {
        name: TOOL_DRIVE_STATUS.to_string(),
        description: "Xem tình trạng ổ đĩa của người dùng (chỉ đọc): kind=status là sức khoẻ \
                      ổ, audit là kiểm kê dung lượng, duplicates là file trùng nhau."
            .to_string(),
        input_schema: serde_json::from_value(json!({
            "type": "object",
            "properties": {
                "kind": {
                    "type": "string",
                    "enum": ["status", "audit", "duplicates"],
                    "description": "Loại thông tin (mặc định status)."
                },
                "limit": {
                    "type": "integer",
                    "description": "Số mục tối đa hiện ra (mặc định và tối đa 3)."
                }
            }
        }))
        .unwrap_or_default(),
    }
}

/// Loại thông tin của `drive_status`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusKind {
    Status,
    Audit,
    Duplicates,
}

/// Đọc `kind` (mặc định `status`) và `limit` (kẹp `1..=`[`MAX_STATUS_ITEMS`]).
/// Mọi khoá khác (`path`, `root`, `sub_dir`…) bị bỏ qua.
pub fn parse_status_args(args: &Value) -> Result<(StatusKind, usize), String> {
    let kind = match args.get("kind") {
        None | Some(Value::Null) => StatusKind::Status,
        Some(v) => match v.as_str().map(str::trim) {
            Some("status") => StatusKind::Status,
            Some("audit") => StatusKind::Audit,
            Some("duplicates") => StatusKind::Duplicates,
            _ => return Err("'kind' phải là status, audit hoặc duplicates".into()),
        },
    };
    let limit = match args.get("limit") {
        None | Some(Value::Null) => MAX_STATUS_ITEMS,
        Some(v) => v
            .as_u64()
            .map(|n| n.clamp(1, MAX_STATUS_ITEMS as u64) as usize)
            .ok_or_else(|| "'limit' phải là số nguyên dương".to_string())?,
    };
    Ok((kind, limit))
}

/// Tool server và tham số gửi đi — chỉ gồm hằng số và `limit` đã kẹp.
pub fn status_request(kind: StatusKind, limit: usize) -> (&'static str, Value) {
    match kind {
        StatusKind::Status => (TOOL_SSD_STATUS, json!({})),
        StatusKind::Audit => (TOOL_SSD_AUDIT, json!({ "compact": true })),
        StatusKind::Duplicates => (TOOL_SSD_DUPLICATES, json!({ "limit": limit })),
    }
}

fn parse_json(text: &str, what: &str) -> Result<Value, String> {
    let v: Value =
        serde_json::from_str(text.trim()).map_err(|_| format!("kết quả {what} không phải JSON"))?;
    if !v.is_object() || v.get("error").is_some() {
        return Err(format!("{what} báo lỗi hoặc có định dạng lạ"));
    }
    Ok(v)
}

fn short(s: &str, max: usize) -> String {
    truncate_path(s).chars().take(max).collect()
}

/// Rút `ssd_status`: trạng thái, khoẻ hay không, tối đa `limit` cảnh báo.
pub fn digest_status(text: &str, limit: usize) -> Result<String, String> {
    let v = parse_json(text, "ssd_status")?;
    let status = v
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or("không rõ");
    let healthy = v.get("is_healthy").and_then(Value::as_bool);
    let mut out = format!(
        "Tình trạng ổ: {}{}.",
        short(status, 30),
        match healthy {
            Some(true) => " (khoẻ)",
            Some(false) => " (cần chú ý)",
            None => "",
        }
    );
    let warnings: Vec<&str> = v
        .get("warnings")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    if !warnings.is_empty() {
        out.push_str(&format!(" {} cảnh báo:", warnings.len()));
        for w in warnings.iter().take(limit) {
            out.push_str(&format!("\n- {}", short(w, MAX_PATH_CHARS)));
        }
    }
    Ok(out)
}

/// Rút `ssd_audit` (compact): tổng, hao hụt, `limit` nhóm lớn nhất theo dung lượng.
pub fn digest_audit(text: &str, limit: usize) -> Result<String, String> {
    let v = parse_json(text, "ssd_audit")?;
    let files = v
        .get("total_files")
        .and_then(Value::as_u64)
        .ok_or_else(|| "không nhận ra định dạng ssd_audit".to_string())?;
    let n = |k: &str| v.get(k).and_then(Value::as_u64).unwrap_or(0);
    let mut out = format!(
        "Kiểm kê: {files} file, {}; hao hụt cụm {} (thu hồi được {}).",
        format_size(n("total_logical_bytes")),
        format_size(n("total_slack_bytes")),
        format_size(n("total_recoverable_slack")),
    );
    let mut cats: Vec<(String, u64, u64)> = v
        .get("categories")
        .and_then(Value::as_object)
        .map(|o| {
            o.iter()
                .map(|(k, c)| {
                    (
                        short(k, 30),
                        c.get("file_count").and_then(Value::as_u64).unwrap_or(0),
                        c.get("nominal_bytes").and_then(Value::as_u64).unwrap_or(0),
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    cats.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(&b.0)));
    if !cats.is_empty() {
        out.push_str(" Nhóm lớn nhất:");
        for (name, count, bytes) in cats.into_iter().take(limit) {
            out.push_str(&format!("\n- {name}: {count} file, {}", format_size(bytes)));
        }
    }
    Ok(out)
}

/// Rút `ssd_find_duplicates`: số nhóm, số file, dung lượng thu hồi, `limit` nhóm đầu.
pub fn digest_duplicates(text: &str, limit: usize) -> Result<String, String> {
    let v = parse_json(text, "ssd_find_duplicates")?;
    let groups = v
        .get("duplicate_group_count")
        .and_then(Value::as_u64)
        .ok_or_else(|| "không nhận ra định dạng ssd_find_duplicates".to_string())?;
    let n = |k: &str| v.get(k).and_then(Value::as_u64).unwrap_or(0);
    if groups == 0 {
        return Ok("Không có file trùng nhau.".to_string());
    }
    let mut out = format!(
        "Có {groups} nhóm file trùng ({} file), thu hồi được {}.",
        n("duplicate_file_count"),
        format_size(n("total_reclaimable_bytes")),
    );
    let list = v
        .get("duplicate_groups")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for (i, g) in list.iter().take(limit).enumerate() {
        let files = g.get("files").and_then(Value::as_array);
        let count = files.map_or(0, Vec::len);
        let first = files
            .and_then(|f| f.first())
            .and_then(|f| f.as_str().or_else(|| f.get("path").and_then(Value::as_str)))
            .map(|p| short(p, MAX_PATH_CHARS))
            .unwrap_or_default();
        let rec = g
            .get("reclaimable_bytes")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        out.push_str(&format!(
            "\n{}. {count} file, thu hồi {}: {first}",
            i + 1,
            format_size(rec)
        ));
    }
    Ok(out)
}

/// Chạy `drive_status` với caller do người gọi đưa vào.
pub async fn drive_status_with<C, Fut>(caller: &C, server: &str, args: &Value) -> String
where
    C: Fn(String, String, Value) -> Fut,
    Fut: Future<Output = Result<String, String>>,
{
    let (kind, limit) = match parse_status_args(args) {
        Ok(p) => p,
        Err(e) => return format!("Không xem được tình trạng ổ: {e}."),
    };
    let (tool, params) = status_request(kind, limit);
    let res = call_read_only(caller, server, tool, params)
        .await
        .and_then(|t| match kind {
            StatusKind::Status => digest_status(&t, limit),
            StatusKind::Audit => digest_audit(&t, limit),
            StatusKind::Duplicates => digest_duplicates(&t, limit),
        });
    match res {
        Ok(text) => cap_tool_result(&text),
        Err(e) => {
            tracing::warn!("smart_drive: không dùng được {tool}: {e}");
            "Chưa nối được SmartDrive nên chưa xem được tình trạng ổ.".to_string()
        }
    }
}

/// Chạy `drive_status` bằng MCP client thật.
pub async fn run_drive_status(args: &Value) -> CallToolResult {
    let Some(server) = configured_server() else {
        return CallToolResult::success(UNREACHABLE_MSG);
    };
    CallToolResult::success(drive_status_with(&registry_caller, &server, args).await)
}

// ── tidy_drive: dọn file hai pha ─────────────────────────────────────────────

/// Mô tả pha 1 (chạy thử, không ghi).
pub fn tidy_drive_tool() -> Tool {
    Tool {
        name: TOOL_TIDY.to_string(),
        description: "Chạy thử việc dọn ổ đĩa, KHÔNG thay đổi file nào: action=clean là dọn \
                      file rác, organize là sắp xếp file vào đúng thư mục. Trả về kế hoạch \
                      để đọc cho chủ dự án."
            .to_string(),
        input_schema: tidy_schema(),
    }
}

/// Mô tả pha 2 (chạy thật; chính sách `ask`, cần xác nhận).
pub fn tidy_drive_apply_tool() -> Tool {
    Tool {
        name: TOOL_TIDY_APPLY.to_string(),
        description: "Dọn ổ đĩa thật theo kế hoạch vừa chạy thử (thay đổi file; chỉ làm khi \
                      chủ dự án đã xác nhận kế hoạch đó)."
            .to_string(),
        input_schema: tidy_schema(),
    }
}

fn tidy_schema() -> schemars::schema::RootSchema {
    serde_json::from_value(json!({
        "type": "object",
        "properties": {
            "action": {
                "type": "string",
                "enum": ["clean", "organize"],
                "description": "clean: dọn file rác; organize: sắp xếp file."
            }
        },
        "required": ["action"]
    }))
    .unwrap_or_default()
}

/// Việc dọn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TidyKind {
    Clean,
    Organize,
}

impl TidyKind {
    /// Tool SmartDrive tương ứng.
    pub fn tool(self) -> &'static str {
        match self {
            Self::Clean => TOOL_SSD_CLEAN,
            Self::Organize => TOOL_SSD_ORGANIZE,
        }
    }
}

/// Đọc `action` (bắt buộc). Mọi khoá khác bị bỏ qua.
pub fn parse_tidy_args(args: &Value) -> Result<TidyKind, String> {
    match args.get("action").and_then(Value::as_str).map(str::trim) {
        Some("clean") => Ok(TidyKind::Clean),
        Some("organize") => Ok(TidyKind::Organize),
        _ => Err("thiếu tham số 'action' (clean hoặc organize)".into()),
    }
}

/// Tham số gửi server. `real=false` là chạy thử. Chỉ có một cờ; không có đường
/// dẫn, `tier`, `clean`, `subzone_projects`. `ssd_clean` dùng `dry_run` (KHÔNG
/// gửi `apply` vì nó thắng `dry_run`); `ssd_auto_organize` chỉ có `apply`.
pub fn tidy_params(kind: TidyKind, real: bool) -> Value {
    match kind {
        TidyKind::Clean => json!({ "dry_run": !real }),
        TidyKind::Organize => json!({ "apply": real }),
    }
}

/// Tham số chạy thật suy từ tham số của kế hoạch chạy thử: chỉ đảo cờ.
fn real_params_from_plan(kind: TidyKind, dry: &Value) -> Value {
    let mut p = dry.clone();
    if let Some(o) = p.as_object_mut() {
        match kind {
            TidyKind::Clean => o.insert("dry_run".into(), json!(false)),
            TidyKind::Organize => o.insert("apply".into(), json!(true)),
        };
    }
    p
}

/// Kế hoạch chạy thử đã rút gọn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanDigest {
    /// Số mục server định xử lý.
    pub count: u64,
    /// Vài dòng đầu (đã cắt ngắn).
    pub lines: Vec<String>,
}

/// Phân tích kết quả chạy thử. Lỗi nếu server KHÔNG báo đây là chạy thử — khi đó
/// không ghi kế hoạch nào.
pub fn parse_plan(kind: TidyKind, text: &str) -> Result<PlanDigest, String> {
    let v = parse_json(text, kind.tool())?;
    match kind {
        TidyKind::Clean => {
            if v.get("dry_run").and_then(Value::as_bool) != Some(true) {
                return Err("server không xác nhận đây là chạy thử".into());
            }
            let count = v
                .get("detected_count")
                .and_then(Value::as_u64)
                .ok_or_else(|| "không nhận ra định dạng ssd_clean".to_string())?;
            let mut lines = Vec::new();
            if let Some(b) = v.get("freed_bytes").and_then(Value::as_u64) {
                lines.push(format!("Dự kiến giải phóng {}", format_size(b)));
            }
            if let Some(o) = v.get("breakdown_by_type").and_then(Value::as_object) {
                let mut kinds: Vec<(String, u64)> = o
                    .iter()
                    .map(|(k, n)| (short(k, 30), n.as_u64().unwrap_or(0)))
                    .collect();
                kinds.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
                for (k, n) in kinds.into_iter().take(MAX_STATUS_ITEMS) {
                    lines.push(format!("{k}: {n} mục"));
                }
            }
            if let Some(a) = v.get("sample_preview").and_then(Value::as_array) {
                for p in a.iter().filter_map(Value::as_str).take(MAX_PLAN_ITEMS) {
                    lines.push(format!("ví dụ: {}", short(p, MAX_PATH_CHARS)));
                }
            }
            Ok(PlanDigest { count, lines })
        }
        TidyKind::Organize => {
            if v.get("status").and_then(Value::as_str) != Some("dry_run") {
                return Err("server không xác nhận đây là chạy thử".into());
            }
            let count = v
                .get("plan_count")
                .and_then(Value::as_u64)
                .ok_or_else(|| "không nhận ra định dạng ssd_auto_organize".to_string())?;
            let lines = v
                .get("actions")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|x| {
                            let dest = x.get("dest_path").and_then(Value::as_str)?;
                            let zone = x
                                .get("target_taxonomy")
                                .and_then(Value::as_str)
                                .map(|z| format!(" ({})", short(z, 30)))
                                .unwrap_or_default();
                            Some(format!("chuyển tới {}{zone}", short(dest, MAX_PATH_CHARS)))
                        })
                        .take(MAX_PLAN_ITEMS)
                        .collect()
                })
                .unwrap_or_default();
            Ok(PlanDigest { count, lines })
        }
    }
}

fn render_plan(kind: TidyKind, d: &PlanDigest) -> String {
    let what = match kind {
        TidyKind::Clean => "dọn file rác",
        TidyKind::Organize => "sắp xếp file",
    };
    if d.count == 0 {
        return format!("Chạy thử {what}: không có gì cần làm.");
    }
    let mut out = format!(
        "Chạy thử {what}: {} mục, hiện {} đầu:",
        d.count,
        d.lines.len()
    );
    for l in &d.lines {
        out.push_str(&format!("\n- {l}"));
    }
    out.push_str(
        "\nĐây mới là kế hoạch chạy thử, chưa thay đổi gì; làm thật cần chủ dự án xác nhận.",
    );
    cap_tool_result(&out)
}

/// Kết quả chạy thật đã rút gọn; lỗi nếu server không báo đã chạy thật.
fn digest_applied(kind: TidyKind, text: &str) -> Result<String, String> {
    let v = parse_json(text, kind.tool())?;
    let n = |k: &str| v.get(k).and_then(Value::as_u64).unwrap_or(0);
    match kind {
        TidyKind::Clean => {
            if v.get("dry_run").and_then(Value::as_bool) != Some(false) {
                return Err("server không báo đã chạy thật".into());
            }
            Ok(format!(
                "Đã dọn: xoá {} mục, cách ly {} mục, giải phóng {}.",
                n("deleted_count"),
                n("quarantined_count"),
                format_size(n("freed_bytes"))
            ))
        }
        TidyKind::Organize => {
            if v.get("status").and_then(Value::as_str) != Some("applied") {
                return Err("server không báo đã chạy thật".into());
            }
            let moved = v
                .get("result")
                .and_then(|r| r.get("moved"))
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
            Ok(format!("Đã sắp xếp: chuyển {moved} mục."))
        }
    }
}

struct Plan {
    kind: TidyKind,
    /// Tham số của lần chạy thử.
    params: Value,
    at: Instant,
}

/// Kho kế hoạch chạy thử: mỗi loại việc một kế hoạch, dùng một lần, có hạn.
pub struct PlanStore {
    plans: Mutex<Vec<Plan>>,
}

impl Default for PlanStore {
    fn default() -> Self {
        Self::new()
    }
}

impl PlanStore {
    pub const fn new() -> Self {
        Self {
            plans: Mutex::new(Vec::new()),
        }
    }

    fn put(&self, kind: TidyKind, params: Value) {
        let mut g = self.plans.lock().unwrap_or_else(|e| e.into_inner());
        g.retain(|p| p.kind != kind);
        g.push(Plan {
            kind,
            params,
            at: Instant::now(),
        });
    }

    /// Lấy và xoá kế hoạch; `None` nếu chưa có hoặc đã quá `ttl`.
    fn take(&self, kind: TidyKind, ttl: Duration) -> Option<Plan> {
        let mut g = self.plans.lock().unwrap_or_else(|e| e.into_inner());
        let i = g.iter().position(|p| p.kind == kind)?;
        let plan = g.remove(i);
        (plan.at.elapsed() < ttl).then_some(plan)
    }

    fn clear(&self, kind: TidyKind) {
        let mut g = self.plans.lock().unwrap_or_else(|e| e.into_inner());
        g.retain(|p| p.kind != kind);
    }

    /// Có kế hoạch (kể cả đã quá hạn) cho `kind` không — dùng cho test/chẩn đoán.
    pub fn has_plan(&self, kind: TidyKind) -> bool {
        let g = self.plans.lock().unwrap_or_else(|e| e.into_inner());
        g.iter().any(|p| p.kind == kind)
    }
}

/// Kho dùng chung của tiến trình cho đường thực thi thật.
static PLANS: PlanStore = PlanStore::new();

/// Bằng chứng người dùng đã xác nhận kế hoạch vừa chạy thử. Chỉ tạo được bằng
/// [`UserConfirmation::granted_by_user`]; model không có đường nào tạo nó (tham
/// số công cụ chỉ là JSON). Gọi hàm này CHỈ ở đường xử lý quyết định "đồng ý" của
/// người dùng (N13e `record_ask_decision`), nơi hiện chưa tồn tại.
#[derive(Debug)]
pub struct UserConfirmation(());

impl UserConfirmation {
    pub fn granted_by_user() -> Self {
        Self(())
    }
}

/// Gọi tool ghi qua `caller`, chỉ khi nó nằm trong [`PLAN_TOOLS`].
async fn call_plan_tool<C, Fut>(
    caller: &C,
    server: &str,
    tool: &str,
    args: Value,
) -> Result<String, String>
where
    C: Fn(String, String, Value) -> Fut,
    Fut: Future<Output = Result<String, String>>,
{
    if !PLAN_TOOLS.contains(&tool) {
        return Err(format!("tool '{tool}' không nằm trong danh sách hai pha"));
    }
    caller(server.to_string(), tool.to_string(), args).await
}

/// **Pha 1**: chạy thử. Luôn gửi cờ chạy thử (dựng từ hằng số), kiểm server đúng là
/// chạy thử, rồi ghi kế hoạch vào `store` cho pha 2.
pub async fn dry_run_with<C, Fut>(
    caller: &C,
    server: &str,
    store: &PlanStore,
    args: &Value,
) -> String
where
    C: Fn(String, String, Value) -> Fut,
    Fut: Future<Output = Result<String, String>>,
{
    let kind = match parse_tidy_args(args) {
        Ok(k) => k,
        Err(e) => return format!("Không chạy thử được: {e}."),
    };
    let params = tidy_params(kind, false);
    let res = call_plan_tool(caller, server, kind.tool(), params.clone())
        .await
        .and_then(|t| parse_plan(kind, &t));
    match res {
        Ok(d) => {
            tracing::info!("smart_drive: chạy thử {} mục", d.count);
            if d.count > 0 {
                store.put(kind, params);
            } else {
                store.clear(kind);
            }
            render_plan(kind, &d)
        }
        Err(e) => {
            store.clear(kind);
            tracing::warn!("smart_drive: chạy thử thất bại: {e}");
            "Chưa chạy thử được qua SmartDrive nên chưa có kế hoạch.".to_string()
        }
    }
}

/// **Pha 2**: chạy thật. Cần kế hoạch chạy thử còn hạn trong `store` (dùng một
/// lần) và [`UserConfirmation`]. Tham số = của kế hoạch, chỉ đảo cờ chạy thử.
pub async fn apply_with<C, Fut>(
    caller: &C,
    server: &str,
    store: &PlanStore,
    kind: TidyKind,
    confirmation: UserConfirmation,
) -> String
where
    C: Fn(String, String, Value) -> Fut,
    Fut: Future<Output = Result<String, String>>,
{
    apply_with_ttl(caller, server, store, kind, confirmation, PLAN_TTL).await
}

/// Như [`apply_with`] nhưng cho chọn hạn của kế hoạch (để test luật hết hạn).
pub async fn apply_with_ttl<C, Fut>(
    caller: &C,
    server: &str,
    store: &PlanStore,
    kind: TidyKind,
    _confirmation: UserConfirmation,
    ttl: Duration,
) -> String
where
    C: Fn(String, String, Value) -> Fut,
    Fut: Future<Output = Result<String, String>>,
{
    let Some(plan) = store.take(kind, ttl) else {
        return NEEDS_DRY_RUN_MSG.to_string();
    };
    let params = real_params_from_plan(kind, &plan.params);
    match call_plan_tool(caller, server, kind.tool(), params)
        .await
        .and_then(|t| digest_applied(kind, &t))
    {
        Ok(msg) => msg,
        Err(e) => {
            tracing::warn!("smart_drive: chạy thật thất bại: {e}");
            "Chạy thật qua SmartDrive không thành công; hãy kiểm tra ổ rồi chạy thử lại."
                .to_string()
        }
    }
}

/// Đường thực thi của `tidy_drive` (pha 1) bằng MCP client thật.
pub async fn run_tidy(args: &Value) -> CallToolResult {
    let Some(server) = configured_server() else {
        return CallToolResult::success(UNREACHABLE_MSG);
    };
    CallToolResult::success(dry_run_with(&registry_caller, &server, &PLANS, args).await)
}

/// Đường thực thi của `tidy_drive_apply` (pha 2). Lõi chưa có cổng để người dùng
/// xác nhận, nên đường này **không gọi server**; chỉ trả [`NEEDS_CONFIRM_MSG`].
pub fn run_tidy_apply() -> CallToolResult {
    CallToolResult::success(NEEDS_CONFIRM_MSG)
}
