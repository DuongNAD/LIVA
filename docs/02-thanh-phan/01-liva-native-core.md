---
title: "Crate liva-native-core"
updated: 2026-12-05
commit: d887c150
stale-ok: e8a6db5c
status: living
covers:
  - liva-native-core/Cargo.toml
  - liva-native-core/src/lib.rs
  - liva-native-core/src/boot.rs
  - liva-native-core/src/main.rs
  - liva-native-core/src/paths.rs
  - liva-native-core/src/llm/service.rs
  - liva-native-core/src/webrtc/session.rs
  - liva-native-core/src/llm/sidecar.rs
---

# Crate liva-native-core

Tài liệu này mô tả crate lõi của LIVA như nó đang chạy ở HEAD: trạng thái dùng chung `AppState`, trình tự khởi động, định tuyến lệnh, cách dùng LLM, đường ống thoại và các lớp bảo vệ. Dành cho người sửa code trong `liva-native-core/`. Điểm khác biệt lớn nhất giữa thiết kế và hiện trạng: hàng đợi ưu tiên của `liva-llm` có trong `AppState` nhưng **không lệnh runtime nào dùng tới** — mọi lượt sinh văn bản khoá thẳng engine llama.cpp dùng chung (mục 5).

## 1. Vai trò và điểm vào

Ba lối vào cùng dựng `AppState` bằng một hàm duy nhất `liva-native-core/src/boot.rs#build_app_state`, rồi khởi chạy dịch vụ nền bằng `liva-native-core/src/boot.rs#spawn_background_services`:

| Lối vào | Cách gọi lệnh | Kiểm quyền |
|---|---|---|
| Binary độc lập `liva-native-core` | Dòng JSON trên stdin/stdout (`liva-native-core/src/main.rs#main`, `liva-native-core/src/main.rs#async_main`, trần 16 MiB/dòng và 32 lệnh đồng thời ở `liva-native-core/src/main.rs#run_stdin_loop`) | Gọi `liva-native-core/src/lib.rs#handle_command_as` với `CommandPrincipal::LocalCli` (mọi lệnh trừ nhóm `cup:*`) |
| Vỏ Tauri `liva-desktop/src-tauri` | Gọi trong tiến trình qua `liva-native-core/src/lib.rs#handle_command_as` | Có, theo `CommandPrincipal` của cửa sổ gọi |
| Máy chủ Body Link v1 (`cup`) | Chỉ mở khi `LIVA_CUP_ENABLE` bật; bind `LIVA_CUP_BIND`, mặc định `127.0.0.1:9443` (`liva-native-core/src/cup/mod.rs#configured_bind_addr`, `liva-native-core/src/boot.rs#spawn_background_services` → `liva-native-core/src/cup/mod.rs#serve_global_with_app_state_until_cancelled`) | TLS 1.3 + mTLS từ `cup_trust.enc`, ghép đôi SPAKE2 (`liva-native-core/src/cup/server.rs`); điều khiển ghép đôi chỉ cho `TauriDashboard` |
| API HTTP tương thích OpenAI | Chỉ mở khi đặt `LIVA_OPENAI_PORT` (`liva-native-core/src/openai_api.rs#configured_addr`); host lấy từ `LIVA_SERVER_HOST`, mặc định `127.0.0.1` | Riêng của `openai_api.rs` |

Cổng WebSocket cũ đã bị xoá ở `f041c08`; không còn listener nào khác. **[MỘT PHẦN]** cho API OpenAI và cổng Body Link: cả hai đều tắt mặc định. Từ B6b (`d9a3cbe7`), khi có Cốc xác thực nối vào, `liva-native-core/src/cup/server.rs#run_authenticated_session` giành tuyến thoại độc quyền (`liva-native-core/src/cup/audio.rs#ActiveVoiceRoute` — Option A `Desktop` vs `Cup`) trước khi mở `liva-native-core/src/cup/audio.rs#CupAudioSession::start`, nối `MIC_IN` (kênh giới hạn 64 gói, tràn bỏ gói mới nhất và gửi `ERR_BACKPRESSURE` không chí mạng), `SPEAKER_OUT`/`VISEME` (hàng đợi `VoiceAsyncMediaSink` có backpressure thật khi Cốc đọc chậm), `STATE`, `FLUSH` (qua `FlushSignal` nguyên tử) và `ACK_PLAYING` thẳng vào `VoiceCoordinator`. Theo `QD-CUP-SPEAKER`, Cốc v1 khai báo capability `"hardware_aec"` tắt AEC3 phần mềm riêng cho phiên Cốc qua `liva-native-core/src/webrtc/session.rs#VoiceSessionAudio::from_app_state_with_options` với `VoiceSessionOptions` (cốc không có `"hardware_aec"` dùng `SelfEchoCanceller::push_render`, tinh chỉnh trễ lớn ~150 ms làm ở bước sau). Feature dev không mặc định `test-voice-hooks` (`liva-native-core/Cargo.toml`) chỉ phục vụ test tích hợp `cup_audio_route` (tuyệt đối không bật ở bản release).

