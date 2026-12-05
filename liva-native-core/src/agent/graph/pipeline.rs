use super::StateGraph;
use super::complexity::{DoKho, phan_loai_do_kho_with_embedder};
use super::heard_reply::{SpokenTracker, interrupted_turn_recovery, partial_reply_for_ledger};
use super::intent::{Intent, route_intent};
use super::memory_scope::{ConversationMemoryScope, persist_turn_scoped, recall_context_scoped};
use crate::AppState;
use crate::agent::state::AgentState;
use serde_json::json;
use std::sync::Arc;
use tokio::sync::mpsc;

const LLM_STREAM_ABORT_PREFIX: &str = "LLM stream aborted";
const LLM_TTS_BACKPRESSURE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);

fn session_abort_error(tracker: Option<&SpokenTracker>) -> String {
    let reason = if tracker.is_some_and(SpokenTracker::is_barge_in_cancel) {
        "barge_in"
    } else {
        "session cancelled"
    };
    format!("{LLM_STREAM_ABORT_PREFIX}: {reason}")
}

pub async fn send_llm_chunk_if_current(
    tx: &mpsc::Sender<String>,
    active_session_id: &std::sync::atomic::AtomicU64,
    session_id: u64,
    chunk: &str,
    timeout: std::time::Duration,
) -> Result<(), String> {
    send_llm_chunk_if_current_with_tracker(tx, active_session_id, session_id, chunk, timeout, None)
        .await
}

async fn send_llm_chunk_if_current_with_tracker(
    tx: &mpsc::Sender<String>,
    active_session_id: &std::sync::atomic::AtomicU64,
    session_id: u64,
    chunk: &str,
    timeout: std::time::Duration,
    tracker: Option<&SpokenTracker>,
) -> Result<(), String> {
    if active_session_id.load(std::sync::atomic::Ordering::SeqCst) != session_id {
        return Err(session_abort_error(tracker));
    }
    if chunk.is_empty() {
        return Ok(());
    }

    let deadline = std::time::Instant::now() + timeout;

    loop {
        if active_session_id.load(std::sync::atomic::Ordering::SeqCst) != session_id {
            return Err(session_abort_error(tracker));
        }
        match tx.try_reserve() {
            Ok(permit) => {
                if active_session_id.load(std::sync::atomic::Ordering::SeqCst) != session_id {
                    return Err(session_abort_error(tracker));
                }
                permit.send(chunk.to_string());
                return Ok(());
            }
            Err(mpsc::error::TrySendError::Full(_)) => {
                let now = std::time::Instant::now();
                if now >= deadline {
                    return Err(format!(
                        "{LLM_STREAM_ABORT_PREFIX}: TTS chunk queue remained full for {} ms",
                        timeout.as_millis(),
                    ));
                }
                tokio::time::sleep(
                    deadline
                        .saturating_duration_since(now)
                        .min(std::time::Duration::from_millis(1)),
                )
                .await;
            }
            Err(mpsc::error::TrySendError::Closed(_)) => {
                return Err(format!(
                    "{LLM_STREAM_ABORT_PREFIX}: TTS chunk receiver closed",
                ));
            }
        }
    }
}

/// Phần đã nghe của lượt, đã cắt độ dài và mã hoá, để ghi `partial_reply`.
fn heard_partial_reply(
    tracker: &SpokenTracker,
    crypto: &crate::crypto::EncryptionEngine,
) -> Option<String> {
    let heard = tracker.heard_reply()?;
    let text = heard.message.get("content")?.as_str()?;
    partial_reply_for_ledger(crypto, text)
}

pub fn finish_streamed_completion(
    text: String,
    stream_error: Option<String>,
    active_session_id: &std::sync::atomic::AtomicU64,
    session_id: u64,
) -> Result<String, String> {
    finish_streamed_completion_with_tracker(text, stream_error, active_session_id, session_id, None)
}

fn finish_streamed_completion_with_tracker(
    text: String,
    stream_error: Option<String>,
    active_session_id: &std::sync::atomic::AtomicU64,
    session_id: u64,
    tracker: Option<&SpokenTracker>,
) -> Result<String, String> {
    if let Some(error) = stream_error {
        return Err(error);
    }
    if active_session_id.load(std::sync::atomic::Ordering::SeqCst) != session_id {
        return Err(session_abort_error(tracker));
    }
    Ok(text)
}

/// Áp `ExecPolicy` của tool mà LLM đã chọn và trả tên nút kế tiếp.
///
/// `Auto` → chạy qua `mcp_tool_exec`. `ProposeOnly` (ask) → ghi câu "hỏi" của
/// sổ sự kiện gắn `turn_id`, đưa đề xuất vào hội thoại, KHÔNG chạy; lõi chưa có
/// đường để người dùng chấp nhận/từ chối đề xuất tool nên câu hỏi được đóng
/// bằng `expired` khi quá hạn. `Block` → không chạy.
pub(crate) async fn ap_dung_chinh_sach_tool(
    ss: &AppState,
    turn_id: &str,
    state: &mut AgentState,
    call: crate::llm::tool_calling::ResolvedCall,
) -> String {
    match call.policy {
        crate::llm::ExecPolicy::Auto => {
            state.context.insert(
                "mcp_call".to_string(),
                json!({
                    "server": call.server,
                    "name": call.name,
                    "arguments": call.arguments,
                }),
            );
            "mcp_tool_exec".to_string()
        }
        crate::llm::ExecPolicy::ProposeOnly => {
            crate::llm::tool_calling::record_ask_event(&ss.db, turn_id, &call).await;
            state.messages.push(json!({
                "role": "tool",
                "content": crate::llm::prompt::chat_prompt::cap_tool_result(&call.proposal_text()),
            }));
            "chat_completion".to_string()
        }
        crate::llm::ExecPolicy::Block => "chat_completion".to_string(),
    }
}

pub fn build_pipeline_graph(
    state_shared: Arc<AppState>,
    memory_scope: ConversationMemoryScope,
    llm_chunk_tx: mpsc::Sender<String>,
    tool_event_tx: Option<mpsc::Sender<String>>,
    session_id: u64,
    active_session_id: Arc<std::sync::atomic::AtomicU64>,
) -> StateGraph {
    // Bộ ghi rỗng không ai điền ⇒ k = 0 ⇒ lượt bị huỷ không thêm tin nào,
    // đúng hành vi trước N23.
    build_pipeline_graph_with_tracker(
        state_shared,
        memory_scope,
        llm_chunk_tx,
        tool_event_tx,
        session_id,
        active_session_id,
        SpokenTracker::new(),
    )
}

