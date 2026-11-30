//! Lyra tìm file qua SmartDrive-OS (MCP stdio, **chỉ đọc**) — công cụ `find_file` (N29).
//!
//! Công cụ chỉ gọi **`ssd_search`** của SmartDrive-OS qua [`crate::mcp::client`];
//! tên server MCP lấy từ cấu hình MCP sẵn có (`mcp_config.json`), không có đường
//! dẫn nào bị hard-code. Kết quả thô KHÔNG đi tiếp tới LLM: lõi rút thành tối đa
//! [`MAX_LIMIT`] mục (đường dẫn, kích thước, nhóm), cắt theo ranh giới UTF-8 rồi
//! áp trần độ dài kết quả công cụ của N26 (`cap_tool_result`).
//!
//! `ssd_clean` và `ssd_auto_organize` (có tác dụng phá huỷ) **cố ý không có ở
//! đây**: [`READ_ONLY_TOOLS`] chỉ có `ssd_search`, và mọi lời gọi đi qua
//! [`call_read_only`]. Hai tool ghi đó cần xác nhận hai pha — việc sau.
//!
//! ## Dạng kết quả (đọc từ `smart_drive/mcp/server.py#handle_ssd_search`)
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
//! Server có mặt (và không `disabled`) trong cấu hình thì tool `find_file` xuất
//! hiện trong catalog; không có thì tool không xuất hiện.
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
use std::time::Duration;

/// Tên "server" ảo của tool trong catalog của vòng tool-calling.
pub const SERVER: &str = "smart_drive";
/// Tên tool Lyra thấy.
pub const TOOL_FIND_FILE: &str = "find_file";
/// Tool SmartDrive được phép gọi (chỉ đọc, `readOnlyHint: true` trong `server.py`).
pub const TOOL_SSD_SEARCH: &str = "ssd_search";
/// Danh sách trắng: mọi lời gọi đi qua [`call_read_only`] và bị chặn nếu ngoài đây.
pub const READ_ONLY_TOOLS: [&str; 1] = [TOOL_SSD_SEARCH];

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