## 2. Trạng thái dùng chung `AppState`

Định nghĩa ở `liva-native-core/src/lib.rs:84-109`; mọi trường được dựng trong `build_app_state`.

| Trường | Kiểu | Ghi chú |
|---|---|---|
| `db` | `DatabasePool` | Pool ghi tối đa 2 kết nối, pool đọc mặc định 4 (`LIVA_DB_READER_POOL_SIZE` hoặc `LIVA_DB_READERS`, 1–64; `liva-native-core/src/db.rs#get_reader_pool_size`). Lệnh ghi đi qua `writer_actor` (xem [liva-storage](./02-liva-storage.md)). Giữ ảnh đồ thị `csr_graph: Arc<ArcSwap<CsrGraph>>` |
| `crypto` | `EncryptionEngine` | AES-256-GCM, định dạng `v2:` với khoá dẫn xuất HKDF-SHA256 và salt riêng từng bản ghi (`liva-native-core/src/crypto.rs#V2_PREFIX`) |
| `stt`, `tts`, `tts_player` | `SttManager`, `Option<TtsManager>`, `TtsAudioPlayer` | Nhận dạng và tổng hợp giọng nói (mục 6) |
| `llm` | `llm::LlmService` | Actor `liva_llm` + engine llama.cpp dùng chung (mục 5) |
| `vad`, `denoiser`, `turn_shadow`, `aec` | `Option<…>` sau `tokio::sync::Mutex` | Thành phần DSP thoại; `None` khi tắt hoặc thiếu model |
| `mcp_server` | `Arc<NativeMcpServer>` | Máy chủ MCP nội bộ, trỏ vào vault (`LIVA_VAULT_PATH`) |
| `vision` | `VisionManager` | Chụp màn hình, quản lý vùng theo dõi, so khác biệt khung hình. Không giữ model — `vision:ask` chạy trên engine LLM dùng chung |
| `embedder` | `Option<Arc<EmbeddingEngine>>` | `None` khi thiếu model embedding; RAG khi đó bỏ qua, không lỗi |
| `active_recall` | `Arc<ActiveRecallManager>` | **[MỘT PHẦN]** — tắt mặc định, bật bằng `LIVA_ENABLE_ACTIVE_RECALL` (`liva-native-core/src/active_recall.rs#ActiveRecallConfig::from_env`) |
| `cua` | `Arc<liva_cua::CuaEngine>` | Tự động hoá desktop Win32 và thiết bị Android qua ADB; chế độ quyền mặc định `Bounded` (`LIVA_CUA_PERMISSION_MODE`) |

## 3. Trình tự khởi động (`build_app_state`)

Thứ tự đúng như trong `liva-native-core/src/boot.rs#build_app_state`:

1. **Đường dẫn DB.** `LIVA_DB_PATH`, mặc định `<data_dir>/agents/liva_core/structured_memory.sqlite`. `data_dir` là `data/` của repo nếu tìm thấy `data/liva-config.json` từ thư mục chạy (hoặc `..`, `../..`), ngược lại là `<home>/data` với `<home>` = `LIVA_HOME` hoặc `%LOCALAPPDATA%\com.liva.cognitive-os` (`liva-native-core/src/paths.rs#data_dir`, `liva-native-core/src/paths.rs#user_home_dir`). Có DB lạc chỗ khác thì chỉ ghi cảnh báo, không tự di trú.
2. **Mở `DatabasePool`** (hoặc bản trong RAM khi `LIVA_DB_IN_MEMORY` bật). Bước này chạy `init_schemas`, migration và nạp đồ thị L3 vào `CsrGraph` (`liva-native-core/src/db.rs#DatabasePool::new`). `db.rs` khai báo 34 tên bảng thường qua `CREATE TABLE` (thêm `turn_ledger` ở migration 13 và `lyra_reports` ở migration 14, `liva-native-core/src/db.rs#SCHEMA_VERSION` = 14), cộng bảng ảo FTS5 `facts_fts`, `vectors_fts` và bảng vec0 `vec_idx` (đếm lại bằng grep ngày 30/11/2026 tại `750d3e1d`: 40 dòng `CREATE TABLE`, trong đó 6 tên xuất hiện cả ở baseline lẫn migration, nên còn 34 tên khác nhau). Ngay sau khi mở pool, `build_app_state` gọi `liva-native-core/src/db/turn_ledger.rs#repair_open_turns` để đóng mọi dòng `turn_ledger` còn mở (tiến trình chết giữa lượt) thành `interrupted`; lỗi chỉ ghi cảnh báo, không làm hỏng khởi động. Việc sửa này giả định **một tiến trình chủ trên một file DB**: nó đóng *mọi* lượt chưa kết thúc, nên một tiến trình thứ hai khởi động trên cùng file sẽ đóng nhầm lượt đang chạy của tiến trình đầu.
3. **Khoá mã hoá** (`liva-native-core/src/lib.rs#resolve_and_rekey`): dùng `LIVA_ENCRYPTION_KEY` nếu có và khác khoá mặc định; ngược lại dùng khoá thiết bị niêm phong DPAPI trong file `.device_key` cạnh DB (`liva-native-core/src/keystore.rs#load_or_create_device_key`), sinh mới nếu chưa có. Sau đó rekey dữ liệu đang mã bằng khoá mặc định hoặc `LIVA_ENCRYPTION_KEY_OLD`. Vault Stronghold không nằm ở đây mà ở vỏ Tauri ([liva-desktop](./07-liva-desktop-src-tauri.md)).
4. **Thiết bị phát âm thanh** `rodio`; không có thiết bị thì chỉ mất tiếng, phần còn lại vẫn chạy.
5. **STT và TTS**: `LIVA_STT_MODEL_DIR` (mặc định `models/nemotron-asr`), `LIVA_TTS_MODEL_PATH` (mặc định `models/kokoro-v1.0.onnx`). TTS khởi tạo lỗi thì `tts = None` và lệnh TTS báo lỗi.
6. **LLM**: tạo `LlamaRouterManager` với `LIVA_LLM_N_CTX` (mặc định 4096) và `LIVA_LLM_N_GPU_LAYERS`; tạo kênh 128 phần tử cho `LlmActor` và cắm một backend streaming khoá chính engine đó (`liva-native-core/src/boot.rs#build_app_state`). Chưa nạp model ở bước này.
7. **MCP, vision, embedder, thành phần thoại** (`liva-native-core/src/webrtc/session.rs#VoiceRuntimeComponents::from_env`), rồi **CUA**. Đường dẫn voice embedding Kokoro (`LIVA_TTS_VOICE_PATH`) từ U7t (`ba1f183f`) mặc định là `models/af_heart.bin` dưới gốc tài nguyên (`liva-native-core/src/paths.rs#tts_voice_path`, `liva-native-core/src/paths.rs#DEFAULT_TTS_VOICE_REL`), không còn trỏ vào `node_modules`; thiếu file thì `build_app_state` ghi cảnh báo và Kokoro không dùng được. Từ U7t2 (`4873af3b`) `data/models-manifest.json` có mục `models/af_heart.bin` (nhóm `tts-kokoro`, không bắt buộc, SHA-256 ghim) nên `scripts/models.mjs` tải được; chưa có lần tải thật hay log khởi động của bản cài nào xác nhận Kokoro có voice embedding. `models/kokoro-v1.0.onnx` vẫn không có trong manifest.
8. Dựng `AppState`. `ActiveRecallManager::new()` tạo trie rỗng; trie chỉ được nạp lười từ SQLite khi có lượt chat và tính năng đang bật (`liva-native-core/src/active_recall.rs#ActiveRecallManager::refresh_from_db`).

