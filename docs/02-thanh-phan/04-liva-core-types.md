---
title: "Crate liva-core-types"
updated: 2026-12-05
commit: 65aa7b80
stale-ok: 4a99e6b6
status: living
covers:
  - crates/liva-core-types/Cargo.toml
  - crates/liva-core-types/src/lib.rs
  - liva-native-core/src/authorization/mod.rs
  - liva-native-core/src/webrtc/turn_shadow.rs
  - liva-native-core/src/mcp/server.rs
  - liva-native-core/src/integrations/weather.rs
---

# Crate liva-core-types

`crates/liva-core-types` chứa các kiểu dữ liệu dùng chung, không kèm logic nặng: phân quyền lệnh, hợp đồng công cụ MCP, quyết định ngắt lượt thoại, và một bộ kiểu an ninh (Rule-of-Two, nhãn nhiễm bẩn) cùng kiểu cho actor phiên hội thoại. Tài liệu dành cho người cần biết kiểu nào sống ở đâu và kiểu nào thật sự được dùng ở runtime. Điểm cần biết trước: chỉ `liva-native-core` dùng crate này trong mã nguồn; phần lớn kiểu an ninh và kiểu phiên mới có người dùng trong các module chưa nối vào đường xử lý lệnh (mục 4).

## 1. Phụ thuộc và vị trí trong workspace

Phụ thuộc (`crates/liva-core-types/Cargo.toml`): `serde`, `serde_json`, `schemars` 0.8, `tokio`, `async-trait`; edition 2021. Không phụ thuộc `ort`, `llama-cpp-2`, `rusqlite` hay crate nội bộ nào, nên nằm ở đáy cây phụ thuộc. Thời gian biên dịch: chưa đo.

| Crate | Khai báo phụ thuộc | Dùng trong mã nguồn |
|---|---|---|
| `liva-native-core` | có | có — `authorization/`, `mcp/protocol.rs`, `webrtc/turn_shadow.rs` (`webrtc/turn_taking.rs` hết dùng từ R55, `11da2489`, khi `ActiveTurnGate` bị gỡ), `integrations/weather.rs`, `llm/`, `agent/session_actor.rs` |
| `liva-tools` | có (`crates/liva-tools/Cargo.toml`) | không — 0 tham chiếu `liva_core_types` trong `crates/liva-tools/src` |
| `liva-desktop/src-tauri` | không | dùng gián tiếp `CommandPrincipal` qua re-export của `liva-native-core` |

Crate không sinh kiểu TypeScript (không có `ts-rs`, `specta` hay tương đương trong phụ thuộc), và không chứa kiểu khung IPC — các kiểu đó nằm trong `liva-native-core` (ví dụ `IpcRequest`/`IpcResponse` trong `liva-native-core/src/main.rs`).

## 2. Kiểu đang dùng trên đường chạy mặc định

### 2.1 Phân quyền lệnh — **[OK]** cho vỏ Tauri

`CommandPrincipal` có sáu giá trị: `Telegram`, `TauriSetup`, `TauriWidget`, `TauriDashboard`, `Test`, `LocalCli`. `crates/liva-core-types/src/lib.rs#CommandPrincipal::privilege_level` xếp mức 1 (Telegram) tới 5 (`Test`, `LocalCli`); `crates/liva-core-types/src/lib.rs#CommandPrincipal::satisfies` so sánh mức. `liva-native-core/src/authorization/mod.rs#authorize_command` dùng kiểu này để so lệnh với danh sách cho phép của từng principal (`Test` được mọi lệnh; `LocalCli` được mọi lệnh trừ nhóm `cup:*`). Từ R6-5 (`64caa8c0`) lệnh `diagnostics:log_info`, và từ M19 B6a (`65aa7b80`) nhóm `cup:*`, chỉ nằm trong `DASHBOARD_COMMANDS` (widget, setup, Telegram bị từ chối; `cup:*` cũng bị từ chối với `LocalCli`, test `liva-native-core/src/authorization/mod.rs#cup_chi_mo_cho_dashboard_tu_choi_widget_setup_telegram_va_local_cli`). Binary stdin gọi `handle_command_as` với `LocalCli` — xem [liva-native-core](./01-liva-native-core.md) mục 1.

