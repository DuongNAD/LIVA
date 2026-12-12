---
title: "Cấu hình và biến môi trường"
updated: 2026-12-12
commit: 9310d97b
status: living
covers:
  - .env.example
  - liva-native-core/Cargo.toml
  - liva-native-core/src/logging.rs
  - liva-native-core/src/webrtc/turn_taking.rs
  - liva-native-core/src/webrtc/prefill_ahead.rs
  - liva-native-core/src/paths.rs
  - liva-native-core/src/boot.rs
  - liva-native-core/src/lib.rs
  - liva-native-core/src/llm/engine.rs
  - liva-native-core/src/llm/tool_calling.rs
  - liva-native-core/src/webrtc/vad.rs
  - liva-native-core/src/webrtc/session.rs
  - liva-native-core/src/wake.rs
  - liva-native-core/src/cup/mod.rs
  - liva-native-core/src/cup/server.rs
  - liva-native-core/src/consent.rs
  - liva-native-core/src/openai_api.rs
  - liva-native-core/src/reports.rs
  - liva-native-core/src/learning_hub.rs
  - crates/liva-cup-bridge/src/lib.rs
---

# Cấu hình và biến môi trường

Tài liệu này liệt kê mọi biến môi trường mà mã Rust được build (lõi `liva-native-core`, các crate trong `crates/`, vỏ `liva-desktop/src-tauri`) thực sự đọc tại commit `9310d97b` (đối soát `D62`, tiếp nối `D55`), kèm giá trị mặc định và chỗ đọc trong mã. Danh mục được dựng bằng cách quét mọi lệnh `std::env::var`, `std::env::var_os` và các hàm bọc của nó (`git grep -ohE 'LIVA_[A-Z0-9_]+' -- liva-native-core/src crates liva-desktop/src-tauri`); khi tài liệu và mã khác nhau thì mã đúng. Phần cuối nói về các biến đã bỏ, biến chỉ dùng trong test/probe không build, và các biến có trong `.env.example` nhưng không có tác dụng lúc chạy.

## 1. Nguyên tắc nạp cấu hình

- Tiến trình Rust **không** đọc file `.env`: không có crate `dotenv` trong workspace, và `scripts/start_all.ps1` cũng không nạp nó. Biến phải có sẵn trong môi trường của tiến trình (đặt trong PowerShell bằng `$env:LIVA_X = "..."`, hoặc do tiến trình cha truyền vào). `.env.example` chỉ là bản mẫu để đọc.
- Biến bật/tắt thường đi qua `liva-native-core/src/lib.rs#env_flag`: nhận `1/true/yes/on` và `0/false/no/off` (không phân biệt hoa thường), chuỗi rỗng dùng mặc định, giá trị khác ghi cảnh báo rồi dùng mặc định. Một số biến cũ tự so chuỗi; cột "Mặc định" bên dưới ghi rõ khi cách đọc khác.
- Thiết lập của người dùng (thư mục model, model router/expert/mmproj, giọng TTS…) nằm trong `liva-config.json`, không nằm trong biến môi trường. Lõi đọc file này qua `liva-native-core/src/paths.rs#config_file_path`.

## 2. Nơi lưu cấu hình và dữ liệu

`liva-native-core/src/paths.rs#data_dir` chọn thư mục dữ liệu theo thứ tự:

1. Thư mục chứa `data/liva-config.json` khi tìm thấy ở thư mục hiện tại, `..` hoặc `../..` — trường hợp chạy trong cây nguồn (`liva-native-core/src/paths.rs#CONFIG_REL_PATH`).
2. `<gốc người dùng>\data`, với gốc người dùng lấy từ `liva-native-core/src/paths.rs#user_home_dir`: `LIVA_HOME` nếu đặt; không thì `%LOCALAPPDATA%\com.liva.cognitive-os` (`liva-native-core/src/paths.rs#APP_DATA_DIR_NAME`); nếu chỉ thư mục cũ `%LOCALAPPDATA%\LIVA` còn dữ liệu thật thì dùng nó (`liva-native-core/src/paths.rs#LEGACY_DATA_DIR_NAME`).
3. `data` tương đối, khi không xác định được hai chỗ trên.

Các đường dẫn suy ra từ đó:

| Thứ | Mặc định | Nguồn |
|---|---|---|
| File cấu hình | `<data_dir>/liva-config.json` | `liva-native-core/src/paths.rs#config_file_path` |
| Database SQLite | `<data_dir>/agents/liva_core/structured_memory.sqlite` (ghi đè bằng `LIVA_DB_PATH`) | `liva-native-core/src/boot.rs#build_app_state` |
| Thư mục model LLM | `ai.localModelsDir` trong config; trống thì `<cha của data_dir>/models/llm` | `liva-native-core/src/paths.rs#configured_models_dir`, `liva-native-core/src/paths.rs#models_dir_fallback` |
| Vault Obsidian | `teamwork_projects/obsidian_llm_wiki/vault` nếu tồn tại, không thì `<cha của data_dir>/vault` (ghi đè bằng `LIVA_VAULT_PATH`) | `liva-native-core/src/paths.rs#default_vault_path` |
| Khoá thiết bị | `.device_key` cạnh file DB, niêm phong DPAPI | `liva-native-core/src/keystore.rs#DEVICE_KEY_FILE` |

`data/liva-config.json` trong repo đặt `ai.localModelsDir = "E:\\AI_Models"` (`data/liva-config.json:7`); trên máy không có ổ đó, sửa trường này hoặc dùng `--llm-dir` khi tải model.

## 3. Danh mục biến môi trường

Nhãn trạng thái chỉ ghi khi mức nối dây không hiển nhiên. Đường dẫn trong cột "Nguồn" tính từ gốc repo.

### 3.1. Đường dẫn và lưu trữ

| Biến | Mặc định | Ý nghĩa | Nguồn |
|---|---|---|---|
| `LIVA_HOME` | (không đặt) | Gốc dữ liệu người dùng, ưu tiên hơn `%LOCALAPPDATA%` | `liva-native-core/src/paths.rs#user_home_dir` |
| `LOCALAPPDATA` | do Windows đặt | Dùng để dựng `%LOCALAPPDATA%\com.liva.cognitive-os` | `liva-native-core/src/paths.rs#user_home_dir` |
| `XDG_DATA_HOME` / `HOME` | do hệ điều hành Unix đặt | Dự phòng đường dẫn tuyệt đối trên Unix để ghim tệp đồng ý `consent.json` (fail-closed, không bao giờ rơi về `./data/consent.json`; ưu tiên sau `db_path` và `LIVA_HOME`) | `liva-native-core/src/consent.rs#resolve_consent_file_path_from_env`, `liva-native-core/src/consent.rs#consent_file_path` |
| `LIVA_DB_PATH` | `<data_dir>/agents/liva_core/structured_memory.sqlite` | Đường dẫn file SQLite | `liva-native-core/src/boot.rs#build_app_state` |
| `LIVA_DB_IN_MEMORY` | `false` | `true` → DB chỉ trên RAM, không sinh khoá thiết bị (dùng cho test/CI) | `liva-native-core/src/boot.rs#build_app_state` |
| `LIVA_DB_READER_POOL_SIZE` | `4` | Số kết nối đọc; ngoài khoảng 1–64 thì dùng 4. Ưu tiên hơn `LIVA_DB_READERS` | `liva-native-core/src/db.rs#get_reader_pool_size` |
| `LIVA_DB_READERS` | `4` | Tên cũ của biến trên | `liva-native-core/src/db.rs#get_reader_pool_size` |
| `LIVA_WAL_CHECKPOINT_INTERVAL_SECS` | `900` | Chu kỳ checkpoint WAL nền | `liva-native-core/src/boot.rs#spawn_background_services` |
| `LIVA_VAULT_PATH` | `default_vault_path()` | Vault Obsidian cho MCP server | `liva-native-core/src/boot.rs#build_app_state` |
| `LIVA_SKILLS_DIR` | `skills` | Thư mục skill | `liva-native-core/src/commands/skill_store.rs#skills_root` |