Dịch vụ nền (`spawn_background_services`): chiếu event→vector; quét retention chỉ khi có policy opt-in; tự nạp model router khi `ai.provider` là `local` (`liva-native-core/src/lib.rs#load_configured_router_model`) rồi làm nóng — prefill persona vào KV cache, tắt bằng `LIVA_LLM_WARMUP=0` (`liva-native-core/src/lib.rs#warm_up_router_prefix`); từ N16 (`16719925`) warm-up nạp KV persona từ file `data/kv_cache/` nếu có và lưu lại nếu chưa (tắt bằng `LIVA_KV_CACHE_FILE=0`, xem [harness](../01-kien-truc/05-harness-va-system-prompt.md) mục 8); từ N28 (`158545ea`) một tác vụ chạy một lần đọc Sirius/Vega vào sổ báo cáo (`liva-native-core/src/learning_hub.rs#run_on_boot`, tắt khi không đặt `SIRIUS_HUB`/`VEGA_HUB`); sau lần tự nạp đó, nếu provider là local mà engine vẫn trống thì ghi một báo cáo `important` vào sổ Lyra (`liva-native-core/src/boot.rs#report_if_router_model_missing`, `kind = model_load_failed`, tiêu đề không chứa đường dẫn, đường dẫn nằm trong `body` mã hoá); từ U29 (`604bf4e2`) vòng lặp chủ động (`liva-native-core/src/proactive.rs#spawn`, bước 3c, **tắt mặc định**: chỉ chạy khi `LIVA_PROACTIVE=1`; mỗi `LIVA_PROACTIVE_TICK_SECS` giây, tối thiểu 10, mặc định 600, tick đầu đến sau một khoảng; ngân sách `LIVA_PROACTIVE_MAX_PER_HOUR` = 6 và `LIVA_PROACTIVE_MAX_PER_DAY` = 48 tick chạy thật; governor báo tải vượt ngưỡng thì bỏ tick mà không tốn ngân sách; **[MỘT PHẦN]**, một tình huống duy nhất: có báo cáo `urgent` chưa đọc thì ghi một báo cáo `important` `proactive_reminder`, một lần cho mỗi sự kiện; chưa có log của một lần chạy thật); hạ lớp GPU khi có game (`LIVA_GAME_N_GPU_LAYERS`); API OpenAI nếu bật; dỡ model thoại khi rảnh (`LIVA_MODEL_IDLE_TIMEOUT_SECS`, mặc định 300 s); bot Telegram khi có token; bước `5c` mở máy chủ Body Link v1 khi `LIVA_CUP_ENABLE` bật (`liva-native-core/src/cup/mod.rs#serve_global_with_app_state_until_cancelled`, lưu tin cậy AES-256-GCM tại `<data_dir>/cup_trust.enc` qua `liva-native-core/src/cup/store.rs#CupTrustStore::load_or_init`, mặc định `127.0.0.1:9443` trước khi có quy tắc tường lửa bộ cài Q8); checkpoint WAL định kỳ (`LIVA_WAL_CHECKPOINT_INTERVAL_SECS`, mặc định 900 s); bộ thu thập bộ nhớ thị giác chỉ-chữ U20 (`liva-native-core/src/visual_memory/collector.rs#spawn_background_collector`, bước 9b, **tắt mặc định fail-closed** theo tệp `consent.json` tại đường dẫn tuyệt đối đã ghim lúc khởi động `liva-native-core/src/consent.rs#pin_consent_file_path_at_boot`, tự đồng bộ chốt thu hồi tồn đọng từ tệp đánh dấu và bảng SQLite `visual_consent_guard`, tự tạm dừng khi game mode và huỷ sạch trên shutdown). Lợi ích của làm nóng: chú thích ở `liva-native-core/src/llm/engine.rs#LlamaRouterManager::warm_up_prefix` ghi lượt nguội 101–149 s, lượt ấm 2–5 s (đo 10/10/2026, CPU, build debug).

## 4. Định tuyến lệnh

`liva-native-core/src/lib.rs#handle_command_as` gọi `liva-native-core/src/authorization/mod.rs#authorize_command` rồi chuyển sang `liva-native-core/src/lib.rs#handle_command`, nơi tách theo miền:

| Miền | Nhận diện | Module | Ví dụ lệnh |
|---|---|---|---|
| Thị giác | tiền tố `vision:` | `liva-native-core/src/commands/vision.rs#handle` | `capture`, `add_region`, `remove_region`, `get_changed_regions`, `set_config`, `ask`, `governor_status` |
| Thoại | tiền tố `voice:` | `liva-native-core/src/commands/voice.rs#handle` | `stt_start`, `stt_chunk`, `stt_flush`, `stt_stop`, `set_language`, `list_vieneu_voices`, `set_vieneu_voice`, `tts_speak`, `tts_stop` |
| Đồng ý | tiền tố `consent:` | `liva-native-core/src/commands/consent.rs#handle` | `get`, `grant`, `revoke` (tắt + xoá byte-level `visual_observations`), `stats`, `purge`; chỉ cửa sổ dashboard (`liva-native-core/src/authorization/mod.rs#DASHBOARD_COMMANDS`) |
| Chẩn đoán (R6-5, `64caa8c0`) | tiền tố `diagnostics:` | `liva-native-core/src/commands/diagnostics.rs#handle` | `log_info`: chỉ trả đường dẫn thư mục log, tên và dung lượng file; không đọc nội dung, không gửi đi đâu (mục 9) |
| Body Link v1 (M19 B6a, `65aa7b80`; mở rộng M38 `MIC_STATUS`) | tiền tố `cup:` | `liva-native-core/src/commands/cup.rs#handle` | `cup:pair_start`, `cup:pair_cancel`, `cup:status` (gồm `micMuted: bool \| null`, `micMuteSeq`, `statusSeq` từ `liva-native-core/src/cup/server.rs#MicMuteTracker::apply` và kênh `liva-native-core/src/cup/mod.rs#subscribe_cup_status`), `cup:unpair` (`liva-native-core/src/cup/server.rs#CupHandle::unpair_async`: xoá chứng chỉ ghép đôi và ngắt phiên ngay, nhưng **giữ nguyên lịch sử hội thoại `cup-{device_id}`**, không tự xoá); chỉ cửa sổ dashboard (`liva-native-core/src/authorization/mod.rs#DASHBOARD_COMMANDS`), không có lệnh bật lại mic cốc từ xa |
| CUA | tiền tố `cua:` | `liva-native-core/src/commands/cua.rs#handle` | `list_windows`, `execute_action`, `emergency_stop`, `inspect_ui_tree`, `list_devices`… |
| Cấu hình, task, setup, tích hợp, nhắn tin, skill, MCP | danh sách `owns()` của từng module | `commands::{config, task, setup, integrations, messaging, skill_store, mcp}` | tên phẳng như `ping`, `get_config` |
| LLM | `owns()` | `commands::llm` | `chat:completion`, `task_plan_chat`, `llm:swap_model`, `llm:cancel` |
| Sổ báo cáo (N22a, `750d3e1d`; mở rộng M42) | `owns()` | `liva-native-core/src/commands/reports.rs#handle` | `reports:list` (`limit` mặc định 50, tối đa 200; `unread_only`; `level` tuỳ chọn `info`/`important`/`urgent`), `reports:mark_read` (`id` hoặc `all`), `reports:refresh_learning` (N28: đọc lại Sirius/Vega, chỉ công cụ đọc), `reports:export_daily_summary` (N22 điều kiện 4: xuất tóm tắt ngày chỉ-metadata vào `<vault>/Lyra_Reports/YYYY-MM-DD.md`, mặc định tắt sau `LIVA_REPORT_OBSIDIAN_DAILY`, hỗ trợ `dryRun: true`); chỉ cửa sổ dashboard (`liva-native-core/src/authorization/mod.rs#DASHBOARD_COMMANDS`) |
| Bộ nhớ | `owns()` (`liva-native-core/src/commands/memory.rs#OWNED`) | `commands::memory` | `memory:set_fact`, `memory:search_hybrid`, `get_memory_data` |