### 2.2 Hợp đồng công cụ MCP — **[OK]**

- `crates/liva-core-types/src/lib.rs#Tool`: `name`, `description`, `input_schema` kiểu `schemars::schema::RootSchema`, serde `camelCase`.
- `crates/liva-core-types/src/lib.rs#ToolContent`: `Text { text }`, `Image { data, mime_type }`, `Unsupported` (gắn thẻ `type`).
- `CallToolResult { content, is_error }` với hai hàm dựng `success` và `error` (`crates/liva-core-types/src/lib.rs#CallToolResult::success`).

`liva-native-core/src/mcp/protocol.rs` re-export ba kiểu này; `liva-native-core/src/mcp/server.rs#NativeMcpServer::list_tools` dựng danh sách công cụ với `input_schema: schema_for!(…)`.

### 2.3 Tham số kỹ năng thời tiết — **[OK]**

```rust
#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WeatherArgs {
    /// Tên địa điểm nếu người dùng nói rõ. Bỏ trống để dùng profile hoặc vị trí IP đã opt-in.
    #[serde(default)]
    pub location: Option<String>,
}
```

Lược đồ JSON lấy từ chú thích doc của trường. `liva-native-core/src/integrations/weather.rs#get_weather` parse tham số vào kiểu này; trường lạ bị từ chối do `deny_unknown_fields`.

### 2.4 Quyết định ngắt lượt thoại — **[OK]**

`TurnVerdict { probability: f32, complete: bool }` và `AdaptiveTurnDecision`, cả hai `#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]`. `crates/liva-core-types/src/lib.rs#AdaptiveTurnDecision::from_probability` chia ngưỡng:

| Xác suất dứt câu `p` | Biến thể | Ý nghĩa theo chú thích code |
|---|---|---|
| `p > 0.92` | `ImmediateCutoff` | Ngắt ngay sau khoảng lặng ~200 ms |
| `0.50 ≤ p ≤ 0.92` | `HesitationWait` | Nới cửa sổ chờ tới ~450 ms |
| `p < 0.50` | `Incomplete` | Tiếp tục thu âm |

Các mốc ~200 ms và ~450 ms chỉ nằm trong chú thích; giá trị thật do cấu hình VAD quyết định. Ở runtime chỉ `ImmediateCutoff` rút ngắn lượt; `HesitationWait` và `Incomplete` chỉ được ghi log và phát `voice:turn_arbitration`, lượt vẫn kết thúc khi VAD đếm đủ khung im lặng — trừ `Incomplete` khi bật `LIVA_TURN_EXTEND_ENABLED` (R5-3, `cf9c5299`, tắt mặc định), lúc đó bộ đệm giữ lượt thêm tối đa 3000 ms. `liva-native-core/src/webrtc/turn_shadow.rs#SmartTurnClassifier::evaluate_turn` sinh quyết định từ model Smart Turn; `liva-native-core/src/webrtc/voice_coordinator.rs` rẽ nhánh theo ba biến thể.

## 3. Kiểu cho actor phiên hội thoại — **[THIẾU]**

`SessionQueueMode` (`Steer`, `Followup` mặc định, `Collect`, `Interrupt`; `crates/liva-core-types/src/lib.rs#SessionQueueMode`), `SessionTurnRequest` (`crates/liva-core-types/src/lib.rs#SessionTurnRequest::new` chọn `SessionMode::Actor` cho chủ máy, `Reader` cho người khác), `SessionTurnOutput`, `SessionError`. Người dùng duy nhất là `liva-native-core/src/agent/session_actor.rs`, vốn chỉ được gọi trong test.

## 4. Kiểu an ninh — **[THIẾU]** ở mức nối dây