### 3.2. Bảo mật

| Biến | Mặc định | Ý nghĩa | Nguồn |
|---|---|---|---|
| `LIVA_ENCRYPTION_KEY` | không đặt → khoá thiết bị | Passphrase mã hoá facts và dữ liệu cá nhân. Không đặt (hoặc bằng khoá công khai `"0"×32`) thì lõi sinh khoá thiết bị, niêm phong DPAPI vào `.device_key`. Ở chế độ in-memory thì dùng thẳng giá trị env hoặc khoá mặc định | `liva-native-core/src/lib.rs#resolve_and_rekey`, `liva-native-core/src/crypto.rs#DEFAULT_ENCRYPTION_KEY` |
| `LIVA_ENCRYPTION_KEY_OLD` | (không đặt) | Khoá cũ khi xoay khoá: dữ liệu giải bằng khoá này rồi mã lại bằng khoá hiện hành | `liva-native-core/src/lib.rs#resolve_and_rekey` |
| `LIVA_STRONGHOLD_PASSWORD` | không đặt → bí mật máy (DPAPI) | Mật khẩu vault của vỏ desktop | `liva-desktop/src-tauri/src/lib.rs#get_vault_key` |
| `LIVA_STRONGHOLD_SALT` | nhãn `VAULT_SALT_LABEL` | Salt Argon2id, chỉ dùng khi đặt `LIVA_STRONGHOLD_PASSWORD` | `liva-desktop/src-tauri/src/lib.rs#get_vault_key`, `liva-desktop/src-tauri/src/lib.rs#VAULT_SALT_LABEL` |

### 3.3. Mạng, runtime và log

| Biến | Mặc định | Ý nghĩa | Nguồn |
|---|---|---|---|
| `LIVA_OPENAI_PORT` | (không đặt) → tắt | **[MỘT PHẦN]** Bật bề mặt HTTP tương thích OpenAI; bắt buộc kèm `LIVA_OPENAI_TOKEN`, từ chối `Origin`, kiểm `Host` loopback khi bind loopback, đòi `Content-Type: application/json` và giới hạn thân request (kể cả chunked) ở `4 MiB` | `liva-native-core/src/openai_api.rs#configured_addr` |
| `LIVA_OPENAI_TOKEN` | (không đặt; bắt buộc khi bật `LIVA_OPENAI_PORT`, tối thiểu `32` ký tự) | Bearer token xác thực `Authorization: Bearer …` (so sánh thời gian hằng) cho bề mặt HTTP OpenAI; thiếu biến hoặc ngắn hơn `MIN_TOKEN_LEN` (`32` ký tự) thì API không khởi động và ghi một dòng `WARN` (không in token) | `liva-native-core/src/openai_api.rs#OPENAI_TOKEN_ENV`, `liva-native-core/src/openai_api.rs#MIN_TOKEN_LEN` |
| `LIVA_SERVER_HOST` | `127.0.0.1` | Địa chỉ bind của bề mặt trên | `liva-native-core/src/openai_api.rs#configured_addr` |
| `LIVA_CUP_ENABLE` | `false` (tắt) | Bật máy chủ Body Link v1 (TLS 1.3 + mTLS + ghép đôi SPAKE2); trạng thái tin cậy lưu tại `<data_dir>/cup_trust.enc` (AES-256-GCM, chế độ `0o600`/`0o700` trên Unix; DACL bảo vệ chỉ người dùng hiện tại `D:P` trên tệp lẫn thư mục chứa và đổi tên nguyên tử `MoveFileExW` trên Windows); `device_id` tối đa `64` byte, có trần kết nối theo IP và giới hạn tần suất kết nối lại theo thiết bị (`liva-native-core/src/cup/server.rs#CupConfig::for_bind`). Gỡ ghép đôi (`cup:unpair`) xoá thiết bị khỏi `cup_trust.enc` và ngắt phiên đang mở nhưng **giữ nguyên lịch sử hội thoại `cup-{device_id}`** (không tự xoá) | `liva-native-core/src/cup/mod.rs#CUP_ENABLE_ENV`, `liva-native-core/src/cup/store.rs#CupTrustStore::load_or_init`, `liva-native-core/src/cup/store.rs#build_owner_only_sddl`, `liva-native-core/src/cup/server.rs#CupHandle::unpair_async` |
| `LIVA_CUP_BIND` | `127.0.0.1:9443` | Địa chỉ bind của máy chủ Body Link v1 khi `LIVA_CUP_ENABLE` bật; mặc định loopback (`127.0.0.1`, không cần tường lửa). Trên Windows hỗ trợ `lan` / `lan:<port>` (tự chọn IPv4 RFC1918 trên card profile `Private`) hoặc IP `Private` cụ thể; từ chối `0.0.0.0`, `[::]` và mọi card `Public`; tạo quy tắc Windows Firewall `profile=private remoteip=localsubnet edge=no` khoá theo `current_exe()` (nếu người dùng bấm Cancel UAC thì tự hạ về loopback và ghi rõ lý do trong `cup:status`), đồng thời giữ máy không ngủ qua `SetThreadExecutionState` trên luồng OS cố định khi có phiên Cốc. **Giới hạn đã biết:** vì quy tắc khoá `remoteip=localsubnet` và chỉ nhận mạng `Private`, Pi ở subnet khác (mạng khách, mesh tách lớp mạng) sẽ không nối được | `liva-native-core/src/cup/mod.rs#configured_bind_addr`, `liva-native-core/src/cup/mod.rs#CUP_BIND_ENV`, `liva-native-core/src/cup/win_net.rs#resolve_cup_bind_addr` |
| `LIVA_CUP_ADVERTISE_HOST` | suy từ `LIVA_CUP_BIND` | Chỉ đặt vào trường `host` trong URI của mã QR (`liva-pair://v1?host=…`) khi máy chủ bind trên địa chỉ LAN hoặc tunnel; không đi vào dữ liệu mật mã SPAKE2 | `liva-native-core/src/cup/mod.rs#CUP_ADVERTISE_HOST_ENV`, `liva-native-core/src/cup/server.rs#resolve_qr_host` |
| `LIVA_TOKIO_WORKER_THREADS` | số luồng logic của máy | Luồng worker Tokio. Chỉ binary độc lập đọc; vỏ Tauri dùng runtime của Tauri | `liva-native-core/src/main.rs#main` |
| `LIVA_TOKIO_MAX_BLOCKING_THREADS` | `512` | Trần luồng blocking của Tokio, chỉ binary độc lập | `liva-native-core/src/main.rs#main` |
| `RUST_LOG` | `info` | Bộ lọc log `tracing`; cú pháp sai thì về `info`. Từ R6-5 binary độc lập dùng cùng bộ lọc cho cả stderr lẫn file log cục bộ (xem [hướng dẫn phát triển](./03-huong-dan-phat-trien-va-debug.md) mục 6.1); không có biến riêng cho thư mục hay dung lượng log, hai giá trị đó là hằng số trong mã. Cầu nối Pi `liva-cup-bridge` cũng đọc `RUST_LOG` qua bộ lọc `SafeBridgeFilter` (mặc định `info`, luôn chặn các target nhạy cảm `tungstenite`/`tokio_tungstenite`/`hyper` kể cả khi đặt `trace`) | `liva-native-core/src/lib.rs#tracing_env_filter`, `crates/liva-cup-bridge/src/lib.rs#SafeBridgeFilter::from_env_or` |

### 3.4. LLM và định tuyến