Không có miền `db:*`. Lệnh không khớp miền nào trả `Unknown command`. Trước khi gọi LLM, `chat:completion` thử `ActiveRecallManager::try_intercept_turn` (`liva-native-core/src/lib.rs#handle_chat_completion_scoped`); khi tính năng tắt, bước này trả `None` ngay.

## 5. LLM: engine dùng chung và actor

`liva-native-core/src/llm/service.rs#LlmService::require_router` trả engine llama.cpp (`Arc<tokio::sync::Mutex<LlamaRouterManager>>`). Mọi việc cần model đi qua engine này: nạp/tráo model, `chat:completion`, `task_plan_chat`, `vision:ask`, chọn tool. Trước khi nạp, file GGUF được kiểm SHA-256 với manifest nhúng trong binary (`liva-native-core/src/artifact_trust.rs#verify_model_artifact`).

Từ `3e4a3ba1` (N14) engine có thêm: trần token sinh mỗi lượt (`liva-native-core/src/llm/engine.rs#max_new_tokens`, gộp `LIVA_LLM_MAX_TOKENS`, `request_max_tokens` và phần ngữ cảnh còn lại), kết quả trả `StopReason` (`liva-native-core/src/llm/engine.rs#StopReason`), và cờ `can_shift_kv` tính lúc nạp model từ kiểu RoPE (chỉ `Norm`/`NeoX` được dời KV); model không dời được thì `prune_kv_cache` bỏ qua việc cắt và chỉ ghi cảnh báo. Từ R4-4 (`3eaa616e`) cùng nguyên tắc áp cho `reuse_kv_prefix` với model có bộ nhớ không cắt được giữa chừng (lai attention và hồi quy, kiểu Qwen3.5): cắt KV thất bại thì xoá toàn bộ KV, `last_tokens` rỗng và prefill lại từ đầu, không để `last_tokens` lệch KV thật; test chạy trên bộ giả, chưa chạy với model lai thật. Vị trí giữ lại khi cắt không nhỏ hơn số token đã warm-up (`liva-native-core/src/llm/engine.rs#prune_keep_position`). Từ N16 và N27e engine có thêm file KV persona trên đĩa (`liva-native-core/src/llm/kv_cache_file.rs`) và `liva-native-core/src/llm/engine.rs#LlamaRouterManager::with_kv_snapshot` (chụp KV vào RAM quanh lời gọi phụ của tiến hoá và thị giác); từ N27g (`195fb46c`) `with_kv_snapshot` chỉ khôi phục khi khoá N16 (`KvCacheKey`) trước và sau lời gọi phụ bằng nhau; từ N16b (`38ca1dd4`) sau tự tráo router/expert engine làm nóng lại persona (nạp file KV nếu có; `LIVA_LLM_WARMUP=0` tắt). Công cụ đo của N27 là hai binary `kv_snapshot_probe` (`liva-native-core/src/bin/kv_snapshot_probe.rs`) và `kv_side_call_probe` (`liva-native-core/src/bin/kv_side_call_probe.rs`, N27g, đo lượt chat sau lời gọi phụ với model thật), cả hai khai báo thêm ở `liva-native-core/Cargo.toml`. Chi tiết và số đo ở [harness](../01-kien-truc/05-harness-va-system-prompt.md) mục 8. Dựng prompt cho đường chat nằm ở `liva-native-core/src/llm/prompt/chat_prompt.rs` (N10b–N10d); cùng file có trần độ dài kết quả công cụ lúc chèn vào lịch sử (N26: `liva-native-core/src/llm/prompt/chat_prompt.rs#cap_tool_result`, 1 500 ký tự; kết quả cũ rút xuống 300 ký tự chỉ khi `liva-native-core/src/agent/state.rs#trim_messages` cắt bậc; cả hai trần chưa đo). Từ N25 engine có thêm `liva-native-core/src/llm/engine.rs#LlamaRouterManager::prefill_ahead_budgeted` (chỉ prefill phần đuôi khác KV, không sinh token, huỷ được giữa các khúc `n_ubatch`) và `liva-native-core/src/llm/mod.rs#chat_messages_from_state` (hàm dựng tin dùng chung với đường thoại); đường gọi nó ở mục 6.