Các kiểu sau có code và test, được re-export qua `liva-native-core/src/authorization/mod.rs`, nhưng không tìm thấy call-site nào từ đường xử lý lệnh mặc định (`handle_command`) tới các module dùng chúng (`SessionModeGovernor`, `ExecutorPolicy`, `ScopedToolRegistry`) — grep ngày 28/11/2026. `CompactPromptAssembler`, từng cùng loại mồ côi, đã bị gỡ ở C1 (`ccd4df02`); prompt thực tế đi qua `DynamicPromptAssembler` (`liva-native-core/src/llm/engine.rs`).

| Nhóm | Kiểu | Ghi chú |
|---|---|---|
| Rule-of-Two | `SessionMode` (`Reader`, `Actor` mặc định, `Browser`), `RuleOfTwoVertices` | `crates/liva-core-types/src/lib.rs#RuleOfTwoVertices::is_valid` cho phép tối đa 2 trong 3 đỉnh: đầu vào không tin cậy, dữ liệu nhạy cảm, hành động ra ngoài |
| Danh tính lượt | `Principal` (`Owner` mặc định, `OwnerDevice`, `KnownContact`, `UntrustedExternal`, `ContentSource`, `Skill`), `AuthorityTier`, `ContactTrustLevel` | `crates/liva-core-types/src/lib.rs#Principal::authority_tier`; `From<CommandPrincipal>` ánh xạ `Telegram` thành `UntrustedExternal`, các principal còn lại thành `Owner` |
| Nhãn nhiễm bẩn | `IntegrityLevel` (`Trusted` mặc định → `Quarantined`), `DataOrigin`, `TaintFlags`, `Labeled<T>`, `DeclassificationReceipt` | `crates/liva-core-types/src/lib.rs#Labeled::combine` lấy mức toàn vẹn cao hơn và gộp cờ; `crates/liva-core-types/src/lib.rs#Labeled::declassify` cần biên nhận hợp lệ |
| Công cụ có phạm vi | `ScopedTool` (trait), `ToolExecPolicy` (`Auto`, `ProposeOnly`, `Forbidden`), `ToolScope`, `ToolExecutionContext` | `crates/liva-core-types/src/lib.rs#ScopedTool`; `ToolExecutionContext::new` đặt `token_budget_remaining = 4096` |
| Lỗi | `SecurityError` (16 biến thể) | |

Crate cũng re-export `async_trait` để các crate dùng `ScopedTool` không phải khai báo thêm.

## 5. Thay đổi từ `eadb605b` tới HEAD

Commit `3057d35c` chỉ đổi cách viết: thay `impl Default` thủ công bằng `#[derive(Default)]` + `#[default]` cho `SessionQueueMode` (`Followup`), `SessionMode` (`Actor`), `Principal` (`Owner`), `IntegrityLevel` (`Trusted`), giá trị mặc định giữ nguyên; và thêm mục `# Safety` cho `crates/liva-core-types/src/lib.rs#Labeled::unwrap_unchecked`. Không đổi hành vi.

## 6. Hạn chế đã biết

- Bộ kiểu an ninh (mục 4) và kiểu phiên (mục 3) chưa có đường chạy nào dùng; tồn tại song song với kiểm quyền thật bằng `CommandPrincipal`.
- `crates/liva-core-types/src/lib.rs#DeclassificationReceipt::is_valid_for` bỏ qua tham số `origin` và chỉ kiểm hạn dùng, nên một biên nhận còn hạn giải mật được dữ liệu từ bất kỳ nguồn nào.
- `liva-tools` khai báo phụ thuộc nhưng không dùng.

## Liên quan

- [liva-native-core](./01-liva-native-core.md) — kiểm quyền lệnh, đường ống thoại, MCP
- [liva-tools](./06-liva-tools.md) — crate khai báo nhưng chưa dùng `liva-core-types`
- [Giao thức IPC](../01-kien-truc/04-giao-thuc-ipc-tauri-v2.md) — principal của từng cửa sổ Tauri
- [Nguyên lý cognitive actor](../01-kien-truc/02-nguyen-ly-cognitive-actor.md) — mô hình actor phiên