| Biến | Mặc định | Ý nghĩa | Nguồn |
|---|---|---|---|
| `LIVA_LLM_N_CTX` | `4096` | Cửa sổ ngữ cảnh khi nạp router | `liva-native-core/src/boot.rs#build_app_state` |
| `LIVA_LLM_N_GPU_LAYERS` | tự tính | Số lớp đưa lên GPU. Không đặt: đọc VRAM trống (NVIDIA), trừ 2 GiB dự phòng, so với kích thước router + mmproj; không đọc được VRAM thì `0` (CPU) | `liva-native-core/src/boot.rs#gpu_layers_mac_dinh`, `liva-native-core/src/boot.rs#DU_PHONG_VRAM` |
| `LIVA_LLM_MAX_TOKENS` | (không đặt) | Trần số token sinh tối đa mỗi lượt. Không đặt, rỗng, `"0"`, hoặc không phải số dương → không giới hạn (dùng toàn bộ ngữ cảnh còn lại). Số dương → trần token sinh; trần thực tế = min(giá trị này, `max_tokens` của request, `n_ctx − prompt_tokens − 1`), tối thiểu 1 (chỉ vượt phần ngữ cảnh còn lại khi prompt đã chiếm gần hết `n_ctx`) | `liva-native-core/src/llm/engine.rs#env_max_tokens` |
| `LIVA_VISION_MAX_TOKENS` | `512` | K62 (TK E): trần số mảnh/token hiển thị cho `vision:ask`. Lấy `min(payload.max_tokens, LIVA_VISION_MAX_TOKENS)` khi cả hai đều đặt, kẹp trong `[1, 512]`; dừng vòng sinh qua callback của `answer_with_image` và trả `stop_reason: "max_tokens"` | `liva-native-core/src/commands/vision.rs#resolve_vision_max_tokens` |
| `LIVA_TELEGRAM_GEN_TIMEOUT_MS` | (không đặt) → TẮT | K62 (TK E): ngân sách thời gian sinh (ms) riêng cho Telegram; rỗng/`"0"` là tắt. Hết hạn thì đóng kênh stream riêng của chính lượt đó (không gọi `request_cancel()` toàn cục), ghi `WARN` và trả phần đã sinh | `liva-native-core/src/telegram.rs#telegram_gen_time_budget` |
| `LIVA_OPENAI_GEN_TIMEOUT_MS` | (không đặt) → TẮT | K62 (TK E): ngân sách thời gian sinh (ms) riêng cho API kiểu OpenAI (cả non-stream và SSE); rỗng/`"0"` là tắt. Hết hạn thì đóng kênh stream riêng của chính request đó và trả phần đã có kèm `finish_reason: "time_budget"` | `liva-native-core/src/openai_api.rs#openai_gen_time_budget` |
| `LIVA_GEN_TIME_BUDGET_MS` | (không đặt) → TẮT | K62 (TK E): ngân sách thời gian sinh (ms) dự phòng cho Telegram và API kiểu OpenAI khi không đặt biến riêng từng kênh | `liva-native-core/src/telegram.rs#parse_gen_time_budget_ms`, `liva-native-core/src/openai_api.rs#parse_openai_gen_time_budget_ms` |
| `LIVA_LLM_THREADS` | nửa số luồng logic, kẹp `[4, 8]` | Luồng CPU cho llama.cpp. Đo 10/10/2026 trên i5-14600KF: 8 luồng cho prefill và lượt đầu nhanh nhất; 12–14 luồng làm các lượt chat chậm hơn cả 4 | `liva-native-core/src/llm/engine.rs#llm_thread_count`, `liva-native-core/src/llm/engine.rs#default_llm_threads` |
| `LIVA_LLM_THREADS_BATCH` | bằng `LIVA_LLM_THREADS` (hành vi cũ) | R23 (đề xuất R2-3): luồng CPU riêng cho prefill (`n_threads_batch` của llama.cpp). Để trống hoặc không đặt thì bằng số luồng sinh; không phải số nguyên dương (chữ, `0`, âm, số thập phân) thì dùng số luồng sinh và ghi một dòng `warn`. Chưa có số đo cho giá trị nào khác mặc định (quét trên Windows là phần còn mở của R2-3 ở [nghiên cứu prefill](../04-ke-hoach/05-nghien-cuu-prefill-cpu-windows.md)); dòng log thông tin hệ thống sau khi nạp model ghi `n_threads_batch` thực dùng | `liva-native-core/src/llm/engine.rs#llm_thread_batch_count`, `liva-native-core/src/llm/engine.rs#llm_thread_batch_count_from` |
| `LIVA_LLM_WARMUP` | bật | `0` → bỏ bước nạp sẵn persona vào KV cache sau khi nạp model | `liva-native-core/src/lib.rs#warm_up_router_prefix` |
| `LIVA_KV_CACHE_FILE` | bật | N16: chỉ giá trị `0` (sau khi cắt khoảng trắng) tắt việc lưu/nạp KV persona ra file `data/kv_cache/<khoá>.kvseq`; khoá theo model, token persona, kiểu KV, `n_ctx` và phiên bản crate | `liva-native-core/src/llm/kv_cache_file.rs#enabled` |
| `LIVA_KV_SNAPSHOT` | bật | N27e: `0`, `false` hoặc `off` tắt việc chụp KV chuỗi chính vào RAM quanh lời gọi phụ (tiến hoá, thị giác) | `liva-native-core/src/llm/engine.rs#kv_snapshot_enabled` |
| `LIVA_MAX_HISTORY_MESSAGES` | `20` | Trần số tin nhắn lịch sử (không tính `system`). Vượt trần thì cắt theo bậc xuống `cap / 2` và giữ ranh giới lượt (phần thân bắt đầu bằng tin `user`), nên sau khi cắt lịch sử ngắn hơn trần (N17, `fd23ca0c`) | `liva-native-core/src/agent/state.rs#max_history_messages` |
| `LIVA_EXPERT_MODEL_PATH` | `ai.expertModel` trong config | Đường dẫn GGUF expert; không có thì không có expert | `liva-native-core/src/paths.rs#configured_expert_model_path` |
| `LIVA_ENABLE_EXPERT_AUTOSWAP` | (không đặt) → tự đổi TẮT | `1`/`true` (không phân biệt hoa thường) → bật tự đổi router ↔ expert theo độ khó (`U14`, `1b9c94fc`) | `liva-native-core/src/llm/expert_governor.rs#ExpertSwapGovernor::default` |
| `LIVA_DISABLE_EXPERT_AUTOSWAP` | (không đặt) | `1`/`true` → tắt tự đổi; thắng `LIVA_ENABLE_EXPERT_AUTOSWAP` nếu cả hai cùng đặt | `liva-native-core/src/llm/expert_governor.rs#ExpertSwapGovernor::default` |
| `LIVA_EXPERT_COOLDOWN_SECS` | `120` | Thời gian giữ expert trước khi trả về router | `liva-native-core/src/llm/expert_governor.rs#ExpertSwapGovernor::default` |
| `LIVA_MODEL_IDLE_TIMEOUT_SECS` | `300` | Rảnh quá lâu thì giải phóng engine STT/TTS | `liva-native-core/src/boot.rs#spawn_background_services` |
| `LIVA_IDLE_CHECK_INTERVAL_SECS` | `60` | Chu kỳ kiểm tra rảnh | `liva-native-core/src/boot.rs#spawn_background_services` |
| `LIVA_GAME_N_GPU_LAYERS` | `0` | Số lớp GPU khi đang chơi game (nạp lại model khi vào/ra game) | `liva-native-core/src/boot.rs#spawn_background_services` |
| `LIVA_ROUTING_THRESHOLD` | `0.02` | Biên quyết định của tầng embedding trong phân loại độ khó; chỉ có tác dụng khi đã nạp model embedding | `liva-native-core/src/agent/graph/complexity.rs#phan_loai_do_kho_with_embedder`, `liva-native-core/src/agent/graph/complexity.rs#DEFAULT_ROUTING_THRESHOLD` |
| `LIVA_ROUTING_ABS_THRESHOLD` | `0.95` | Ngưỡng tuyệt đối của cùng tầng | `liva-native-core/src/agent/graph/complexity.rs#COMPLEX_ABSOLUTE_THRESHOLD` |
| `LIVA_ENABLE_CLOUD_ESCALATION` | `false` | **[THIẾU]** Chỉ đổi nhãn `RoutingTier` sang `CloudFrontier` với vài từ khoá; hàm đọc nó (`route_llm_with_embedder`, qua `route_llm`) chỉ được test gọi | `liva-native-core/src/agent/graph/complexity.rs#route_llm_with_embedder` |
| `LIVA_TOOL_CALLING` | `false` (giữ tắt theo `QD-U12-GIU-TAT`) | **[MỘT PHẦN]** Bật gọi công cụ MCP trong hội thoại; chủ dự án chốt giữ mặc định `false` sau đo thực nghiệm C47 (câu trò chuyện chậm thêm `+1 015,7 ms` p50 CUDA và `3/11` gọi nhầm `ExecPolicy::Auto`) | `liva-native-core/src/llm/tool_calling.rs#enabled` |
| `LIVA_TOOL_CALLING_SERVERS` | `""` | Danh sách server MCP ngoài (CSV) đưa vào catalog | `liva-native-core/src/llm/tool_calling.rs#external_servers` |
| `LIVA_MCP_AUTOEXEC` | `""` | CSV `server/tool` hoặc `server/*` được chạy không cần xác nhận | `liva-native-core/src/llm/tool_calling.rs#ExecPolicy::for_tool_from_path` |
| `LIVA_MCP_CONFIG` | `mcp_config.json` | File cấu hình client MCP | `liva-native-core/src/mcp/client.rs#default_config_path` |
| `LIVA_MCP_TIMEOUT_MS` | `30000` | Timeout một lời gọi MCP | `liva-native-core/src/mcp/client.rs#DEFAULT_TIMEOUT_MS` |