/// Như [`build_pipeline_graph`] nhưng nhận bộ ghi mệnh đề đã nghe. Nơi phát
/// (đường thoại) điền `tracker`; khi `chat_completion` bị huỷ mà người dùng đã
/// nghe k >= 1 mệnh đề, checkpoint có tin `assistant` gồm đúng k mệnh đề và
/// `turn_ledger.partial_reply` có giá trị (đã cắt, đã mã hoá).
pub fn build_pipeline_graph_with_tracker(
    state_shared: Arc<AppState>,
    memory_scope: ConversationMemoryScope,
    llm_chunk_tx: mpsc::Sender<String>,
    tool_event_tx: Option<mpsc::Sender<String>>,
    session_id: u64,
    active_session_id: Arc<std::sync::atomic::AtomicU64>,
    tracker: SpokenTracker,
) -> StateGraph {
    let mut graph = StateGraph::new();
    graph.set_error_recovery(interrupted_turn_recovery(tracker.clone()));

    let ss1 = Arc::clone(&state_shared);
    let tx1 = llm_chunk_tx.clone();
    let as1 = Arc::clone(&active_session_id);
    graph.add_node("router", move |mut state: AgentState| {
        let ss = Arc::clone(&ss1);
        let _tx = tx1.clone();
        let _as = Arc::clone(&as1);
        async move {
            let last_msg = state.messages.last().ok_or("No messages in state")?;
            let text = last_msg
                .get("content")
                .and_then(|c| c.as_str())
                .unwrap_or("")
                .to_string();

            // Mã lượt cấp ngay từ router (luôn ghi đè: state có thể sống qua
            // nhiều lượt) để sự kiện hỏi/quyết định của các nút trước
            // `chat_completion` gắn đúng lượt; `chat_completion` dùng lại mã này.
            state.context.insert(
                "turn_id".to_string(),
                json!(super::turn_record::next_turn_id()),
            );
            let turn_id_ctx = state
                .context
                .get("turn_id")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();

            match route_intent(&text) {
                Intent::Vision => {
                    state.current_node = "vision".to_string();
                }
                Intent::Weather { location } => {
                    state.context.insert(
                        "mcp_call".to_string(),
                        json!({
                            "server": crate::llm::tool_calling::NATIVE_SERVER,
                            "name": "get_weather",
                            "arguments": { "location": location },
                        }),
                    );
                    state.current_node = "mcp_tool_exec".to_string();
                }
                Intent::SmartHome { device, action } => {
                    state.context.insert("device".to_string(), json!(device));
                    state.context.insert("action".to_string(), json!(action));
                    state.current_node = "tool_exec".to_string();
                }
                Intent::SendMessage {
                    recipient,
                    body,
                    platform,
                } => {
                    state
                        .context
                        .insert("message_to".to_string(), json!(recipient));
                    state
                        .context
                        .insert("message_text".to_string(), json!(body));
                    if let Some(platform) = platform {
                        state
                            .context
                            .insert("message_platform".to_string(), json!(platform));
                    } else {
                        state.context.remove("message_platform");
                    }
                    state.current_node = "message_draft".to_string();
                }
                // Đi qua ĐÚNG đường `mcp_call` mà nhánh LLM dùng, thay vì dựng
                // một nhánh thực thi riêng: hai đường tới cùng một tool phải cho
                // cùng một câu trả lời cho người dùng. Đây là bài học đã ghi ở
                // `control_smarthome` — nếu tách đường, "hai đường khớp nhau"
                // chỉ còn đúng ở tên tool mà sai ở thứ người dùng nghe được.
                Intent::OsControl { tool, action } => {
                    state.context.insert(
                        "mcp_call".to_string(),
                        json!({
                            "server": crate::llm::tool_calling::NATIVE_SERVER,
                            "name": tool,
                            "arguments": { "action": action },
                        }),
                    );
                    state.current_node = "mcp_tool_exec".to_string();
                }
                // G1 — đường nhanh không nhận ra gì, thử để LLM chọn tool từ
                // schema thật. `route_intent` đi TRƯỚC là cố ý: nó không tốn
                // token nào và đã xử lý đúng cách nói tiếng Việt ("bật đèn giúp
                // mình"), nên nó cũng chính là fallback khi vòng LLM không đọc
                // được output. Tắt theo mặc định — xem `tool_calling::enabled`.
                Intent::Chat => {
                    let embedder_ref = ss
                        .embedder
                        .as_deref()
                        .map(|e| e as &dyn crate::llm::tool_calling::ToolEmbedder);
                    let do_kho = phan_loai_do_kho_with_embedder(&text, embedder_ref);
                    let co_expert =
                        crate::paths::configured_expert_model_path().is_some_and(|p| p.exists());
                    let goi_y_expert = matches!(do_kho, DoKho::Kho) && co_expert;

                    state.context.insert(
                        "do_kho".to_string(),
                        json!(match do_kho {
                            DoKho::Thuong => "thuong",
                            DoKho::Kho => "kho",
                        }),
                    );
                    state
                        .context
                        .insert("goi_y_expert".to_string(), json!(goi_y_expert));

                    state.current_node =
                        match crate::llm::tool_calling::select_tool(&ss, &text).await {
                            Some(call) => {
                                ap_dung_chinh_sach_tool(&ss, &turn_id_ctx, &mut state, call).await
                            }
                            None => "chat_completion".to_string(),
                        };
                }
            }

            Ok(state)
        }
    });

    // G1 — chạy tool MCP mà LLM đã chọn. Tách khỏi `tool_exec` (đường
    // smart-home theo từ khoá) vì hai nhánh có ranh giới tin cậy khác nhau:
    // nhánh này nhận tên tool + tham số do LLM sinh, nên `execute_call` kiểm lại
    // allowlist một lần nữa ngay trước khi chạy.
    let ss_mcp = Arc::clone(&state_shared);
    let tx_mcp = tool_event_tx;
    graph.add_node("mcp_tool_exec", move |mut state: AgentState| {
        let ss = Arc::clone(&ss_mcp);
        let tx = tx_mcp.clone();
        async move {
            let goi = state
                .context
                .get("mcp_call")
                .cloned()
                .ok_or("mcp_call missing in context")?;
            let call = crate::llm::tool_calling::ResolvedCall {
                server: goi["server"].as_str().unwrap_or_default().to_string(),
                name: goi["name"].as_str().unwrap_or_default().to_string(),
                arguments: goi["arguments"].clone(),
                policy: crate::llm::ExecPolicy::Auto,
            };

            let noi_dung = match crate::llm::tool_calling::execute_call(&ss, &call, tx.as_ref())
                .await
            {
                Ok(res) => {
                    let text = res
                        .content
                        .iter()
                        .filter_map(|c| match c {
                            crate::mcp::protocol::ToolContent::Text { text } => Some(text.as_str()),
                            _ => None,
                        })
                        .collect::<Vec<_>>()
                        .join("\n");
                    if res.is_error {
                        format!("Công cụ {} báo lỗi: {text}", call.qualified())
                    } else if text.is_empty() {
                        format!(
                            "Công cụ {} chạy xong, không trả về văn bản.",
                            call.qualified()
                        )
                    } else {
                        text
                    }
                }
                // Báo trung thực là KHÔNG chạy được, không im lặng bỏ qua.
                Err(e) => format!("Không chạy được công cụ {}: {e}", call.qualified()),
            };

            state.messages.push(json!({
                "role": "tool",
                "content": crate::llm::prompt::chat_prompt::cap_tool_result(&noi_dung)
            }));
            state.current_node = "chat_completion".to_string();
            Ok(state)
        }
    });

    // Nhắn tin: nút này **không gửi gì**. Nó gọi đúng lệnh `message:draft` mà UI
    // gọi — cùng một đường, nên hai lối vào không thể lệch nhau — rồi đẩy kết
    // quả vào hội thoại dưới vai `tool` để `chat_completion` nói lại cho người
    // dùng nghe. Việc gửi chỉ xảy ra khi người dùng bấm xác nhận, tức một lệnh
    // `message:confirm` riêng do UI phát.
    let ss_msg = Arc::clone(&state_shared);
    graph.add_node("message_draft", move |mut state: AgentState| {
        let ss = Arc::clone(&ss_msg);
        async move {
            let to = state
                .context
                .get("message_to")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            let text = state
                .context
                .get("message_text")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            let platform = state
                .context
                .get("message_platform")
                .and_then(|v| v.as_str())
                .map(str::to_string);

            let noi_dung = if text.trim().is_empty() {
                // Không có nội dung thì hỏi lại, KHÔNG dựng bản nháp rỗng.
                format!(
                    "Người dùng muốn nhắn tin cho '{to}' nhưng chưa nói nội dung. \
                     Hãy hỏi lại họ muốn nhắn gì."
                )
            } else {
                let mut payload = match platform {
                    Some(platform) => json!({ "to": to, "text": text, "platform": platform }),
                    None => json!({ "to": to, "text": text }),
                };
                // Gắn mã lượt để sổ sự kiện nối câu hỏi xác nhận về đúng lượt.
                if let Some(turn_id) = state.context.get("turn_id").and_then(|v| v.as_str()) {
                    payload["turnId"] = json!(turn_id);
                }
                match crate::commands::messaging::handle(ss, "message:draft", payload).await {
                    Ok(v) if v.get("needsConfirm").and_then(|b| b.as_bool()) == Some(true) => {
                        format!(
                            "Đã soạn tin cho {} — nội dung: \"{}\". \
                             CHƯA gửi. Hãy báo người dùng đọc lại và bấm xác nhận.",
                            v.pointer("/draft/display_name")
                                .and_then(|s| s.as_str())
                                .unwrap_or(&to),
                            v.pointer("/draft/text")
                                .and_then(|s| s.as_str())
                                .unwrap_or(&text)
                        )
                    }
                    Ok(v) if v.get("ambiguous").and_then(|b| b.as_bool()) == Some(true) => format!(
                        "Có nhiều người tên '{to}' trong danh bạ. Hãy hỏi người dùng \
                         muốn nhắn cho ai."
                    ),
                    Ok(_) => format!(
                        "Chưa có ai tên '{to}' trong danh bạ, nên chưa nhắn được. \
                         Hãy báo người dùng thêm liên hệ này trước."
                    ),
                    Err(e) => format!("Không soạn được tin cho '{to}': {e}"),
                }
            };

            state.messages.push(json!({
                "role": "tool",
                "content": crate::llm::prompt::chat_prompt::cap_tool_result(&noi_dung)
            }));
            state.current_node = "chat_completion".to_string();
            Ok(state)
        }
    });

    graph.add_node("tool_exec", move |mut state: AgentState| async move {
        let device_val = state
            .context
            .get("device")
            .ok_or("device missing in context")?;
        let action_val = state
            .context
            .get("action")
            .ok_or("action missing in context")?;
        let payload = json!({
            "device": device_val,
            "action": action_val
        });
        let result = crate::integrations::smart_home::execute(payload);
        let res_msg = match result {
            Ok(msg) => json!({
                "role": "tool",
                "content": crate::llm::prompt::chat_prompt::cap_tool_result(&msg)
            }),
            Err(err) => json!({
                "role": "tool",
                "content": crate::llm::prompt::chat_prompt::cap_tool_result(
                    &format!("Tool execution failed: {}", err)
                )
            }),
        };
        state.messages.push(res_msg);
        state.current_node = "chat_completion".to_string();
        Ok(state)
    });

    let ss3 = Arc::clone(&state_shared);
    let tx3 = llm_chunk_tx.clone();
    let as3 = Arc::clone(&active_session_id);
    let memory_scope_chat = memory_scope.clone();
    let tracker_chat = tracker.clone();
    graph.add_node("chat_completion", move |mut state: AgentState| {
        let tracker = tracker_chat.clone();
        let ss = Arc::clone(&ss3);
        let tx = tx3.clone();
        let as_val = Arc::clone(&as3);
        let memory_scope = memory_scope_chat.clone();
        async move {
            // Sổ lượt: mở ngay khi bắt đầu bằng guard RAII để mọi lối ra — kể cả
            // `JoinHandle::abort()` khi ngắt lời lúc `k = 0` (C31c-2) — đều đóng
            // sổ với `outcome` và `err_kind` hợp lệ. Guard đọc lý do huỷ ở `tracker`
            // nên lượt bị ngắt lời bằng giọng mà bị `abort()` vẫn mang `barge_in` (N13j).
            // Lấy (và bỏ) mã lượt do router cấp: mỗi mã chỉ mở một dòng sổ lượt.
            let turn_id = state
                .context
                .remove("turn_id")
                .and_then(|v| v.as_str().map(str::to_string))
                .unwrap_or_else(super::turn_record::next_turn_id);
            let turn_id_for_reconcile = turn_id.clone();
            let turn_guard = super::turn_record::ChatTurnGuard::open_voice(&ss.db, turn_id)
                .with_cancel_tracker(tracker.clone());

            // Lớp 1 của F2: cắt cửa sổ TRƯỚC khi dựng prompt. compile_prompt
            // nhét toàn bộ messages vào, còn prune_kv_cache chỉ chạy khi sinh
            // token chứ không chạy lúc prefill — không cắt ở đây thì decode()
            // hỏng ngay khi lịch sử dài hơn n_ctx.
            state.trim_history();

            // N25: cùng hàm dựng tin với prefill trước từ bản STT tạm.
            let mut chat_messages = crate::llm::chat_messages_from_state(&state.messages);

            // RAG — ký ức đi vào tin người dùng mới nhất, SAU câu hỏi (thiết kế A):
            // lịch sử giữ câu gốc nên KV dùng lại được. Chỉ bản sao dựng prompt
            // bị đổi; checkpoint, lịch sử và persist dùng câu gốc. Không có model
            // embedding thì bỏ qua như trước khi có RAG.
            let user_text = chat_messages
                .iter()
                .rev()
                .find(|m| m.role == "user")
                .map(|m| m.content.clone())
                .unwrap_or_default();
            if let Some(memories) = recall_context_scoped(&ss, &user_text, &memory_scope).await {
                crate::llm::prompt::chat_prompt::inject_memory_into_latest_user(
                    &mut chat_messages,
                    &memories,
                );
            }

            let do_kho = state
                .context
                .get("do_kho")
                .and_then(|v| v.as_str())
                .map(|s| {
                    if s == "kho" {
                        DoKho::Kho
                    } else {
                        DoKho::Thuong
                    }
                })
                .unwrap_or_else(|| {
                    let embedder_ref = ss
                        .embedder
                        .as_deref()
                        .map(|e| e as &dyn crate::llm::tool_calling::ToolEmbedder);
                    phan_loai_do_kho_with_embedder(&user_text, embedder_ref)
                });

            // Giữ một handle riêng cho persist_turn: closure bên dưới move mất `ss`.
            let ss_persist = Arc::clone(&ss);
            let start_instant = std::time::Instant::now();
            let (model_tx, model_rx) = tokio::sync::oneshot::channel();

            let res: Result<(String, usize, usize, usize, bool, Vec<String>), String> =
                if as_val.load(std::sync::atomic::Ordering::SeqCst) != session_id {
                    // Không còn ai gửi model_id: thả đầu gửi để `model_rx.await`
                    // bên dưới trả về ngay thay vì treo.
                    drop(model_tx);
                    if tracker.is_barge_in_cancel() {
                        Err(session_abort_error(Some(&tracker)))
                    } else {
                        Err("LLM cancelled before lock".to_string())
                    }
                } else {
                    let router = match ss.llm.require_router() {
                        Ok(r) => r,
                        Err(e) => {
                            let close = super::turn_record::build_close(
                                &Err(e.clone()),
                                "",
                                super::turn_record::now_ms(),
                            );
                            turn_guard.finish(close);
                            return Err(e);
                        }
                    };
                    let (token_tx, mut token_rx) = tokio::sync::mpsc::channel::<String>(64);
                    let tx_stream = tx.clone();
                    let as_stream = Arc::clone(&as_val);
                    let tracker_stream = tracker.clone();
                    let forwarder = tokio::spawn(async move {
                        let mut stream_err: Option<String> = None;
                        while let Some(chunk) = token_rx.recv().await {
                            if let Err(e) = send_llm_chunk_if_current_with_tracker(
                                &tx_stream,
                                as_stream.as_ref(),
                                session_id,
                                &chunk,
                                LLM_TTS_BACKPRESSURE_TIMEOUT,
                                Some(&tracker_stream),
                            )
                            .await
                            {
                                stream_err = Some(e);
                                break;
                            }
                        }
                        stream_err
                    });

                    // Sinh trên luồng blocking với chính engine đã nạp model. Token đi
                    // qua kênh tới forwarder ở trên; forwarder dừng (session bị huỷ,
                    // TTS nghẽn) thì kênh đóng và callback trả `false` để ngắt sinh.
                    let messages_for_llm = chat_messages.clone();
                    let as_gen = Arc::clone(&as_val);
                    let tracker_gen = tracker.clone();
                    let gen_res = tokio::task::spawn_blocking(move || {
                        let mut llm = router.blocking_lock();
                        // U14: Tự động tráo đổi router <-> expert model theo do_kho và chính sách chống dao động
                        // Thực hiện NGAY trong khi đang giữ lock, loại bỏ hoàn toàn race condition check-then-act.
                        if let Err(e) = llm.maybe_auto_swap_blocking(do_kho) {
                            tracing::warn!(
                                "[AutoSwap] Tráo model thất bại, dùng model hiện có nếu còn: {e}"
                            );
                        }
                        let _ = model_tx.send(llm.current_model_path.to_string_lossy().to_string());
                        if as_gen.load(std::sync::atomic::Ordering::SeqCst) != session_id {
                            if tracker_gen.is_barge_in_cancel() {
                                return Err(session_abort_error(Some(&tracker_gen)));
                            }
                            return Err("LLM cancelled post-lock".to_string());
                        }
                        // Ngân sách prompt: lát RAG/lịch sử bị cắt cho vừa n_ctx thay vì
                        // để llama.cpp từ chối cả prompt.
                        llm.generate_budgeted_completion(
                            &messages_for_llm,
                            crate::llm::persona::TEMP_DEFAULT,
                            crate::llm::persona::TOP_P_DEFAULT,
                            |piece| token_tx.blocking_send(piece.to_string()).is_ok(),
                        )
                    })
                    .await
                    .map_err(|e| format!("panic: {e}"))
                    .and_then(|completion| completion);

                    let stream_err = forwarder.await.unwrap_or_else(|e| Some(e.to_string()));

                    match gen_res {
                        Ok(out) => {
                            let reused = out.reused_prefix_tokens;
                            let dropped = out.dropped_slice_ids;
                            let hit_max =
                                out.stop_reason == crate::llm::engine::StopReason::MaxTokens;
                            match finish_streamed_completion_with_tracker(
                                out.text,
                                stream_err,
                                as_val.as_ref(),
                                session_id,
                                Some(&tracker),
                            ) {
                                Ok(final_text) => Ok((
                                    final_text,
                                    out.prompt_tokens,
                                    out.completion_tokens,
                                    reused,
                                    hit_max,
                                    dropped,
                                )),
                                Err(e) => {
                                    // Giữ hành vi cũ: thoát node với lỗi nguyên văn,
                                    // không ghi turn_telemetry; chỉ đóng sổ lượt.
                                    let model_id = model_rx.await.unwrap_or_default();
                                    let close = super::turn_record::build_close_with_partial(
                                        &Err(e.clone()),
                                        &model_id,
                                        super::turn_record::now_ms(),
                                        heard_partial_reply(&tracker, &ss.crypto),
                                    );
                                    turn_guard.finish(close);
                                    return Err(e);
                                }
                            }
                        }
                        Err(e) => Err(e),
                    }
                };

            let latency_ms = start_instant.elapsed().as_millis() as i64;
            let model_id = model_rx.await.unwrap_or_default();
            let turn_close_handle = {
                let ledger_result =
                    res.as_ref()
                        .map(|(_, p, c, r, m, d)| super::turn_record::TurnTokens {
                            prompt: *p,
                            completion: *c,
                            reused_prefix_tokens: *r,
                            hit_max_tokens: *m,
                            dropped_slice_ids: d.clone(),
                        });
                let partial = if res.is_err() {
                    heard_partial_reply(&tracker, &ss_persist.crypto)
                } else {
                    None
                };
                let close = super::turn_record::build_close_with_partial(
                    &ledger_result.map_err(|e| e.clone()),
                    &model_id,
                    super::turn_record::now_ms(),
                    partial,
                );
                turn_guard.finish_returning_handle(close)
            };
            let (final_text, prompt_tokens, completion_tokens, outcome, err_kind) = match &res {
                Ok((text, p_tok, c_tok, _, _, _)) => {
                    (text.clone(), *p_tok as i64, *c_tok as i64, "ok", None)
                }
                Err(err) => ("".to_string(), 0, 0, "err", Some(err.clone())),
            };

            let now_ts = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs() as i64;
            let record = crate::db::TurnTelemetryRecord {
                id: None,
                event_id: None,
                ts: now_ts,
                entry_path: "graph".to_string(),
                model_id,
                prompt_tokens,
                completion_tokens,
                latency_ms,
                outcome: outcome.to_string(),
                err_kind: err_kind.clone(),
            };
            let db = ss_persist.db.clone();
            tokio::spawn(async move {
                if let Err(e) = db
                    .spawn_writer(move |conn| crate::db::record_turn_telemetry(conn, &record))
                    .await
                {
                    tracing::warn!("Failed to record graph turn telemetry: {e}");
                }
            });

            if outcome == "err" {
                let err_msg = err_kind.unwrap_or_else(|| "LLM task failed".to_string());
                return Err(format!("LLM task failed: {}", err_msg));
            }

            // Lưu lượt này thành ký ức trước khi cắt lịch sử — nếu không, nội
            // dung bị cắt khỏi cửa sổ ngữ cảnh sẽ mất hẳn.
            persist_turn_scoped(&ss_persist, &user_text, &final_text, &memory_scope).await;

            // Lượt này trọn vẹn: bỏ cờ "bị ngắt lời" của lượt trước (nếu có).
            state
                .context
                .remove(super::heard_reply::INTERRUPTED_TURN_KEY);
            state.messages.push(json!({
                "role": "assistant",
                "content": final_text
            }));
            // Cắt lại sau khi thêm câu trả lời: state này được checkpoint
            // xuống `agent_checkpoints`, không cắt thì bảng phình vô hạn.
            state.trim_history();
            state.current_node = "__END__".to_string();
            // Đánh dấu nút sinh đã lưu bản trả lời đầy đủ để nhánh ngắt lời hậu-LLM
            // (khi TTS vẫn đang phát) có thể đồng bộ lại checkpoint & turn_ledger về
            // đúng k mệnh đề người dùng đã nghe (N23).
            tracker.record_turn_completed(Some(turn_id_for_reconcile), turn_close_handle);

            Ok(state)
        }
    });

    // Vision node: capture the screen and answer the user's spoken question
    // about it with the multimodal core (Qwen3-VL), streaming tokens to TTS just
    // like chat_completion. Requires a VL model + configured mmproj (and, on
    // Windows, a release build). Failures fall back to a short spoken apology.
    let ssv = Arc::clone(&state_shared);
    let txv = llm_chunk_tx.clone();
    let asv = Arc::clone(&active_session_id);
    let tracker_vision_outer = tracker.clone();
    graph.add_node("vision", move |mut state: AgentState| {
        let tracker = tracker_vision_outer.clone();
        let ss = Arc::clone(&ssv);
        let tx = txv.clone();
        let tx_fb = txv.clone();
        let as_val = Arc::clone(&asv);
        let as_fallback = Arc::clone(&as_val);
        let tracker_vision = tracker_vision_outer.clone();
        async move {
            let question = state
                .messages
                .last()
                .and_then(|m| m.get("content"))
                .and_then(|c| c.as_str())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or("Trên màn hình đang hiển thị gì?")
                .to_string();

            let ssv_persist = Arc::clone(&ss);
            let model_id = crate::llm::engine::get_active_metadata().model_path;
            let start_instant = std::time::Instant::now();

            let res: Result<(String, usize, usize), String> =
                if as_val.load(std::sync::atomic::Ordering::SeqCst) != session_id {
                    if tracker.is_barge_in_cancel() {
                        Err(session_abort_error(Some(&tracker)))
                    } else {
                        Err(format!(
                            "{LLM_STREAM_ABORT_PREFIX}: session cancelled before vision capture",
                        ))
                    }
                } else {
                    let router = ss.llm.require_router()?;
                    let (token_tx, mut token_rx) = tokio::sync::mpsc::channel::<String>(64);
                    let tx_stream = tx.clone();
                    let as_stream = Arc::clone(&as_val);
                    let tracker_stream = tracker.clone();
                    let forwarder = tokio::spawn(async move {
                        let mut stream_err: Option<String> = None;
                        while let Some(chunk) = token_rx.recv().await {
                            if let Err(e) = send_llm_chunk_if_current_with_tracker(
                                &tx_stream,
                                as_stream.as_ref(),
                                session_id,
                                &chunk,
                                LLM_TTS_BACKPRESSURE_TIMEOUT,
                                Some(&tracker_stream),
                            )
                            .await
                            {
                                stream_err = Some(e);
                                break;
                            }
                        }
                        stream_err
                    });

                    // Ảnh màn hình phải tới được model qua `answer_with_image` (mmproj);
                    // một prompt chữ thì model không hề nhìn thấy gì.
                    let as_gen = Arc::clone(&as_val);
                    let tracker_gen = tracker.clone();
                    let gen_res = tokio::task::spawn_blocking(move || {
                        // Context-aware: mouse-guided crop while a game is foreground.
                        let (vw, vh, rgb) = crate::vision::capture::capture_for_vision()?;
                        let mut llm = router.blocking_lock();
                        if as_gen.load(std::sync::atomic::Ordering::SeqCst) != session_id {
                            if tracker_gen.is_barge_in_cancel() {
                                return Err(session_abort_error(Some(&tracker_gen)));
                            }
                            return Err(format!(
                                "{LLM_STREAM_ABORT_PREFIX}: session cancelled after vision lock",
                            ));
                        }
                        llm.answer_with_image(
                            &question,
                            crate::llm::engine::VisionImage::Rgb {
                                width: vw,
                                height: vh,
                                data: &rgb,
                            },
                            crate::llm::persona::TEMP_DEFAULT,
                            crate::llm::persona::TOP_P_DEFAULT,
                            |piece| token_tx.blocking_send(piece.to_string()).is_ok(),
                        )
                    })
                    .await
                    .map_err(|e| format!("panic: {e}"))
                    .and_then(|completion| completion);

                    let stream_err = forwarder.await.unwrap_or_else(|e| Some(e.to_string()));

                    match gen_res {
                        Ok(out) => {
                            let final_text = finish_streamed_completion_with_tracker(
                                out.text,
                                stream_err,
                                as_val.as_ref(),
                                session_id,
                                Some(&tracker),
                            )?;
                            Ok((final_text, out.prompt_tokens, out.completion_tokens))
                        }
                        Err(e) => Err(e),
                    }
                };

            let latency_ms = start_instant.elapsed().as_millis() as i64;
            let (record_prompt_tokens, record_completion_tokens, outcome, err_kind) = match &res {
                Ok((_, p, c)) => (*p as i64, *c as i64, "ok", None),
                Err(e) => (0, 0, "err", Some(e.clone())),
            };
            let now_ts = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs() as i64;
            let record = crate::db::TurnTelemetryRecord {
                id: None,
                event_id: None,
                ts: now_ts,
                entry_path: "vision".to_string(),
                model_id,
                prompt_tokens: record_prompt_tokens,
                completion_tokens: record_completion_tokens,
                latency_ms,
                outcome: outcome.to_string(),
                err_kind,
            };
            let db = ssv_persist.db.clone();
            tokio::spawn(async move {
                if let Err(e) = db
                    .spawn_writer(move |conn| crate::db::record_turn_telemetry(conn, &record))
                    .await
                {
                    tracing::warn!("Failed to record vision turn telemetry: {e}");
                }
            });

            let text = match res {
                Ok((t, _, _)) => t,
                Err(e) if e.starts_with(LLM_STREAM_ABORT_PREFIX) => {
                    return Err(e);
                }
                Err(e) => {
                    tracing::warn!("[vision] {}", e);
                    let fallback = "Xin lỗi, hiện mình chưa xem được màn hình.";
                    send_llm_chunk_if_current_with_tracker(
                        &tx_fb,
                        as_fallback.as_ref(),
                        session_id,
                        fallback,
                        std::time::Duration::ZERO,
                        Some(&tracker),
                    )
                    .await?;
                    fallback.to_string()
                }
            };

            state
                .context
                .remove(super::heard_reply::INTERRUPTED_TURN_KEY);
            state
                .messages
                .push(json!({ "role": "assistant", "content": text }));
            state.trim_history();
            state.current_node = "__END__".to_string();
            tracker_vision.record_turn_completed(None, None);
            Ok(state)
        }
    });

    graph.set_entry_point("router");
    graph
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::graph::{ConversationMemoryScope, state_khong_co_embedder};
    use serde_json::json;
    use std::sync::Arc;
    use std::sync::atomic::AtomicU64;
    use tokio::sync::mpsc;

    fn make_test_graph(state: Arc<AppState>) -> StateGraph {
        let (tx, _rx) = mpsc::channel(16);
        let scope = ConversationMemoryScope::new("test_user", "test_conv").unwrap();
        let active_id = Arc::new(AtomicU64::new(1));
        build_pipeline_graph(state, scope, tx, None, 1, active_id)
    }

    #[test]
    fn heard_partial_reply_chi_chua_phan_da_nghe_va_la_ban_ma() {
        let crypto = crate::crypto::EncryptionEngine::new("n23-heard-partial-test-key-32-by");
        let t = SpokenTracker::new();
        assert!(heard_partial_reply(&t, &crypto).is_none(), "k = 0");
        t.record_clause("một", Some(1));
        t.record_clause("hai", Some(5));
        t.mark_played(2);
        let enc = heard_partial_reply(&t, &crypto).expect("k = 1");
        assert!(enc.starts_with("v2:"));
        assert_eq!(crypto.try_decrypt(&enc).unwrap(), "một");
    }

    /// Đồ thị THẬT (`build_pipeline_graph_with_tracker`): phiên bị huỷ trước khi
    /// `chat_completion` sinh (không cần model). Người dùng đã nghe k = 1 mệnh
    /// đề ⇒ checkpoint có tin `assistant` = mệnh đề đó, `turn_ledger.partial_reply`
    /// là bản mã giải ra đúng mệnh đề đó. Giới hạn: không chạy LLM thật nên chỉ
    /// phủ nhánh huỷ-trước-khoá, không phủ nhánh `finish_streamed_completion`.
    #[tokio::test]
    async fn do_thi_that_bi_huy_ghi_checkpoint_va_partial_reply() {
        use crate::agent::memory::SqliteCheckpointer;
        let state_shared = state_khong_co_embedder();
        let scope = ConversationMemoryScope::new("test_user", "n23_conv").unwrap();
        let (tx, _rx) = mpsc::channel(16);
        // Phiên hiện hành là 2, đồ thị chạy phiên 1 ⇒ coi như đã bị huỷ.
        let active_id = Arc::new(AtomicU64::new(2));
        let tracker = SpokenTracker::new();
        tracker.record_clause("một", Some(1));
        tracker.record_clause("hai", Some(5));
        tracker.mark_played(2);

        let cp_db = crate::db::DatabasePool::new_in_memory().expect("in-memory db");
        let cp = Arc::new(SqliteCheckpointer::new(
            Arc::new(cp_db),
            crate::crypto::EncryptionEngine::new("n23-real-graph-test-key-32-byt"),
        ));
        let graph = build_pipeline_graph_with_tracker(
            Arc::clone(&state_shared),
            scope,
            tx,
            None,
            1,
            active_id,
            tracker,
        )
        .with_checkpointer(cp.clone(), "n23-real-graph");

        let mut init = AgentState::default();
        init.messages.push(json!({
            "role": "user",
            "content": "Xin chào LIVA, hôm nay bạn cảm thấy thế nào?"
        }));
        let err = graph.run(init).await.unwrap_err();
        assert!(err.contains("cancelled"), "lỗi gốc giữ nguyên: {err}");

        let saved = cp
            .load_checkpoint("n23-real-graph")
            .await
            .unwrap()
            .expect("có checkpoint");
        assert_eq!(saved.messages.len(), 2);
        assert_eq!(saved.messages[1]["role"], "assistant");
        assert_eq!(saved.messages[1]["content"], "một");
        assert_eq!(saved.current_node, "__END__");

        // Sổ lượt được đóng bất đồng bộ: chờ tối đa ~3 giây.
        let mut partial: Option<String> = None;
        for _ in 0..60 {
            partial = {
                let conn = state_shared.db.readers.get().unwrap();
                conn.query_row(
                    "SELECT partial_reply FROM turn_ledger WHERE ended_at IS NOT NULL",
                    [],
                    |r| r.get::<_, Option<String>>(0),
                )
                .ok()
                .flatten()
            };
            if partial.is_some() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        let enc = partial.expect("turn_ledger.partial_reply có giá trị");
        assert!(enc.starts_with("v2:"), "phải là bản mã, không plaintext");
        assert_eq!(state_shared.crypto.try_decrypt(&enc).unwrap(), "một");
    }

    /// C31c-2: khi lượt bị huỷ lúc `k = 0` (`heard_reply().is_none()`), `WebRTCActor`
    /// gọi `llm_handle.abort()` ngay lập tức. Lý do huỷ không phải ngắt lời (bộ ghi
    /// không đánh dấu `barge_in`): guard RAII của `chat_completion` vẫn
    /// phải đóng dòng `turn_ledger` thành `outcome = 'aborted'`, `err_kind = 'session_cancelled'`,
    /// `ended_at IS NOT NULL` (không để lại hàng treo `outcome = NULL`).
    ///
    /// Negative Control (NC): trả `chat_completion` về `spawn_open` trần không có guard
    /// Drop thì `h.abort()` làm hàng `turn_ledger` giữ `ended_at = NULL, outcome = NULL`
    /// và test này FAIL.
    #[tokio::test]
    async fn do_thi_that_bi_abort_khi_k_bang_0_van_dong_turn_ledger() {
        let (ended_at, outcome, err_kind, partial_reply) = chay_do_thi_abort_k0(false).await;

        assert!(
            ended_at.is_some(),
            "aborted k=0 voice turn must not leave ended_at = NULL"
        );
        assert_eq!(
            outcome.as_deref(),
            Some("aborted"),
            "aborted k=0 voice turn must record outcome='aborted'"
        );
        assert_eq!(
            err_kind.as_deref(),
            Some("session_cancelled"),
            "aborted k=0 voice turn must record err_kind='session_cancelled'"
        );
        assert!(
            partial_reply.is_none(),
            "k=0 aborted turn must keep partial_reply = NULL"
        );
    }

    /// Chạy đồ thị thoại thật, đợi `chat_completion` mở dòng `turn_ledger`, rồi
    /// `abort()` lúc `k = 0` như `WebRTCActor::cancel_active_operations`. Trả
    /// `(ended_at, outcome, err_kind, partial_reply)` của dòng sổ sau khi đóng.
    async fn chay_do_thi_abort_k0(
        barge_in: bool,
    ) -> (Option<i64>, Option<String>, Option<String>, Option<String>) {
        let state_shared = state_khong_co_embedder();
        let scope = ConversationMemoryScope::new("test_user", "c31c_k0_conv").unwrap();
        let (tx, _rx) = mpsc::channel(16);
        let active_id = Arc::new(AtomicU64::new(1));
        let tracker = SpokenTracker::new(); // k = 0 (no heard clauses)
        let tracker_actor = tracker.clone();

        let router = state_shared
            .llm
            .require_router()
            .expect("router available in test state");
        // Hold router mutex so `chat_completion` opens `turn_ledger` and parks at lock.
        let router_guard = router.lock().await;

        let graph = build_pipeline_graph_with_tracker(
            Arc::clone(&state_shared),
            scope,
            tx,
            None,
            1,
            Arc::clone(&active_id),
            tracker.clone(),
        );
        let mut init = AgentState::default();
        init.messages.push(json!({
            "role": "user",
            "content": "Xin chào LIVA, kể cho tôi nghe một câu chuyện ngắn."
        }));

        let llm_handle = tokio::spawn(async move {
            let _ = graph.run(init).await;
        });

        // Wait until `chat_completion` has inserted the open `turn_ledger` row.
        // Poll through `spawn_writer` (serialized on the single writer actor) so
        // shared-cache in-memory SQLite does not hit reader/writer table lock races.
        let mut opened = false;
        for _ in 0..80 {
            let count: i64 = state_shared
                .db
                .spawn_writer(|conn| {
                    conn.query_row("SELECT COUNT(*) FROM turn_ledger", [], |r| r.get(0))
                })
                .await
                .unwrap_or(0);
            if count > 0 {
                opened = true;
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        assert!(opened, "chat_completion must open a turn_ledger row");

        // Mirror `webrtc/pipeline.rs:1212-1213` on k = 0 barge-in: advance epoch and abort task.
        if barge_in {
            // `cancel_active_operations(BargeIn)` ghi lý do trước khi abort (N13j).
            tracker_actor.mark_cancel_reason(true);
        }
        active_id.store(2, std::sync::atomic::Ordering::SeqCst);
        llm_handle.abort();
        let _ = llm_handle.await;
        drop(router_guard);

        // Verify the aborted row closes cleanly with outcome='aborted' and err_kind='session_cancelled'.
        let mut closed_row: Option<(Option<i64>, Option<String>, Option<String>, Option<String>)> =
            None;
        for _ in 0..80 {
            closed_row = state_shared
                .db
                .spawn_writer(|conn| {
                    conn.query_row(
                        "SELECT ended_at, outcome, err_kind, partial_reply \
                         FROM turn_ledger ORDER BY rowid DESC LIMIT 1",
                        [],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                    )
                })
                .await
                .ok();
            if closed_row.as_ref().is_some_and(|r| r.0.is_some()) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        closed_row.expect("turn_ledger row must exist")
    }

    /// N13j × C31c-2: ngắt lời bằng giọng lúc `k = 0` thì tác vụ LLM bị `abort()`
    /// trước lối ra tường minh; guard vẫn phải ghi `err_kind = 'barge_in'` (đọc lý
    /// do ở `SpokenTracker`), không phải `session_cancelled`.
    ///
    /// Negative Control (NC): bỏ `.with_cancel_tracker(...)` ở `chat_completion`
    /// thì dòng sổ mang `session_cancelled` và test này FAIL.
    #[tokio::test]
    async fn do_thi_abort_k0_sau_ngat_loi_ghi_barge_in() {
        let (ended_at, outcome, err_kind, partial_reply) = chay_do_thi_abort_k0(true).await;
        assert!(ended_at.is_some(), "aborted k=0 barge-in turn must close");
        assert_eq!(outcome.as_deref(), Some("aborted"));
        assert_eq!(
            err_kind.as_deref(),
            Some("barge_in"),
            "aborted k=0 barge-in turn must record err_kind='barge_in'"
        );
        assert!(
            partial_reply.is_none(),
            "k=0 aborted turn must keep partial_reply = NULL"
        );
    }

    #[tokio::test]
    async fn test_router_node_chat_complex_prompt_sets_do_kho_kho() {
        let state_shared = state_khong_co_embedder();
        let graph = make_test_graph(state_shared);

        let mut state = AgentState::default();
        state.messages.push(json!({
            "role": "user",
            "content": "Viết hàm quicksort bằng Rust và phân tích độ phức tạp thời gian thuật toán từng bước?"
        }));

        let temp_dir = std::env::temp_dir().join("liva_test_pipeline_expert");
        std::fs::create_dir_all(&temp_dir).ok();
        let dummy = temp_dir.join("dummy_expert.gguf");
        std::fs::write(&dummy, b"dummy").ok();
        unsafe {
            std::env::set_var("LIVA_EXPERT_MODEL_PATH", &dummy);
        }

        let routed = graph.run_single_node("router", state).await.unwrap();
        assert_eq!(
            routed.context.get("do_kho").and_then(|v| v.as_str()),
            Some("kho"),
            "Prompt phức tạp phải được phân loại do_kho = kho"
        );

        assert_eq!(
            routed.context.get("goi_y_expert").and_then(|v| v.as_bool()),
            Some(true),
            "goi_y_expert phải là Some(true) khi có expert model tồn tại trên đĩa"
        );
        assert_eq!(routed.current_node, "chat_completion");

        unsafe {
            std::env::remove_var("LIVA_EXPERT_MODEL_PATH");
        }
        std::fs::remove_dir_all(&temp_dir).ok();
    }

    #[tokio::test]
    async fn test_router_node_chat_regular_prompt_sets_do_kho_thuong() {
        let state_shared = state_khong_co_embedder();
        let graph = make_test_graph(state_shared);

        let mut state = AgentState::default();
        state.messages.push(json!({
            "role": "user",
            "content": "Xin chào LIVA, hôm nay bạn cảm thấy thế nào?"
        }));

        let routed = graph.run_single_node("router", state).await.unwrap();
        assert_eq!(
            routed.context.get("do_kho").and_then(|v| v.as_str()),
            Some("thuong"),
            "Prompt thông thường phải được phân loại do_kho = thuong"
        );
        assert_eq!(
            routed.context.get("goi_y_expert").and_then(|v| v.as_bool()),
            Some(false),
            "Prompt thông thường không được kích hoạt goi_y_expert"
        );
        assert_eq!(routed.current_node, "chat_completion");
    }

    #[tokio::test]
    async fn test_router_node_weather_intent_routes_to_mcp_tool_exec() {
        let state_shared = state_khong_co_embedder();
        let graph = make_test_graph(state_shared);

        let mut state = AgentState::default();
        state.messages.push(json!({
            "role": "user",
            "content": "check thời tiết nay"
        }));

        let routed = graph.run_single_node("router", state).await.unwrap();
        assert_eq!(routed.current_node, "mcp_tool_exec");
        let mcp_call = routed.context.get("mcp_call").unwrap();
        assert_eq!(mcp_call["name"], "get_weather");
    }

    #[tokio::test]
    async fn test_router_node_non_chat_intents_do_not_trigger_expert_escalation() {
        let state_shared = state_khong_co_embedder();
        let graph = make_test_graph(state_shared);

        // 1. SendMessage
        let mut state_msg = AgentState::default();
        state_msg.messages.push(json!({
            "role": "user",
            "content": "Nhắn tin cho Minh bảo tối nay đi ăn nhé"
        }));
        let routed_msg = graph.run_single_node("router", state_msg).await.unwrap();
        assert_eq!(routed_msg.current_node, "message_draft");
        assert!(
            !routed_msg.context.contains_key("goi_y_expert"),
            "SendMessage intent không được gán cờ goi_y_expert"
        );
        assert!(
            !routed_msg.context.contains_key("do_kho"),
            "SendMessage intent không được gán do_kho"
        );

        // 2. OsControl
        let mut state_os = AgentState::default();
        state_os.messages.push(json!({
            "role": "user",
            "content": "Tăng âm lượng lên 80%"
        }));
        let routed_os = graph.run_single_node("router", state_os).await.unwrap();
        assert_eq!(routed_os.current_node, "mcp_tool_exec");
        assert!(
            !routed_os.context.contains_key("goi_y_expert"),
            "OsControl intent không được gán cờ goi_y_expert"
        );
        assert!(
            !routed_os.context.contains_key("do_kho"),
            "OsControl intent không được gán do_kho"
        );

        // 3. SmartHome
        let mut state_sh = AgentState::default();
        state_sh.messages.push(json!({
            "role": "user",
            "content": "Bật đèn phòng khách"
        }));
        let routed_sh = graph.run_single_node("router", state_sh).await.unwrap();
        assert_eq!(routed_sh.current_node, "tool_exec");
        assert!(
            !routed_sh.context.contains_key("goi_y_expert"),
            "SmartHome intent không được gán cờ goi_y_expert"
        );
        assert!(
            !routed_sh.context.contains_key("do_kho"),
            "SmartHome intent không được gán do_kho"
        );

        // 4. Vision
        let mut state_vis = AgentState::default();
        state_vis.messages.push(json!({
            "role": "user",
            "content": "Trên màn hình đang hiển thị gì?"
        }));
        let routed_vis = graph.run_single_node("router", state_vis).await.unwrap();
        assert_eq!(routed_vis.current_node, "vision");
        assert!(
            !routed_vis.context.contains_key("goi_y_expert"),
            "Vision intent không được gán cờ goi_y_expert"
        );
        assert!(
            !routed_vis.context.contains_key("do_kho"),
            "Vision intent không được gán do_kho"
        );
    }

    fn su_kien_theo_turn(state: &AppState, turn_id: &str) -> Vec<(String, String, Option<String>)> {
        let conn = state.db.writer.get().unwrap();
        conn.prepare("SELECT kind, tool, decision FROM turn_events WHERE turn_id = ?1 ORDER BY id")
            .unwrap()
            .query_map([turn_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    #[tokio::test]
    async fn router_cap_turn_id_va_chat_completion_dung_lai_ma_do() {
        let state_shared = state_khong_co_embedder();
        let graph = make_test_graph(Arc::clone(&state_shared));
        let mut state = AgentState::default();
        // Mã cũ còn sót trong state phải bị router ghi đè.
        state.context.insert("turn_id".to_string(), json!("cu"));
        state
            .messages
            .push(json!({ "role": "user", "content": "Xin chào LIVA" }));
        let routed = graph.run_single_node("router", state).await.unwrap();
        let id = routed.context["turn_id"].as_str().unwrap();
        assert_ne!(id, "cu");
        assert!(!id.is_empty());
    }

    #[tokio::test]
    async fn ap_dung_chinh_sach_propose_only_ghi_hoi_gan_turn_id() {
        let ss = state_khong_co_embedder();
        let mut state = AgentState::default();
        let call = |policy| crate::llm::tool_calling::ResolvedCall {
            server: "filesystem".into(),
            name: "write_file".into(),
            arguments: json!({ "path": "bi-mat.txt" }),
            policy,
        };

        let next = ap_dung_chinh_sach_tool(
            &ss,
            "turn-ask",
            &mut state,
            call(crate::llm::ExecPolicy::ProposeOnly),
        )
        .await;
        assert_eq!(next, "chat_completion");
        assert_eq!(
            su_kien_theo_turn(&ss, "turn-ask"),
            vec![("ask".to_string(), "filesystem/write_file".to_string(), None)]
        );
        assert!(
            state.messages.iter().any(|m| m["role"] == "tool"),
            "đề xuất phải vào hội thoại"
        );

        // Auto/Block không sinh câu hỏi.
        let next = ap_dung_chinh_sach_tool(
            &ss,
            "turn-auto",
            &mut state,
            call(crate::llm::ExecPolicy::Auto),
        )
        .await;
        assert_eq!(next, "mcp_tool_exec");
        let next = ap_dung_chinh_sach_tool(
            &ss,
            "turn-block",
            &mut state,
            call(crate::llm::ExecPolicy::Block),
        )
        .await;
        assert_eq!(next, "chat_completion");
        assert!(su_kien_theo_turn(&ss, "turn-auto").is_empty());
        assert!(su_kien_theo_turn(&ss, "turn-block").is_empty());
    }

    #[tokio::test]
    async fn message_draft_cua_agent_truyen_turn_id_roi_cancel_ghi_denied() {
        let ss = state_khong_co_embedder();
        crate::commands::messaging::handle(
            Arc::clone(&ss),
            "contacts:upsert",
            json!({ "name": "Minh", "platform": "telegram", "handle": "12345" }),
        )
        .await
        .expect("upsert danh bạ");
        let graph = make_test_graph(Arc::clone(&ss));

        let mut state = AgentState::default();
        state.messages.push(json!({
            "role": "user",
            "content": "Nhắn tin cho Minh bảo tối nay đi ăn nhé"
        }));
        let routed = graph.run_single_node("router", state).await.unwrap();
        assert_eq!(routed.current_node, "message_draft");
        let turn_id = routed.context["turn_id"].as_str().unwrap().to_string();

        graph
            .run_single_node("message_draft", routed)
            .await
            .unwrap();
        let rows = su_kien_theo_turn(&ss, &turn_id);
        assert_eq!(rows.len(), 1, "draft của agent phải ghi câu hỏi: {rows:?}");
        assert_eq!(rows[0].0, "ask");
        assert_eq!(rows[0].1, "message/send");

        let draft_id: String = {
            let conn = ss.db.writer.get().unwrap();
            conn.query_row(
                "SELECT ask_id FROM turn_events WHERE turn_id = ?1",
                [&turn_id],
                |r| r.get(0),
            )
            .unwrap()
        };
        let v = crate::commands::messaging::handle(
            Arc::clone(&ss),
            "message:cancel",
            json!({ "draftId": draft_id }),
        )
        .await
        .unwrap();
        assert_eq!(v["cancelled"], true);
        let rows = su_kien_theo_turn(&ss, &turn_id);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1].2.as_deref(), Some("denied"));
    }

    #[tokio::test]
    async fn streaming_helpers_emit_barge_in_when_tracker_marked_barge_in() {
        let (tx, _rx) = mpsc::channel(4);
        let active_id = Arc::new(AtomicU64::new(2));

        let barge_tracker = SpokenTracker::new();
        barge_tracker.mark_cancel_reason(true);
        let chunk_err = send_llm_chunk_if_current_with_tracker(
            &tx,
            active_id.as_ref(),
            1,
            "xin chao",
            std::time::Duration::from_millis(10),
            Some(&barge_tracker),
        )
        .await
        .unwrap_err();
        assert_eq!(
            crate::agent::graph::turn_record::classify_error(&chunk_err),
            "barge_in"
        );

        let finish_err = finish_streamed_completion_with_tracker(
            "abc".to_string(),
            None,
            active_id.as_ref(),
            1,
            Some(&barge_tracker),
        )
        .unwrap_err();
        assert_eq!(
            crate::agent::graph::turn_record::classify_error(&finish_err),
            "barge_in"
        );

        let session_tracker = SpokenTracker::new();
        session_tracker.mark_cancel_reason(false);
        let session_err = finish_streamed_completion_with_tracker(
            "abc".to_string(),
            None,
            active_id.as_ref(),
            1,
            Some(&session_tracker),
        )
        .unwrap_err();
        assert_eq!(
            crate::agent::graph::turn_record::classify_error(&session_err),
            "session_cancelled"
        );
    }
}