`LlmService` cũng `Deref` sang `liva_llm::LlmActorHandle`, nhưng ở HEAD không có call-site `generate_text*` nào trong `liva-native-core/src` hay `liva-desktop/src-tauri/src`; chỉ `crates/liva-tools` dùng. Hàng đợi ưu tiên và cơ chế ngắt theo ưu tiên vì vậy là **[THIẾU]** trên đường mặc định (chi tiết ở [liva-llm](./03-liva-llm.md)). Lịch sử: từ `f041c08` tới 10/10/2026 actor giữ một engine không bao giờ được nạp model nên mọi câu trả lời là `"Simulated response to: <prompt>"`.

## 6. Đường ống thoại

Tần số lấy mẫu 16 kHz. Mỗi thành phần chỉ bật khi có file model; thiếu model thì ghi `WARN` và trường tương ứng là `None` (`liva-native-core/src/webrtc/session.rs#VoiceRuntimeComponents::load`).

| Bước | Thành phần | Model / cấu hình | Trạng thái |
|---|---|---|---|
| Khử vọng | `SelfEchoCanceller` (crate `sonora` 0.3, AEC3, `TransparentModeType::Hmm`) | `LIVA_AEC_ENABLED`; mặc định bật trên Windows, tắt ở nền tảng khác (`liva-native-core/src/webrtc/session.rs:20-24`). Từ C31b (`917cad37`): tham chiếu TTS nạp theo nhịp khung loa 100 ms qua `liva-native-core/src/webrtc/pipeline.rs#emit_speaker_clause_frames` (đệm đầu 2 khung, trì hoãn `TtsCompleted` tới khi phát xong) và loopback OS bỏ qua khoảng im lặng tuyệt đối (`liva-native-core/src/webrtc/aec.rs#SelfEchoCanceller::push_os_loopback_render`) | **[OK]** trên Windows, **[MỘT PHẦN]** nơi khác |
| Khử nhiễu | `GtcrnDenoiser` | `models/gtcrn_simple.onnx` (`liva-native-core/src/webrtc/denoise.rs#resolve_model_path`), `LIVA_DENOISE_ENABLED`; thiếu file model thì thành phần là `None` | **[OK]** |
| Cổng từ đánh thức | `WakeGate` (`liva-native-core/src/wake.rs#WakeGate::from_env`) | `LIVA_WAKE_MODE` (mặc định `off`), cụm mặc định `DEFAULT_WAKE_PHRASES` (nhóm `hey lyra`/`lyra` + biến thể C12 + `lyra oi`/`chao lyra`/`hey liva`, so khớp theo ranh giới từ), cửa sổ `LIVA_WAKE_WINDOW_SECS` mặc định 45 s; chế độ dùng model cần file classifier | **[MỘT PHẦN]** |
| Phát hiện tiếng nói | `VadEngine` (Silero) | `models/silero_vad_v6.onnx` (`liva-native-core/src/webrtc/vad.rs#resolve_model_path`); khung 512 mẫu (32 ms) ghép 64 mẫu ngữ cảnh trượt ở 16 kHz (`[1, 576]`, 32 mẫu ở 8 kHz) và xoá ngữ cảnh cùng trạng thái RNN khi reset phiên (`liva-native-core/src/webrtc/vad.rs#VadEngine::reset`), thăm dò khoảng lặng ở khung 6 (~192 ms), kết thúc lượt ở khung 14 (~448 ms), đổi được qua `LIVA_VAD_*` (`liva-native-core/src/webrtc/vad.rs#VadConfig::from_env`); thiếu file model thì không có VAD | **[OK]** |
| Cổng ngắt lượt | `SmartTurnClassifier` (Smart Turn v3.2) | `models/smart_turn_v3.2_cpu.onnx` (`liva-native-core/src/webrtc/turn_shadow.rs#resolve_model_path`); ngưỡng xác suất ở [liva-core-types](./04-liva-core-types.md). Hằng `SLA_DEADLINE_MS = 225.0` là mục tiêu thiết kế, chưa đo trên đường thật (`liva-native-core/src/webrtc/turn_taking.rs#SLA_DEADLINE_MS`); thiếu file model thì lượt thoại chỉ dùng VAD. Mô hình chỉ rút ngắn lượt (`p > 0.92`); từ R5-3 (`cf9c5299`) có thêm cờ `LIVA_TURN_EXTEND_ENABLED` (tắt mặc định, chưa đo trên giọng thật) cho `TurnAudioBuffer` giữ lượt tối đa 3000 ms khi lần hỏi gần nhất trả `p < 0.50` (`liva-native-core/src/webrtc/turn_taking.rs#TURN_EXTEND_MAX_MS`). `ActiveTurnGate` đã bị gỡ ở R55 (`11da2489`) | **[OK]** |
| Prefill từ bản STT tạm (N25) | `liva-native-core/src/webrtc/prefill_ahead.rs` (quyết định thuần, bộ lập lịch huỷ) và `liva-native-core/src/webrtc/pipeline.rs#WebRTCActor::handle_speculative_prefill` | `LIVA_SPECULATIVE_PREFILL` (tắt mặc định); bản tạm lấy từ mốc `LIVA_VAD_SPECULATIVE_FRAMES`. Chưa đo trên máy thật; chi tiết ở [mô hình actor](../01-kien-truc/02-nguyen-ly-cognitive-actor.md) mục 4 | **[MỘT PHẦN]** |
| Nhận dạng | Parakeet cho tiếng Việt (mặc định), `LIVA_STT_VI_ENGINE=nemotron` để đổi (`liva-native-core/src/stt/mod.rs#prefers_parakeet_vi`) | `LIVA_PARAKEET_MODEL_PATH`. Từ R31 (`e1aac80a`) khúc mic trực tiếp không còn chạy suy luận Parakeet và bản tạm/bản cuối xoá bộ đệm trước khi nạp cả câu (`liva-native-core/src/stt/mod.rs#SttManager::feed_live_chunk`, `#SttManager::feed_full_utterance`; chi tiết ở [mô hình actor](../01-kien-truc/02-nguyen-ly-cognitive-actor.md) mục 4); chưa đo CPU tiết kiệm | **[OK]** |
| Tổng hợp | Piper, dự phòng Kokoro; VieNeu bật bằng `LIVA_TTS_VIENEU` hoặc cấu hình (`liva-native-core/src/tts/mod.rs#vieneu_settings`); kèm luồng viseme cho avatar | `LIVA_TTS_MODEL_PATH`, `LIVA_VIENEU_MODEL_DIR` | Piper/Kokoro **[OK]**, VieNeu **[MỘT PHẦN]** |