### 3.5. Bộ nhớ và RAG

| Biến | Mặc định | Ý nghĩa | Nguồn |
|---|---|---|---|
| `LIVA_EMBEDDING_MODEL_DIR` | `models/embedding`, rồi `../` và `../../` | Thư mục `model.onnx` + `tokenizer.json`; thiếu thì RAG không chạy, phần còn lại vẫn chạy | `liva-native-core/src/llm/embedder.rs#resolve_model_dir` |
| `LIVA_EMBEDDING_THREADS` | `1` | Luồng ONNX của embedder | `liva-native-core/src/llm/embedder.rs#EmbeddingEngine::load` |
| `LIVA_RAG_TOP_K` | `3` | Số ký ức chèn vào prompt; ngoài 1–20 thì dùng 3 | `liva-native-core/src/agent/graph/memory_scope.rs#rag_top_k` |
| `LIVA_MEMORY_RETENTION_DAYS` | (không đặt) → tắt | **[MỘT PHẦN]** Xoá hội thoại cũ hơn N ngày (tối đa 36 500); trống hoặc `0` là tắt. Cắt theo tuổi cố định | `liva-native-core/src/memory_retention.rs#RetentionPolicy::from_env`, `liva-native-core/src/memory_retention.rs#MAX_RETENTION_DAYS` |
| `LIVA_MEMORY_RETENTION_INTERVAL_SECS` | `3600` (tối thiểu 60) | Chu kỳ quét | `liva-native-core/src/memory_retention.rs#DEFAULT_INTERVAL_SECS` |
| `LIVA_MEMORY_RETENTION_BATCH_SIZE` | `10` (tối đa 25) | Số hội thoại xoá mỗi lô | `liva-native-core/src/memory_retention.rs#DEFAULT_BATCH_SIZE` |
| `LIVA_ENABLE_ACTIVE_RECALL` | `false` | **[MỘT PHẦN]** Bật nhắc lại chủ động | `liva-native-core/src/active_recall.rs#ActiveRecallConfig::from_env` |
| `LIVA_ACTIVE_RECALL_MIN_INTERVAL_SECS` | `0` | Khoảng cách tối thiểu giữa hai lần nhắc | `liva-native-core/src/active_recall.rs#ActiveRecallConfig::from_env` |

### 3.6. Nhận dạng giọng nói (STT)

| Biến | Mặc định | Ý nghĩa | Nguồn |
|---|---|---|---|
| `LIVA_STT_MODEL_DIR` | `models/nemotron-asr` | Thư mục Nemotron (streaming, wake-word, fallback) | `liva-native-core/src/boot.rs#build_app_state` |
| `LIVA_STT_VI_ENGINE` | (không đặt) → `parakeet` | `parakeet` dùng Parakeet cho tiếng Việt cả câu; giá trị khác (vd. `nemotron`) dùng Nemotron | `liva-native-core/src/stt/mod.rs#prefers_parakeet_vi` |
| `LIVA_STT_LANGUAGE` | `vi` | Ngôn ngữ nhận dạng mặc định | `liva-native-core/src/stt/mod.rs#SttManager::new`, `liva-native-core/src/stt/lang.rs#DEFAULT_LANGUAGE` |
| `LIVA_PARAKEET_MODEL_PATH` | `models/parakeet_vi.onnx` | Model Parakeet | `liva-native-core/src/stt/mod.rs#resolve_parakeet_paths` |
| `LIVA_PARAKEET_VOCAB_PATH` | `parakeet_vi_vocab.json` cạnh model | Vocab Parakeet | `liva-native-core/src/stt/mod.rs#resolve_parakeet_paths` |
| `LIVA_PARAKEET_THREADS` | `4` | Luồng intra-op của Parakeet | `liva-native-core/src/stt/parakeet.rs#ParakeetVi::load` |

### 3.7. Tổng hợp giọng nói (TTS)

| Biến | Mặc định | Ý nghĩa | Nguồn |
|---|---|---|---|
| `LIVA_TTS_MODEL_PATH` | `models/kokoro-v1.0.onnx` | Model Kokoro (tiếng Anh); không có trong manifest tải model | `liva-native-core/src/boot.rs#build_app_state` |
| `LIVA_TTS_VOICE_PATH` | `models/af_heart.bin` (dưới gốc tài nguyên; từ U7t, `ba1f183f`, không còn trỏ vào `node_modules`) | Voice embedding Kokoro; chuỗi rỗng coi như không đặt; thiếu file thì `build_app_state` ghi cảnh báo, chỉ Kokoro hỏng, Piper/VieNeu vẫn chạy. Từ U7t2 (`4873af3b`) và K8 (`be0ee7be`), `npm run setup:models full` tải được file này (nhóm `tts-kokoro` của manifest, SHA-256 ghim) và đã xác minh nạp thật `Loaded Kokoro voice embedding` trên bản cài sạch | `liva-native-core/src/paths.rs#tts_voice_path`, `liva-native-core/src/boot.rs#build_app_state` |
| `LIVA_TTS_PIPER_DIR` | `models/piper` | Thư mục giọng Piper | `liva-native-core/src/tts/mod.rs#TtsManager::new` |
| `LIVA_TTS_LANGUAGE` | `vi` | Ngôn ngữ TTS mặc định | `liva-native-core/src/tts/mod.rs#TtsManager::new` |
| `LIVA_TTS_VIENEU` | `vieneuEnabled` trong config, không có thì `false` | **[MỘT PHẦN]** Bật VieNeu (ưu tiên trước Piper cho tiếng Việt) | `liva-native-core/src/tts/mod.rs#vieneu_settings` |
| `LIVA_VIENEU_VOICE` | `vieneuVoice` trong config, không có thì giọng mặc định của model | Tên giọng VieNeu | `liva-native-core/src/tts/mod.rs#vieneu_settings` |
| `LIVA_VIENEU_MODEL_DIR` | `models/vieneu` | Thư mục model VieNeu | `liva-native-core/src/tts/mod.rs#vieneu_model_dir` |
| `LIVA_VIENEU_THREADS` | `4` | Luồng ONNX của VieNeu | `liva-native-core/src/tts/vieneu/mod.rs#VieNeuVoice::load` |
| `LIVA_VIENEU_SEED` | (không đặt) | Seed cố định để tái lập kết quả | `liva-native-core/src/tts/vieneu/mod.rs#VieNeuVoice::load` |
| `LIVA_VIENEU_CUSTOM_VOICES_PATH` | `<data_dir>/vieneu_custom_voices.json` | Đường dẫn tệp JSON lưu danh sách giọng VieNeu nhân bản tự tạo (U17b, `#92`/`#94`) | `liva-native-core/src/tts/mod.rs#vieneu_custom_voices_path` |
| `LIVA_ESPEAK_PATH` | tìm trong `PATH`, rồi thư mục cài mặc định trên Windows | Đường dẫn `espeak-ng` cho G2P | `liva-native-core/src/tts/espeak.rs#resolve_espeak`, `liva-native-core/src/preflight.rs#thu_thap` |
| `LIVA_ESPEAK_TIMEOUT_SECS` | `10` | Timeout gọi `espeak-ng` một lần | `liva-native-core/src/tts/espeak.rs#espeak_ipa_oneshot` |
| `LIVA_ESPEAK_DAEMON_TIMEOUT_MS` | `1500` | Timeout của tiến trình `espeak-ng` chạy thường trực | `liva-native-core/src/tts/espeak.rs#EspeakDaemon::phonemize` |
| `LIVA_LIPSYNC` | tắt | Chỉ giá trị `phoneme` mới bật khẩu hình theo âm vị | `liva-native-core/src/tts/viseme.rs#lipsync_enabled_from`, `liva-native-core/src/webrtc/pipeline.rs#lipsync_phoneme_enabled` |

