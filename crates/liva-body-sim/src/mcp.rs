//! Bộ giả lập MCP Server phía Cốc cho `SimClient` (test M26 B7).

use std::sync::{Arc, Mutex};
use std::time::Duration;

use liva_body_link::{BodyLinkMessage, McpMessage};
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;
use tokio::sync::{Notify, mpsc};
use tokio::task::JoinHandle;

use crate::client::SimClient;
use crate::wire::{read_envelope, write_message};

#[derive(Debug, Clone, Default)]
pub struct SimCupMcpConfig {
    pub extra_tools: Vec<Value>,
    pub delay_ms: u64,
    pub hold_gate: Option<Arc<Notify>>,
    pub disconnect_on_call: bool,
    pub send_invalid_batch_on_call: bool,
}

pub struct SimCupMcpHandle {
    calls: Arc<Mutex<Vec<(String, Value)>>>,
    stop_tx: mpsc::Sender<()>,
    join: JoinHandle<()>,
}

impl SimCupMcpHandle {
    pub fn recorded_calls(&self) -> Vec<(String, Value)> {
        self.calls.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }

    pub fn abort(&self) {
        let _ = self.stop_tx.try_send(());
        self.join.abort();
    }
}

impl Drop for SimCupMcpHandle {
    fn drop(&mut self) {
        self.abort();
    }
}

fn default_tools(extra: &[Value]) -> Vec<Value> {
    let mut tools = vec![
        json!({
            "name": "cup_set_expression",
            "description": "Đặt biểu cảm khuôn mặt hiển thị trên màn hình cốc LIVA.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "expression": { "type": "string" }
                },
                "required": ["expression"]
            }
        }),
        json!({
            "name": "cup_set_led",
            "description": "Đặt màu và hiệu ứng đèn LED WLED trên cốc LIVA.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "color": { "type": "string" },
                    "brightness": { "type": "integer" }
                },
                "required": ["color"]
            }
        }),
        json!({
            "name": "cup_get_status",
            "description": "Lấy trạng thái phần cứng hiện tại của cốc LIVA.",
            "inputSchema": {
                "type": "object",
                "properties": {}
            }
        }),
    ];
    tools.extend(extra.iter().cloned());
    tools
}

pub fn spawn_sim_cup_mcp(client: SimClient, cfg: SimCupMcpConfig) -> SimCupMcpHandle {
    let calls: Arc<Mutex<Vec<(String, Value)>>> = Arc::new(Mutex::new(Vec::new()));
    let calls_ref = Arc::clone(&calls);
    let (stop_tx, mut stop_rx) = mpsc::channel::<()>(1);
    let (mut reader, mut writer, mut read_buf, mut next_seq) = client.into_parts();
    let (out_tx, mut out_rx) = mpsc::channel::<BodyLinkMessage>(64);

    let join = tokio::spawn(async move {
        let writer_task = tokio::spawn(async move {
            while let Some(msg) = out_rx.recv().await {
                if write_message(&mut writer, &mut next_seq, &msg)
                    .await
                    .is_err()
                {
                    break;
                }
            }
            let _ = writer.shutdown().await;
        });

        loop {
            tokio::select! {
                _ = stop_rx.recv() => break,
                res = read_envelope(&mut reader, &mut read_buf) => {
                    let Ok(Some(env)) = res else {
                        break;
                    };
                    match env.message {
                        BodyLinkMessage::Ping(hb) => {
                            let _ = out_tx.send(BodyLinkMessage::Pong(hb)).await;
                        }
                        BodyLinkMessage::McpMessage(mcp) => {
                            let method = mcp.payload.get("method").and_then(Value::as_str).unwrap_or("");
                            let id = mcp.payload.get("id").cloned();
                            match method {
                                "initialize" => {
                                    if let Some(id) = id {
                                        let resp = json!({
                                            "jsonrpc": "2.0",
                                            "id": id,
                                            "result": {
                                                "protocolVersion": "2024-11-05",
                                                "capabilities": { "tools": {} },
                                                "serverInfo": { "name": "liva-cup-sim", "version": "0.1.0" }
                                            }
                                        });
                                        let _ = out_tx.send(BodyLinkMessage::McpMessage(McpMessage { payload: resp })).await;
                                    }
                                }
                                "notifications/initialized" => {}
                                "tools/list" => {
                                    if let Some(id) = id {
                                        let resp = json!({
                                            "jsonrpc": "2.0",
                                            "id": id,
                                            "result": {
                                                "tools": default_tools(&cfg.extra_tools)
                                            }
                                        });
                                        let _ = out_tx.send(BodyLinkMessage::McpMessage(McpMessage { payload: resp })).await;
                                    }
                                }
                                "tools/call" => {
                                    let params = mcp.payload.get("params").cloned().unwrap_or(Value::Null);
                                    let name = params.get("name").and_then(Value::as_str).unwrap_or("").to_string();
                                    let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
                                    calls_ref.lock().unwrap_or_else(|p| p.into_inner()).push((name.clone(), args.clone()));

                                    if cfg.disconnect_on_call {
                                        break;
                                    }
                                    if let Some(id) = id {
                                        let out = out_tx.clone();
                                        let gate = cfg.hold_gate.clone();
                                        let delay = cfg.delay_ms;
                                        let bad_batch = cfg.send_invalid_batch_on_call;
                                        tokio::spawn(async move {
                                            if let Some(g) = gate {
                                                g.notified().await;
                                            }
                                            if delay > 0 {
                                                tokio::time::sleep(Duration::from_millis(delay)).await;
                                            }
                                            let payload = if bad_batch {
                                                json!([{ "jsonrpc": "2.0", "id": id, "result": {} }])
                                            } else {
                                                json!({
                                                    "jsonrpc": "2.0",
                                                    "id": id,
                                                    "result": {
                                                        "content": [{
                                                            "type": "text",
                                                            "text": format!("ok:{name}")
                                                        }],
                                                        "isError": false
                                                    }
                                                })
                                            };
                                            let _ = out.send(BodyLinkMessage::McpMessage(McpMessage { payload })).await;
                                        });
                                    }
                                }
                                other => {
                                    if let Some(id) = id {
                                        let resp = json!({
                                            "jsonrpc": "2.0",
                                            "id": id,
                                            "error": { "code": -32601, "message": format!("Method not found: {other}") }
                                        });
                                        let _ = out_tx.send(BodyLinkMessage::McpMessage(McpMessage { payload: resp })).await;
                                    }
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        drop(out_tx);
        writer_task.abort();
    });

    SimCupMcpHandle {
        calls,
        stop_tx,
        join,
    }
}