## 7. Bảo vệ và cách ly

- **Kiểm quyền lệnh** — **[OK]** cho cả vỏ Tauri và đường stdin: `authorize_command` so lệnh với danh sách cho phép của từng `CommandPrincipal`. Từ M13c (`9ba6679e`) đường stdin qua bước này với `CommandPrincipal::LocalCli` (`liva-native-core/src/main.rs#run_stdin_loop`); `LocalCli` được mọi lệnh trừ nhóm `cup:*` (mục 1).
- **Trung hoà dấu phân cách prompt** — **[OK]**: `liva-native-core/src/llm/prompt/persona.rs#sanitize_untrusted` đổi ký tự `<` mở đầu của 14 chuỗi cấm (`liva-native-core/src/llm/prompt/persona.rs#FORBIDDEN_SEQUENCES`: dấu lượt ChatML, Gemma và các thẻ đóng dữ liệu) thành `&lt;`, giữ nguyên chữ để vẫn đọc được. Được gọi khi ráp tin nhắn không tin cậy vào prompt trong `liva-native-core/src/llm/prompt/mod.rs`.
- **Tìm file qua SmartDrive-OS (N29)** — **[MỘT PHẦN]**: `liva-native-core/src/smart_drive.rs#find_file_tool` đưa vào catalog công cụ `find_file`, chỉ gọi `ssd_search` của SmartDrive-OS qua MCP client sẵn có; chỉ có mặt khi cấu hình MCP có server SmartDrive (xem [cấu hình](../03-phat-trien-van-hanh/01-cau-hinh-va-bien-moi-truong.md)). Chỉ đọc và tự chạy; `ssd_clean` và `ssd_auto_organize` không được nối. Chưa chạy với SmartDrive-OS thật.
- **Job Object cho tiến trình phụ** — **[THIẾU]**: `liva-native-core/src/llm/sidecar.rs` có `WindowsProcessGuard` tạo Job Object với `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` và trần bộ nhớ job/tiến trình `DEFAULT_JOB_MEMORY_LIMIT_BYTES` = 512 MiB (`liva-native-core/src/llm/sidecar.rs#DEFAULT_JOB_MEMORY_LIMIT_BYTES`), cùng `LlamaSidecarSupervisor`. Không có call-site ngoài file đó, `llm/mod.rs` (re-export) và test; chưa tiến trình phụ nào được spawn, và code không dùng `CREATE_SUSPENDED`. Thiếu: nơi spawn sidecar và gọi `assign_process`.
- **Actor phiên hội thoại** — **[THIẾU]**: `liva-native-core/src/agent/session_actor.rs#SessionMessage` có biến thể `ExecuteTurn { request: Box<SessionTurnRequest>, stream_tx, responder }`, hộp thư `DEFAULT_MAILBOX_CAPACITY` = 64 (`liva-native-core/src/agent/session_actor.rs#DEFAULT_MAILBOX_CAPACITY`). `SessionActor`/`SessionManager` chỉ được dùng trong test.
- **Module thử nghiệm** — **[MỘT PHẦN]**: Cargo feature `experimental` (`liva-native-core/Cargo.toml:139`) mới đưa `evolution/`, `passive/` (hook bàn phím/chuột) và `agent/dispatcher.rs` vào build (`liva-native-core/src/lib.rs#evolution`, `liva-native-core/src/lib.rs#passive`). Build mặc định không có chúng.