### 3.8. Xử lý âm thanh: VAD, khử ồn, lượt nói, AEC

| Biến | Mặc định | Ý nghĩa | Nguồn |
|---|---|---|---|
| `LIVA_VAD_ENABLED` | `true` | Bật Silero VAD | `liva-native-core/src/webrtc/session.rs#VoiceRuntimeConfig::from_env` |
| `LIVA_VAD_MODEL_PATH` | `models/silero_vad_v6.onnx`, rồi `silero_vad.onnx` trong `LIVA_STT_MODEL_DIR` | Model VAD | `liva-native-core/src/webrtc/vad.rs#resolve_model_path` |
| `LIVA_VAD_THRESHOLD` | `0.5` | Ngưỡng xác suất có tiếng nói | `liva-native-core/src/webrtc/vad.rs#VadConfig::from_env`, `liva-native-core/src/webrtc/vad.rs#VadConfig::default` |
| `LIVA_VAD_FRAME_SIZE` | `512` (chỉ nhận 160, 256, 512) | Số mẫu mỗi khung | `liva-native-core/src/webrtc/vad.rs#VadConfig::from_env` |
| `LIVA_VAD_SAMPLE_RATE` | `16000` (chỉ nhận `8000`/`16000`/`32000`/`48000`; giá trị `0`/âm/lạ ghi `warn!` và dùng `16000` để không tắt ngưỡng N24, `SEC-A2-13`) | Tần số lấy mẫu | `liva-native-core/src/webrtc/vad.rs#VadConfig::from_env`, `liva-native-core/src/webrtc/vad.rs#vad_sample_rate_from` |
| `LIVA_VAD_START_FRAMES` | `3` | Số khung có tiếng để mở lượt | `liva-native-core/src/webrtc/vad.rs#VadConfig::from_env` |
| `LIVA_VAD_END_FRAMES` | `14` | Số khung im lặng để đóng lượt (~448 ms với khung 32 ms) | `liva-native-core/src/webrtc/vad.rs#VadConfig::from_env` |
| `LIVA_VAD_PROBE_FRAMES` | `6` | Khung im lặng trước khi thăm dò kết thúc lượt | `liva-native-core/src/webrtc/vad.rs#VadConfig::from_env` |
| `LIVA_VAD_SPECULATIVE_FRAMES` | `4` | Khung im lặng trước khi chạy STT tạm (bản tạm là đầu vào của prefill trước, N25, xem `LIVA_SPECULATIVE_PREFILL`) | `liva-native-core/src/webrtc/vad.rs#VadConfig::from_env` |
| `LIVA_SILENCE_PROBE_ENABLED` | `true` | Bật thăm dò im lặng | `liva-native-core/src/webrtc/vad.rs#VadConfig::from_env` |
| `LIVA_SPECULATIVE_PREFILL_ENABLED` | `true` | Bật mốc chạy STT tạm ở `LIVA_VAD_SPECULATIVE_FRAMES` (tắt thì mốc là `None`). **Không** phải công tắc prefill LLM: việc đó do `LIVA_SPECULATIVE_PREFILL` ở hàng dưới | `liva-native-core/src/webrtc/vad.rs#VadConfig::from_env` |
| `LIVA_SPECULATIVE_PREFILL` | tắt (chỉ `1`, `true`, `on`, `yes` — sau khi cắt khoảng trắng, không phân biệt hoa thường — mới bật; mọi giá trị khác, kể cả rỗng, là tắt) | N25 (đã đo đạt 4/4 điều kiện trên WIN1 CPU & CUDA ở C49 PR `#176` `4447730c`, gồm trần khúc `PREFILL_AHEAD_MAX_CHUNK_TOKENS = 64`): bật prefill LLM trước từ bản STT tạm (chỉ prefill, không sinh token). Giữ tắt mặc định dạng opt-in để tránh rủi ro tranh CPU đồng thời với Parakeet STT trên máy yếu khi chưa có đo micro thật. Cần `LIVA_SPECULATIVE_PREFILL_ENABLED` bật (mặc định) thì mới có bản tạm | `liva-native-core/src/webrtc/prefill_ahead.rs#enabled` |
| `LIVA_VAD_ENERGY_THRESHOLD` | `0.001` | Ngưỡng năng lượng | `liva-native-core/src/webrtc/vad.rs#VadConfig::from_env` |
| `LIVA_VAD_HIGH_CONFIDENCE_THRESHOLD` | `0.85` | Ngưỡng tin cậy cao | `liva-native-core/src/webrtc/vad.rs#VadConfig::from_env` |
| `LIVA_VAD_FAST_START` | `true` | Mở lượt nhanh khi tin cậy cao | `liva-native-core/src/webrtc/vad.rs#VadConfig::from_env` |
| `LIVA_VAD_BARGE_IN_MIN_MS` | `300` (ms; `0` tắt ngưỡng; giá trị không hợp lệ dùng `300` kèm `warn!`; vượt trần `MAX_BARGE_IN_MIN_MS` = `2000 ms` kẹp về `2000 ms` kèm `warn!`, `SEC-A2-04`) | N24 (đã chốt mặc định `300 ms` ở C43, `73893915`/`4e9696c8`; cứng hoá hàng đợi `PendingBargeIn` trần `MAX_PENDING_BARGE_IN_SAMPLES` = `32 000` mẫu và gộp 1 khối khi xả ở `SEC-A2-04`): thời lượng tiếng nói tối thiểu trước khi coi là ngắt lời, chỉ áp khi trợ lý đang nói. Đoạn ngắn hơn ngưỡng đã kết thúc lúc đang nói có thể vẫn ngắt được nếu là lệnh dừng (R52 / C44 `bb32f6f6`): danh sách lệnh, danh sách tiếng đệm và trần độ dài đoạn kiểm (`STOP_CHECK_MAX_SAMPLES` = 2 × 16 000 mẫu) là **hằng trong code**, không có biến môi trường | `liva-native-core/src/webrtc/vad.rs#barge_in_min_duration`, `liva-native-core/src/webrtc/vad.rs#DEFAULT_BARGE_IN_MIN_MS`, `liva-native-core/src/webrtc/vad.rs#MAX_BARGE_IN_MIN_MS`, `liva-native-core/src/webrtc/pipeline.rs#MAX_PENDING_BARGE_IN_SAMPLES` |
| `LIVA_VAD_ZCR_MIN` / `LIVA_VAD_ZCR_MAX` | `0.01` / `0.50` | Khoảng tỉ lệ qua điểm không | `liva-native-core/src/webrtc/vad.rs#VadConfig::from_env` |
| `LIVA_DENOISE_ENABLED` | `true` | Khử ồn GTCRN trước VAD/STT; thiếu file model thì chạy không khử ồn | `liva-native-core/src/webrtc/session.rs#VoiceRuntimeConfig::from_env` |
| `LIVA_DENOISE_MODEL_PATH` | `models/gtcrn_simple.onnx` | Model GTCRN | `liva-native-core/src/webrtc/denoise.rs#resolve_model_path` |
| `LIVA_TURN_GATE_ENABLED` | giá trị của `LIVA_TURN_SHADOW_ENABLED` | Bật bộ phân loại Smart Turn: ở bước thăm dò im lặng, xác suất kết thúc lượt > 0.92 thì cắt lượt sớm không chờ VAD (`liva-native-core/src/webrtc/voice_coordinator.rs#VoiceCoordinator::ingest_mic_chunk`) | `liva-native-core/src/webrtc/session.rs#VoiceRuntimeConfig::from_env` |
| `LIVA_TURN_SHADOW_ENABLED` | `true` | Tên cũ của biến trên; chỉ có tác dụng khi có file model | `liva-native-core/src/webrtc/session.rs#VoiceRuntimeConfig::from_env` |
| `LIVA_TURN_MODEL_PATH` | `models/smart_turn_v3.2_cpu.onnx` | Model Smart Turn | `liva-native-core/src/webrtc/turn_shadow.rs#resolve_model_path` |
| `LIVA_TURN_EXTEND_ENABLED` | `false` | R5-3 (`cf9c5299`): bật thì khi lần hỏi Smart Turn gần nhất trả `p < 0.50` và VAD báo hết tiếng nói, bộ đệm giữ lượt thêm tối đa `TURN_EXTEND_MAX_MS` = 3000 ms (nói tiếp thì gộp vào cùng lượt, hết hạn thì chốt). Nhận `1`/`true`/`yes`/`on` và `0`/`false`/`no`/`off`. Tắt mặc định vì chưa đo trên giọng thật: câu tiếng Việt đã xong bị coi là chưa xong sẽ chờ tới trần thay vì 448 ms. Chỉ có tác dụng khi Smart Turn chạy | `liva-native-core/src/webrtc/turn_taking.rs#turn_extend_enabled` |
| `LIVA_AEC_ENABLED` | `true` trên Windows, `false` nơi khác | Khử tiếng vọng của chính LIVA khi người dùng nói chen | `liva-native-core/src/webrtc/session.rs#VoiceRuntimeConfig::from_env` |

Ngưỡng 225 ms cho quyết định kết thúc lượt là hằng số trong mã, không chỉnh bằng biến môi trường (`liva-native-core/src/webrtc/turn_taking.rs#SLA_DEADLINE_MS`), và chỉ dùng để ghi cờ `sla_met`. Biến `LIVA_TURN_SPECULATIVE_MS` (mặc định 140) từng được `ActiveTurnGate` đọc; struct đó không có lời gọi lúc chạy nên đã bị gỡ ở R55 (`11da2489`) và biến này không còn được mã nào đọc.

### 3.9. Wake-word

**[MỘT PHẦN]** Wake-word tắt mặc định: `LIVA_WAKE_MODE` không đặt (hoặc giá trị lạ) là `Off`, người dùng bấm mic để nói.

| Biến | Mặc định | Ý nghĩa | Nguồn |
|---|---|---|---|
| `LIVA_WAKE_MODE` | `off` | `asr_prefix` (cũng nhận `asr`, `on`): STT phải nghe thấy câu gọi; `trained_model` (`trained`, `model`): classifier ONNX; `hybrid` (`both`): một trong hai (nếu thiếu file classifier cục bộ thì cả `trained_model` và `hybrid` tự lùi về `asr_prefix` kèm `WARN` nêu tên file thiếu) | `liva-native-core/src/wake.rs#WakeGate::from_env` |
| `LIVA_WAKE_PHRASES` | `hey lyra,lyra,hey lira,hai lyra,hey laira,laira,lire,lyra oi,chao lyra,hey liva` | Câu gọi (CSV, so khớp theo ranh giới từ) | `liva-native-core/src/wake.rs#DEFAULT_WAKE_PHRASES` |
| `LIVA_WAKE_WINDOW_SECS` | `45` | Thời gian giữ trạng thái thức sau câu gọi | `liva-native-core/src/wake.rs#WakeGate::from_env` |
| `LIVA_WAKE_THRESHOLD` | `0.58` | Ngưỡng classifier mặc định (phải đặt tay `0.85` khi chọn opt-in C28c `wake_lyra_best_medium.onnx`, mã không tự đổi ngưỡng; C28c đo `0,00 FPPH` tiếng Việt và `1,00 FPPH` nhạc nền `musan_music` trên các lát 10 s có đệm im lặng; phát nhạc liên tục `4,27 h` thì `0` báo nhầm, xem [Mô hình AI và tài nguyên](02-mo-hinh-ai-va-tai-nguyen.md)) | `liva-native-core/src/wake.rs#DEFAULT_WAKE_THRESHOLD`, `liva-native-core/src/wake.rs#OPT_IN_LYRA_MEDIUM_THRESHOLD` |
| `LIVA_WAKE_MODEL_PATHS` | `models/wake_liva_en_v3.onnx` (phải khớp SHA-256 trong manifest) | CSV đường dẫn classifier; có thể chọn opt-in C28c `models/wake_lyra_best_medium.onnx` (chỉ dùng cục bộ, `url: null`, kèm đặt tay `LIVA_WAKE_THRESHOLD=0.85`; `QD-C28C` chưa đặt làm mặc định vì con số `1,00 FPPH` nhạc nền trên đích `0,50`; lần đo lại C41 cho thấy con số này do cách cắt lát) | `liva-native-core/src/wake.rs#WakeGate::load_trained_detector_from`, `liva-native-core/src/wake.rs#DEFAULT_PROBE_MODEL` |
| `LIVA_WAKE_MELSPEC_PATH` | `wakeword_melspec.onnx` trong `models/` | Model mel-spectrogram dùng chung | `liva-native-core/src/wake_model.rs#MelspectrogramModel::new` |
| `LIVA_WAKE_EMBEDDING_PATH` | `wakeword_embedding.onnx` trong `models/` | Model embedding dùng chung | `liva-native-core/src/wake_model.rs#EmbeddingModel::new` |

### 3.10. Hệ thống, vision và CUA