## 8. Hạn chế đã biết

- Hàng đợi ưu tiên `liva-llm` không được dùng trên đường chạy mặc định; các lệnh cần model xếp hàng trên một `Mutex` engine, không có ngắt theo mức ưu tiên. Huỷ một lượt đang sinh chỉ qua `llm:cancel`, gọi `liva-native-core/src/llm/engine.rs#request_cancel`; từ N11 (`92850962`) lệnh này huỷ theo vé của từng lượt (mọi lượt đã cấp vé tới lúc đó, kể cả lượt đang chờ khoá), không còn là cờ toàn cục bị xoá khi vào lượt mới.
- Đường stdin không xác thực bên gọi: tiến trình nào giữ stdin cũng có đúng quyền của `CommandPrincipal::LocalCli`, tức mọi lệnh trừ nhóm `cup:*` (nhóm này bị chặn để bảo vệ mã ghép đôi và cặp khoá tin cậy, `liva-native-core/src/authorization/mod.rs#authorize_command`); ngoài ra chỉ có trần 16 MiB/dòng và 32 lệnh đồng thời (mục 1).
- Sidecar Job Object và `SessionActor` là code mồ côi (mục 7).
- Mốc `T_gate ≤ 225 ms` chưa có số đo. Commit `2772cf35` thêm bộ đo bốn mốc mỗi lượt thoại (`liva-native-core/src/webrtc/pipeline.rs#TurnMilestone::fire`), nhưng chưa có kết quả đo được ghi lại.

## 9. Log cục bộ (R6-5)

**[MỘT PHẦN]** Từ `64caa8c0` (R65), binary độc lập ghi log đồng thời ra stderr và ra file xoay vòng không ANSI, cùng bộ lọc `RUST_LOG` (`liva-native-core/src/main.rs#async_main`, writer `liva-native-core/src/logging.rs#RotatingLog::default_location`). Thư mục là `<data_dir>/logs` (`liva-native-core/src/logging.rs#log_dir`), mỗi file tối đa `MAX_LOG_FILE_BYTES` = 2 MiB, giữ tối đa `MAX_LOG_FILES` = 5 file (`liva.log` là file hiện tại, `liva.1.log` … cũ dần); hai con số này đều ghi trong mã là chưa đo. Không có đường nào tự gửi log ra ngoài: người dùng lấy file bằng tay, và lệnh `diagnostics:log_info` (chỉ cửa sổ dashboard) chỉ trả đường dẫn và dung lượng. Từ `d39257ec` (R65b) log mức `info` trở lên không chứa lời người dùng hay nội dung trả lời, có test chặn (`liva-native-core/tests/log_privacy_tests.rs`). Chưa làm: vỏ Tauri vẫn khởi tạo `tracing` riêng (`liva-desktop/src-tauri/src/lib.rs`) và không ghi file này, nên bản desktop chưa có log file; việc người dùng thật gửi log khi báo lỗi chưa có bằng chứng.

## Liên quan

- [liva-storage](./02-liva-storage.md) — SQLite, sqlite-vec, `FactTrie`, DbActor
- [liva-llm](./03-liva-llm.md) — actor và hàng đợi ưu tiên
- [liva-core-types](./04-liva-core-types.md) — kiểu dùng chung, `CommandPrincipal`
- [liva-cua](./05-liva-cua.md) — tự động hoá desktop
- [liva-desktop/src-tauri](./07-liva-desktop-src-tauri.md) — vỏ Tauri, Stronghold
- [Giao thức IPC](../01-kien-truc/04-giao-thuc-ipc-tauri-v2.md) — hình dạng lệnh và phản hồi
- [Kiến trúc bộ nhớ đa tầng](../01-kien-truc/03-kien-truc-bo-nho-da-tang.md) — bảng, mã hoá, RAG
- [Cấu hình và biến môi trường](../03-phat-trien-van-hanh/01-cau-hinh-va-bien-moi-truong.md) — danh mục `LIVA_*`