| Biến | Mặc định | Ý nghĩa | Nguồn |
|---|---|---|---|
| `LIVA_GAME_MODE` | `auto` | `on`/`force`/`forced` ép bật, `off`/`disable`/`disabled` tắt, còn lại tự dò game | `liva-native-core/src/governor.rs#GovernorMode::from_env` |
| `LIVA_GAME_PRIORITY` | bật | Chỉ `off` mới tắt việc hạ priority tiến trình khi chơi game | `liva-native-core/src/governor.rs#Governor::from_env` |
| `LIVA_BUSY_CPU_PERCENT` | `80` | Tải CPU của tiến trình khác coi là "máy bận"; `0` tắt nhánh này | `liva-native-core/src/governor.rs#busy_cpu_threshold` |
| `LIVA_BUSY_GPU_PERCENT` | `80` | Tương tự cho GPU (NVIDIA) | `liva-native-core/src/governor.rs#busy_gpu_threshold` |
| `LIVA_VISION_REGION` | `auto` | `full`, `cursor` hoặc `auto` — vùng chụp cho `vision:ask` | `liva-native-core/src/vision/capture.rs#process_vision_frame` |
| `LIVA_VISION_CROP` | `512` | Cạnh ô cắt quanh con trỏ (px) | `liva-native-core/src/vision/capture.rs#process_vision_frame` |
| `LIVA_GEOLOCATION_ENABLED` | `system.geolocationEnabled` trong config, không có thì `false` | Cho phép tra vị trí | `liva-native-core/src/integrations/geolocation.rs#geolocation_enabled` |
| `LIVA_CUA_PERMISSION_MODE` | `bounded` | `standard` (chỉ đọc), `bounded`, `unrestricted` | `liva-native-core/src/boot.rs#build_app_state` |
| `LIVA_CUA_KILL_SWITCH` | `true` | Luồng thăm dò phím Esc để dừng khẩn cấp | `liva-native-core/src/boot.rs#build_app_state` |
| `LIVA_CUA_AUDIT_LOGGING` | `true` | Ghi sổ kiểm toán CUA | `liva-native-core/src/boot.rs#build_app_state` |
| `LIVA_CUA_TIMEOUT_MS` | `5000` | Timeout một thao tác CUA | `liva-native-core/src/boot.rs#build_app_state` |

### 3.11. Tích hợp

| Biến | Mặc định | Ý nghĩa | Nguồn |
|---|---|---|---|
| `TELEGRAM_BOT_TOKEN` | (không đặt) → bot không chạy | **[MỘT PHẦN]** Token bot Telegram | `liva-native-core/src/boot.rs#spawn_background_services` |
| `TELEGRAM_ALLOWED_IDS` | `""` | CSV ID được phép nhắn bot | `liva-native-core/src/boot.rs#spawn_background_services` |
| `LIVA_REPORT_PUSH` | bật (mặc định giữ nguyên khi không đặt theo `QD-LEAD-CHOT-0612`; nhận `1/true/on/yes` để bật, `0/false/off/no` để tắt, không phân biệt hoa thường; giá trị không hiểu hoặc rỗng thì ghi `warn!` và **tắt an toàn fail-closed**) | Sổ báo cáo Lyra (N22, cứng hoá `SEC-A2-01`..`-03`, `-06`): tắt hẳn việc đẩy báo cáo qua Telegram khi đặt `0`/`false`/`off`/`no` hoặc giá trị không hợp lệ. Báo cáo vẫn được ghi vào SQLite. Chỉ tin `important`/`urgent` được đẩy, và chỉ tiêu đề (tối đa `80` ký tự `MAX_TITLE_CHARS`, có che mẫu bí mật `scrub_push_title`); đích là `TELEGRAM_BOT_TOKEN` (ẩn khỏi `Debug`/log qua `redact_telegram_error`) cùng `TELEGRAM_ALLOWED_IDS` (loại trùng, kẹp tối đa `16` ID `MAX_PUSH_CHAT_IDS`; thiếu một trong hai thì không đẩy, không lỗi) | `liva-native-core/src/reports.rs#PushConfig::from_env`, `liva-native-core/src/reports.rs#PushConfig::from_values` |
| `SIRIUS_HUB` | (không đặt) → bỏ nguồn Sirius | **[MỘT PHẦN]** N28: thư mục hub truyền cho tham số `hub` của công cụ chỉ đọc `sirius_deadlines` qua MCP; hạn chót quá hạn hoặc còn dưới 24 giờ thành báo cáo `urgent` trong sổ Lyra. Mặc định của chính server Sirius là đường dẫn Windows, nên máy khác phải đặt. Chưa chạy với dữ liệu thật | `liva-native-core/src/learning_hub.rs#LearningHubConfig::from_env`, `liva-native-core/src/learning_hub.rs#run_on_boot` |
| `VEGA_HUB` | (không đặt) → bỏ nguồn Vega | **[MỘT PHẦN]** N28: như trên cho công cụ chỉ đọc `vega_due` (số thẻ cần ôn, tối đa 3 mục đầu, báo cáo mức `info`) | `liva-native-core/src/learning_hub.rs#LearningHubConfig::from_env`, `liva-native-core/src/learning_hub.rs#run_on_boot` |
| `LIVA_SIRIUS_MCP_SERVER` / `LIVA_VEGA_MCP_SERVER` | `sirius` / `vega` | N28: tên server Sirius/Vega trong cấu hình MCP (`mcp_config.json`) | `liva-native-core/src/learning_hub.rs#LearningHubConfig::from_env` |
| `LIVA_SMARTDRIVE_MCP_SERVER` | `smartdrive` | N29: tên server SmartDrive-OS trong `mcp_config.json`. Server có mặt và không `disabled` thì công cụ chỉ đọc `find_file` (gọi `ssd_search`) vào catalog; không có thì công cụ không xuất hiện. Chỉ có tác dụng khi `LIVA_TOOL_CALLING=1`. Chưa chạy với SmartDrive-OS thật | `liva-native-core/src/smart_drive.rs#configured_server` |
| `LIVA_REPORT_QUIET_HOURS` | `22-7` | Giờ yên lặng `bắt_đầu-kết_thúc`, giờ địa phương, mỗi số 0–23, có thể vắt qua nửa đêm; trong khoảng này chỉ `urgent` được đẩy. Hai số bằng nhau nghĩa là không có giờ yên lặng. Sai định dạng thì ghi cảnh báo và dùng mặc định | `liva-native-core/src/reports.rs#parse_quiet_hours` |
| `LIVA_REPORT_PUSH_PER_HOUR` | `6` | Số lượt thử đẩy tối đa trong 60 phút gần nhất, áp cho cả `urgent` và tính cả lượt gửi lỗi (`PushAttemptLimiter`, lỗi Telegram không mở khoá hạn mức). Không phải số nguyên dương thì ghi cảnh báo và dùng mặc định; mỗi lượt gọi Telegram API bị giới hạn timeout cứng `15 s` (`TELEGRAM_SEND_TIMEOUT`) | `liva-native-core/src/reports.rs#should_push`, `liva-native-core/src/reports.rs#PushAttemptLimiter::try_acquire` |
| `LIVA_REPORT_OBSIDIAN_DAILY` | `0` (tắt) | **[MỘT PHẦN]** N22 (`QD-N22-PLAN`): đặt `1`/`true`/`yes`/`on` để cho phép lệnh `reports:export_daily_summary` ghi bản tóm tắt ngày dạng Markdown (chỉ tiêu đề + mức + nguồn, không giải mã `body`) nguyên tử vào `<vault>/Lyra_Reports/YYYY-MM-DD.md`; mặc định tắt (chỉ hỗ trợ `dryRun: true` xem trước thuần không chạm đĩa) | `liva-native-core/src/reports.rs#obsidian_daily_enabled_from` |
| `LIVA_PROACTIVE` | tắt | **[MỘT PHẦN]** U29 (`604bf4e2`): `1`/`true`/`on`/`yes` bật vòng lặp chủ động. Chỉ một tình huống: có báo cáo `urgent` chưa đọc thì ghi một báo cáo `important` `proactive_reminder`, một lần cho mỗi sự kiện; không sinh LLM, không phát âm thanh; báo cáo `important` vẫn theo chính sách đẩy Telegram ở các biến `LIVA_REPORT_*`. Chưa có log của một lần chạy thật khi bật | `liva-native-core/src/proactive.rs#ProactiveConfig::from_values` |
| `LIVA_PROACTIVE_TICK_SECS` | `600` | Khoảng giữa hai tick, giây; nhỏ hơn 10 thì lấy 10, không phải số nguyên thì ghi cảnh báo và dùng mặc định. Tick đầu đến sau một khoảng, không chạy ngay lúc khởi động | `liva-native-core/src/proactive.rs#ProactiveConfig::from_values` |
| `LIVA_PROACTIVE_MAX_PER_HOUR` | `6` | Số tick chạy thật tối đa trong 60 phút; `0` là không tick nào. Tick bị governor bỏ vì tải vượt ngưỡng không tốn ngân sách | `liva-native-core/src/proactive.rs#TickBudget::check` |
| `LIVA_PROACTIVE_MAX_PER_DAY` | `48` | Số tick chạy thật tối đa trong 24 giờ | `liva-native-core/src/proactive.rs#TickBudget::check` |
| `LIVA_TELEGRAM_DOWNLOAD_TIMEOUT_SECS` | `30` | Timeout tải file voice từ Telegram | `liva-native-core/src/telegram.rs#process_voice_message` |
| `LIVA_TELEGRAM_FFMPEG_TIMEOUT_SECS` | `30` | Timeout chuyển mã bằng `ffmpeg` | `liva-native-core/src/telegram.rs#process_voice_message` |
| `LIVA_MESSENGER_CDP_PORT` | `9222` | **[MỘT PHẦN]** Cổng CDP của trình duyệt Messenger; chỉ có khi build với feature `messenger` | `liva-native-core/src/integrations/messenger.rs#cong` |
| `LIVA_MESSENGER_TIMEOUT_MS` | `15000` | Timeout thao tác Messenger (feature `messenger`) | `liva-native-core/src/integrations/messenger.rs#han_cho` |

## 4. Biến đã bỏ và biến không có tác dụng lúc chạy

**Biến đã bỏ (mã nguồn không còn đọc):**

- `LIVA_SERVER_PORT` — **đã bỏ** ở commit `f041c087` (xoá cổng gateway WebSocket `8002`).
- `LIVA_WS_ALLOWED_ORIGINS` — **đã bỏ** ở commit `c10028b7` (`N4a`, hoàn tất phía UI ở PR `#65` `d86015b2`; gỡ hàm `origin_allowed` và hằng `DEFAULT_WS_ALLOWED_ORIGINS`).
- `LIVA_TURN_SPECULATIVE_MS` — **đã bỏ** ở commit `11da2489` (`R55`, gỡ `ActiveTurnGate`).

**Chỉ được đọc bởi binary thăm dò không được build.** `liva-native-core` đặt `autobins = false` và chỉ khai báo 8 binary `liva-native-core`, `ttft_bench`, `kv_snapshot_probe`, `wer_bench`, `token_count`, `smart_turn_eval`, `vieneu_probe`, `voice_turn_replay` (`liva-native-core/Cargo.toml:8`, `liva-native-core/Cargo.toml:149-180`), nên 24 biến `LIVA_*` cùng các biến OpenAI/DeepSeek sau không ảnh hưởng tới ứng dụng:

`LIVA_LLM_MODEL_DIR` (`router_stress.rs`), `LIVA_QWENVL_DIR`, `LIVA_QWENVL_LM`, `LIVA_QWENVL_MMPROJ`, `LIVA_QWENVL_NCTX`, `LIVA_QWENVL_NGL`, `LIVA_QWENVL_SKIP_VISION` (`qwen3vl_probe.rs`), `LIVA_GEMMA4_LM`, `LIVA_GEMMA4_MMPROJ`, `LIVA_GEMMA4_NCTX`, `LIVA_GEMMA4_NGL`, `LIVA_GEMMA4_SKIP_VISION` (`gemma4_probe.rs`), `LIVA_ROUTER_LM`, `LIVA_EXPERT_LM`, `LIVA_MMPROJ`, `LIVA_PROBE_NCTX`, `LIVA_PROBE_NGL`, `LIVA_PROBE_SKIP_VISION` (`router_gate_probe.rs`), `LIVA_CMP_A`, `LIVA_CMP_B`, `LIVA_CMP_NCTX`, `LIVA_CMP_NGL` (`model_compare.rs`), `LIVA_EVAL_API_BASE`, `LIVA_EVAL_API_KEY`, `OPENAI_API_KEY`, `OPENAI_BASE_URL`, `DEEPSEEK_API_KEY` (`liva_eval.rs`). Các file trên nằm trong `liva-native-core/src/bin/`.

**Chỉ dùng trong test nội bộ (`#[cfg(test)]`) / tái sinh fixture (không đọc khi chạy ứng dụng):**

- `LIVA_BL_REGEN_FIXTURES` (`crates/liva-body-link/tests/fixtures.rs`, `crates/liva-body-sim/src/wav.rs`): đặt `1` khi chạy test để tái sinh fixture nhị phân Body Link.
- `LIVA_ENFORCE_PERF_ASSERTS` (`liva-native-core/src/tts/espeak.rs`): đặt `1` để ép bật assert thời gian thực trong bản debug khi chạy test `espeak`.
- `LIVA_TEST_FLAG` (`liva-native-core/src/lib_tests.rs`): tên biến giả trong unit test của `env_flag`.
- `LIVA_CUP_TEST_VOICE_HOOKS` / `LIVA_CUP_TEST_TTS_DELAY_MS` (`liva-native-core/src/cup/e2e_hooks.rs`): chỉ biên dịch khi bật feature kiểm thử `test-voice-hooks` cho E2E đường âm thanh Cốc cục bộ, không tồn tại trong bản phát hành mặc định.

**Có trong `.env.example` nhưng không mã Rust nào đọc:**

- `LIVA_SERVER_PORT` — **đã bỏ** ở `f041c087`.
- `LIVA_WS_ALLOWED_ORIGINS` — **đã bỏ** ở `c10028b7` / `d86015b2`.
- `LIVA_LLM_MODEL_DIR` — thư mục LLM lấy từ `ai.localModelsDir` trong `liva-config.json` (mục 2).
- `AI_*`, `REMOTE_CONTROL_ENABLED`, `TELEGRAM_CHAT_ID`, `TELEGRAM_ADMIN_ID`, `ZALO_*`, `EMAIL_*`: lõi Rust không đọc; một số được giao diện hoặc script Node dùng.

**Chỉ script đọc:** `LIVA_DEV_CUDA` (`scripts/start_all.ps1`, `0` tắt / `1` ép bật feature `cuda` khi chạy dev).

## 5. Ví dụ phiên PowerShell

```powershell
$env:LIVA_DB_PATH = "$PWD\data\liva_dev.db"
$env:LIVA_LLM_N_GPU_LAYERS = "28"
$env:LIVA_WAKE_MODE = "asr_prefix"
$env:RUST_LOG = "info,liva_native_core=debug,liva_storage=debug"

cargo run -p liva-tools -- doctor
```

`RUST_LOG` thay thế hẳn bộ lọc mặc định, nên muốn giữ log `info` cho phần còn lại thì phải ghi `info,` ở đầu.

## 6. Hạn chế đã biết

- `.env.example` không được nạp tự động; nó dễ lệch với mã. Danh mục ở mục 3 được dựng từ mã và là nguồn đối chiếu.
- `LIVA_WS_ALLOWED_ORIGINS` đã gỡ ở N4a cùng hàm đọc nó; không còn mã nào đọc biến này.
- `LIVA_ENABLE_CLOUD_ESCALATION` vẫn được đọc trong mã nhưng nằm trên đường không ai gọi ngoài test; có thể xoá cùng hàm chứa nó.
- `LIVA_TOKIO_*` không áp dụng cho vỏ desktop.

## Liên quan

- [02-mo-hinh-ai-va-tai-nguyen.md](02-mo-hinh-ai-va-tai-nguyen.md) — model nào được tải, đặt ở đâu, kiểm SHA-256 thế nào
- [03-huong-dan-phat-trien-va-debug.md](03-huong-dan-phat-trien-va-debug.md) — chạy dev và đọc log
- [../02-thanh-phan/05-liva-cua.md](../02-thanh-phan/05-liva-cua.md) — ý nghĩa các biến `LIVA_CUA_*`
- [../02-thanh-phan/07-liva-desktop-src-tauri.md](../02-thanh-phan/07-liva-desktop-src-tauri.md) — vault và biến `LIVA_STRONGHOLD_*`
