---
title: "Sao lưu dữ liệu và xử lý sự cố"
updated: 2026-11-30
commit: ada0cf7b
status: living
covers:
  - liva-native-core/src/persistence_backup.rs
  - liva-native-core/tests/sqlite_backup_restore.rs
  - liva-native-core/src/boot.rs
  - liva-native-core/src/paths.rs
  - liva-native-core/src/governor.rs
  - liva-native-core/src/wake.rs
  - crates/liva-tools/src/main.rs
---

# Sao lưu dữ liệu và xử lý sự cố

Tài liệu này mô tả dữ liệu cần giữ (database SQLite và khoá mã hoá), hai hàm sao lưu/khôi phục có trong lõi, và các sự cố thường gặp khi chạy LIVA. Điểm quan trọng nhất: `backup_database` và `restore_database` đã có và được test, nhưng **chưa có lệnh CLI, lệnh IPC hay nút giao diện nào gọi chúng** — người dùng hiện không có cách sao lưu/khôi phục qua LIVA.

## 1. Dữ liệu cần giữ

### 1.1. Database

| Câu hỏi | Trả lời | Nguồn |
|---|---|---|
| Tệp nằm ở đâu | `LIVA_DB_PATH` nếu đặt; nếu không là `<data_dir>/agents/liva_core/structured_memory.sqlite` | `liva-native-core/src/boot.rs#build_app_state` |
| `data_dir` là gì | Trong cây nguồn: thư mục `data/` chứa `data/liva-config.json` (dò ở thư mục hiện tại, `..`, `../..`). Ngoài cây nguồn: `<home>/data`, với `home` lần lượt là `LIVA_HOME`, `%LOCALAPPDATA%\com.liva.cognitive-os`, hoặc neo cũ `%LOCALAPPDATA%\LIVA` nếu dữ liệu thật còn ở đó | `liva-native-core/src/paths.rs#data_dir`, `liva-native-core/src/paths.rs#user_home_dir` |
| Chế độ journal | WAL, `wal_autocheckpoint = 1000`, `busy_timeout = 5000` ms | `crates/liva-storage/src/pragmas.rs#configure_connection` |

Ở chế độ WAL, dữ liệu đã commit có thể còn nằm trong tệp `-wal` cạnh tệp chính. Vì vậy chép riêng tệp `.sqlite` khi LIVA đang chạy, hoặc xoá `-wal`/`-shm`, đều có thể làm mất dữ liệu.

Lúc khởi động, lõi cảnh báo nếu thấy database ở vị trí cũ khác với tệp đang dùng, nhưng không tự gộp (`liva-native-core/src/paths.rs#stray_database_paths`).

### 1.2. Khoá mã hoá

Fact trong DB được mã hoá. Thứ tự chọn khoá lúc boot (`liva-native-core/src/lib.rs#resolve_and_rekey`):

1. `LIVA_ENCRYPTION_KEY` nếu đặt và khác khoá mặc định.
2. Nếu không: khoá thiết bị trong tệp `.device_key` cạnh DB, niêm phong bằng DPAPI phạm vi người dùng hiện tại (chỉ Windows; hệ khác phải đặt `LIVA_ENCRYPTION_KEY`) (`liva-native-core/src/keystore.rs#load_or_create_device_key`). Khoá sinh lần đầu được hiện **một lần** để người dùng chép lại (`liva-native-core/src/lib.rs#escrow_message`).

Tệp `.device_key` không mở được trên máy hoặc tài khoản Windows khác. Muốn khôi phục ở máy khác thì phải giữ bản chép khoá hiển thị lần đầu và đặt nó vào `LIVA_ENCRYPTION_KEY`.

## 2. Sao lưu trực tuyến — `backup_database`

**[THIẾU]** Điểm vào cho người dùng. Ngoài định nghĩa trong `liva-native-core/src/persistence_backup.rs`, hàm chỉ được gọi từ test `liva-native-core/tests/sqlite_backup_restore.rs#online_backup_va_restore_atomic_giu_ban_rollback`. Không có lệnh `liva-tools`, lệnh IPC hay lệnh Tauri nào bọc nó.

Hàm `liva-native-core/src/persistence_backup.rs#backup_database` nhận `DatabasePool`, đường dẫn đích và `key_id`, rồi:

1. Kiểm `key_id` là 32 ký tự hex — dấu vân tay 16 byte của khoá, không phải khoá (`liva-native-core/src/crypto.rs#EncryptionEngine::key_id`). Từ chối nếu tệp đích hoặc manifest đã tồn tại.
2. Chạy online backup của SQLite (`Connection::backup` của rusqlite, tức API `sqlite3_backup_*`) **bên trong luồng ghi của DbActor**, qua `liva-native-core/src/db_actor.rs#DbActorHandle::blocking_execute`. Luồng đọc (WAL) không bị chặn; các lệnh ghi khác xếp hàng chờ tới khi sao lưu xong.
3. Ghi ra một tệp tạm cạnh đích, kiểm bằng `PRAGMA quick_check` và `PRAGMA foreign_key_check`, đọc `PRAGMA user_version` làm phiên bản schema (`liva-native-core/src/persistence_backup.rs#validate_sqlite`), fsync, rồi tính SHA-256.
4. Ghi manifest JSON tên `<tệp sao lưu>.manifest.json` (`liva-native-core/src/persistence_backup.rs#backup_manifest_path`) gồm `manifest_version` (= 2), `created_unix_ms`, `bytes`, `sha256`, `schema_version`, `key_id` (`liva-native-core/src/persistence_backup.rs#BackupMetadata`).
5. Đổi tên tệp tạm thành tệp đích, rồi đến manifest. Lỗi ở bất kỳ bước nào thì tệp tạm bị xoá.

## 3. Khôi phục — `restore_database`

**[THIẾU]** Điểm vào cho người dùng — cùng tình trạng như mục 2. Hàm được test ở `liva-native-core/tests/sqlite_backup_restore.rs#restore_tu_choi_backup_bi_sua_va_khong_dung_database_hien_tai` và `liva-native-core/tests/sqlite_backup_restore.rs#restore_tu_choi_sai_khoa_truoc_khi_dung_target_va_khoi_phuc_dung_khoa`.

Đây là khôi phục **ngoại tuyến**: hàm không tự dừng LIVA, nên người gọi phải bảo đảm không còn tiến trình nào mở DB đích. `liva-native-core/src/persistence_backup.rs#restore_database` làm theo thứ tự:

1. Đọc manifest; từ chối nếu `manifest_version` khác 2 hoặc `key_id` khác khoá đang dùng ("encryption key does not match backup manifest").
2. Tính lại kích thước và SHA-256 của tệp sao lưu; lệch so với manifest thì từ chối.
3. Chạy `quick_check` + `foreign_key_check` trên tệp sao lưu; `user_version` phải khớp `schema_version` trong manifest.
4. Chép tệp sao lưu sang một tệp tạm cạnh DB đích bằng API backup của SQLite (kết nối chỉ đọc), kiểm lại, fsync.
5. Nếu DB đích đã có: đổi tên nó thành một tệp ẩn cùng thư mục, dạng `.<tên DB>.pre-restore.<uuid>.sqlite.rollback`, và **chuyển kèm** `-wal`, `-shm` sang tên tương ứng. Lỗi giữa chừng thì trả các tệp về chỗ cũ.
6. Đổi tên tệp tạm thành DB đích. Kết quả trả về gồm số byte đã khôi phục và đường dẫn bản rollback.

**Không xoá `-wal`/`-shm` bằng tay.** Hai tệp đó có thể giữ giao dịch đã commit nhưng chưa ghi vào tệp chính; xoá đi là mất dữ liệu của chính bản bạn định giữ lại. `restore_database` chuyển chúng đi cùng bản rollback vì lý do này.

**Cách tạm khi chưa có điểm vào** (thao tác tay, không có test trong repo): đóng LIVA, xác nhận không còn tiến trình lõi hay vỏ desktop nào chạy, rồi chép hoặc di chuyển **cả bộ** tệp `.sqlite`, `-wal`, `-shm` cùng lúc. Giữ kèm bản chép khoá mã hoá (mục 1.2).

## 4. Xử lý sự cố

### 4.1. Kiểm tra nhanh

| Lệnh | Dùng khi |
|---|---|
| `cargo run -p liva-native-core --bin liva-native-core -- --preflight` | Muốn biết máy thiếu gì để chạy: CUDA/GPU, `espeak-ng`, `ffmpeg`, `vec0`, khoá mặc định (`liva-native-core/src/preflight.rs#chay`). Luôn thoát 0 |
| `npm run doctor` | Muốn biết thiếu file model nào (`scripts/models.mjs#doctor`) |
| `cargo run -p liva-tools -- doctor` | Kiểm RAM trống so với ngưỡng (mặc định 4 GB), engine DB và mã hoá trên dữ liệu thử (`crates/liva-tools/src/main.rs#run_doctor`) |

### 4.2. Thiếu RAM hoặc VRAM

Ngưỡng RAM/VRAM "an toàn" chưa được đo; không có hằng số nào trong code định nghĩa nó.

- **`LIVA_LLM_N_GPU_LAYERS`**: không đặt thì lõi tự chọn theo VRAM trống và kích thước model + projector (`liva-native-core/src/boot.rs#gpu_layers_mac_dinh`); không đọc được VRAM thì chạy CPU. Đặt tay một số lớn hơn mức VRAM cho phép sẽ gây thiếu VRAM — xoá biến này để quay về tự chọn, hoặc đặt `0` để chạy CPU.
- **`LIVA_LLM_N_CTX`**: mặc định 4096 (`liva-native-core/src/boot.rs#build_app_state`). Tăng lên thì KV cache lớn theo; giảm hoặc bỏ biến nếu thiếu bộ nhớ.
- **`LIVA_PROACTIVE`** (U29, **[MỘT PHẦN]**): vòng lặp chủ động tắt mặc định. Khi đặt `1`, sổ báo cáo có thể xuất hiện báo cáo `important` "Lyra nhắc: …" (`kind = proactive_reminder`) mỗi khi có báo cáo `urgent` chưa đọc, một lần cho mỗi sự kiện (`liva-native-core/src/proactive.rs#spawn`). Muốn dừng: bỏ biến rồi khởi động lại lõi; muốn thưa hơn: giảm `LIVA_PROACTIVE_MAX_PER_HOUR` hoặc `LIVA_PROACTIVE_MAX_PER_DAY` (`0` là không tick nào). Máy đang bận (toàn màn hình, GPU ngoài LIVA vượt `LIVA_BUSY_GPU_PERCENT`, hoặc `LIVA_GAME_MODE=on`) thì tick bị bỏ, log có dòng `skipped_load`.
- **[THIẾU]** Tự xả model thị giác. `VisualGovernor` có thời gian nghỉ 15 giây gán cứng (`liva-native-core/src/governor.rs#VisualGovernor::default`), nhưng `VisualGovernor::should_unload_vlm` chỉ được đọc để báo trạng thái trong lệnh `governor_status` (`liva-native-core/src/commands/vision.rs:23`). Không có code nào dỡ projector khỏi VRAM theo tín hiệu đó, và thời gian nghỉ không chỉnh được qua biến môi trường.

Chạy `--preflight` để xem lõi quyết định số lớp GPU thế nào trên máy hiện tại.

### 4.3. `SQLITE_BUSY` / `database is locked`

- **Nguyên nhân:** một tiến trình khác giữ khoá ghi trên cùng tệp — công cụ xem SQLite, một script, hoặc một phiên LIVA thứ hai. Mỗi kết nối chờ tối đa 5000 ms trước khi báo lỗi (`crates/liva-storage/src/pragmas.rs#configure_connection`). Lỗi khoá tạm thời được phân loại để thử lại ở `liva-native-core/src/db.rs#is_transient_sqlite_lock_error`.
- **Cách xử lý:**
  1. Đóng mọi công cụ bên ngoài đang mở tệp DB; bảo đảm chỉ một tiến trình LIVA chạy.
  2. Trong mã nguồn, mọi thao tác ghi phải đi qua actor ghi `DbActorHandle` (ví dụ `liva-native-core/src/db_actor.rs#DbActorHandle::blocking_execute`), không mở kết nối ghi riêng.
- Không có lệnh CLI nào chạy checkpoint WAL. SQLite tự checkpoint theo `wal_autocheckpoint`.

### 4.4. `liva-tools probe db` làm gì

`cargo run -p liva-tools -- probe db` **không** kiểm DB của người dùng: không có `--path` thì nó mở một pool trong bộ nhớ. Nó chỉ in `PRAGMA journal_mode` và chạy `SELECT 1 + 1` (`crates/liva-tools/src/main.rs#run_probe`). Với `--path <tệp>`, nó mở tệp ở chế độ đọc-ghi có tạo mới và chạy khởi tạo schema (`liva-native-core/src/db.rs#DatabasePool::new`): gõ sai đường dẫn sẽ sinh một DB rỗng mới, còn chạy lên DB đang dùng thì thành thêm một tiến trình ghi. Lệnh này không đếm bảng, không kiểm bảng vector và không checkpoint WAL.

### 4.5. Không kích hoạt bằng giọng nói, hoặc micro không phản hồi

- **Wake word tắt mặc định.** `LIVA_WAKE_MODE` không đặt thì chế độ là `off` (`liva-native-core/src/wake.rs#WakeGate::from_env`). Các giá trị bật: `asr_prefix`, `trained_model`, `hybrid`. Cụm từ mặc định là "hey liva" (`liva-native-core/src/wake.rs#DEFAULT_WAKE_PHRASES`), đổi bằng `LIVA_WAKE_PHRASES`.
- **Micro được thu trong WebView**, qua `navigator.mediaDevices.getUserMedia` (`liva-ui/src/composables/useVoicePipeline.ts:671`), không phải trong lõi Rust. Lỗi quyền được phân loại và hiện trên giao diện (`liva-ui/src/composables/useVoicePipeline.ts#classifyMicError`). Trên Windows, mở Settings → Privacy & security → Microphone và kiểm cả quyền cho ứng dụng desktop.
- **`liva-tools probe stt` không dùng micro.** Nó chạy model Parakeet trên tệp WAV truyền qua `--clip`, hoặc trên 1 giây im lặng nếu không có `--clip`. Thiếu model Parakeet thì nó chỉ in kết quả giả lập rồi thoát thành công (`crates/liva-tools/src/main.rs#run_probe`). Chỉ dùng nó để kiểm model STT với một tệp ghi âm sẵn.

### 4.6. Lõi chết giữa một lượt thoại

- Mỗi lượt thoại mở một dòng bảng `turn_ledger` lúc bắt đầu và đóng lúc kết thúc (`liva-native-core/src/db/turn_ledger.rs#open_turn`, `liva-native-core/src/db/turn_ledger.rs#close_turn`). Tiến trình chết giữa lượt thì dòng đó còn mở.
- Lần khởi động sau, `liva-native-core/src/boot.rs#build_app_state` gọi `liva-native-core/src/db/turn_ledger.rs#repair_open_turns`: mọi dòng chưa đóng thành `outcome = 'interrupted'`, `ended_at` = giờ lúc khởi động, và log `INFO` ghi số dòng đã đóng. Không xoá dòng nào. Lỗi khi sửa chỉ ghi `WARN`, lõi vẫn khởi động.
- **Giả định một tiến trình chủ trên một file DB.** Hàm sửa đóng *mọi* lượt còn mở, nên chạy một phiên LIVA thứ hai (hoặc dựng `AppState` bằng công cụ khác) trên cùng file lúc phiên đầu đang trả lời sẽ đóng nhầm lượt đang chạy thật. Vì vậy việc sửa chỉ nằm ở `build_app_state`, không nằm trong `Database::new`.
- Từ N13c (`7fad0203`) lượt chat văn bản, Telegram và API OpenAI cũng ghi sổ này (`entry_path` = `chat`, `telegram`, `openai`), nên chết giữa các lượt đó cũng để lại dòng mở để `repair_open_turns` đóng thành `interrupted`. Lượt chữ mà đường vào bị huỷ giữa chừng (guard bị drop, không phải tiến trình chết) được đóng thành `aborted`. Lượt trả lời bằng Active Recall (không qua LLM) không mở dòng nào. **[MỘT PHẦN]**: lượt `aborted` của đường thoại mang nhãn lý do huỷ trong `err_kind` từ N13f (`d00da2c2`; `session_cancelled`, `user_cancelled`, `cancelled_before_generation`) nên khi đọc sổ phải lọc lỗi theo `outcome = 'error'`, không theo `err_kind` khác rỗng; `err_kind` của lượt `aborted` ở đường chữ vẫn trống; `dropped_slices` luôn trống, và `partial_reply` chỉ có giá trị ở đường thoại khi người dùng đã nghe ≥ 1 mệnh đề trước lúc bị ngắt (N23; điều kiện này cần khung `OP_ACK_PLAYING` mà client chưa gửi) (xem [harness](../01-kien-truc/05-harness-va-system-prompt.md) mục 10 điểm 11 và 17).
- Từ N13e (`f5a00a85`) lõi còn đóng các câu hỏi xác nhận quá hạn từ lần chạy trước thành `expired` trong bảng `turn_events` lúc `build_app_state` (log `INFO` ghi số câu hỏi; lỗi chỉ ghi `WARN`). Không xoá dòng nào.
- **File KV persona là bộ nhớ đệm, không phải dữ liệu cần sao lưu (N16).** `data/kv_cache/*.kvseq` (khoảng 15,9 MB mỗi file với persona 545 token trên gemma-4-E4B, số đo ngày 30/11/2026) được dựng lại bằng warm-up nếu mất; file lạ hoặc không khớp tiền tố persona bị lõi xoá và dựng lại. Từ G1 (`d8c97e6a`) `.gitignore` bỏ qua `data/kv_cache/`, nên các file này không vào git. Xoá cả thư mục là an toàn, lần khởi động kế tiếp chậm hơn một lần warm-up. Tắt hẳn bằng `LIVA_KV_CACHE_FILE=0`.

### 4.7. Không có model khi khởi động

- Nếu `ai.provider` là `local` mà lõi không nạp được model lúc khởi động, lõi vẫn chạy và chat trả `No model loaded`. Từ N22a (`750d3e1d`) lõi còn ghi một báo cáo `important` (`kind = model_load_failed`, tiêu đề "Lyra chưa nạp được model ngôn ngữ") vào bảng `lyra_reports` (`liva-native-core/src/boot.rs#report_if_router_model_missing`); đường dẫn model nằm trong `body` mã hoá, nguyên nhân chi tiết nằm ở nhật ký khởi động. Báo cáo xem được qua lệnh `reports:list` (chỉ cửa sổ dashboard; màn hình là `liva-ui/src/components/dashboard/ReportsView.vue`, N22b). Từ N28 báo cáo còn có nguồn hạn chót Sirius và thẻ Vega khi đặt `SIRIUS_HUB`/`VEGA_HUB`.
- Nếu có `TELEGRAM_BOT_TOKEN` và `TELEGRAM_ALLOWED_IDS`, tiêu đề đó cũng được đẩy tới các ID trong danh sách, trừ khi tắt bằng `LIVA_REPORT_PUSH=0`, đang trong giờ yên lặng (`LIVA_REPORT_QUIET_HOURS`, mặc định `22-7`; chỉ `urgent` vượt được) hoặc đã đủ `LIVA_REPORT_PUSH_PER_HOUR` tin trong 60 phút. Chi tiết ở [cấu hình](./01-cau-hinh-va-bien-moi-truong.md).

## 5. Hạn chế đã biết

- **[THIẾU]** Lệnh sao lưu/khôi phục cho người dùng: `backup_database` và `restore_database` chưa được nối vào `liva-tools`, IPC hay giao diện. Việc cần làm: thêm một điểm vào lấy `key_id` từ khoá đang dùng, dừng các tiến trình ghi trước khi khôi phục, và in đường dẫn bản rollback.
- **[THIẾU]** Dỡ model thị giác khỏi VRAM sau thời gian nghỉ (mục 4.2).
- **[MỘT PHẦN]** Wake word: có code nhưng tắt mặc định, bật bằng `LIVA_WAKE_MODE`.
- `probe db --path` có thể tạo DB mới hoặc thêm một tiến trình ghi vào DB đang dùng (mục 4.4).

## Liên quan

- [01-cau-hinh-va-bien-moi-truong.md](./01-cau-hinh-va-bien-moi-truong.md) — các biến `LIVA_*` nhắc ở trên
- [03-huong-dan-phat-trien-va-debug.md](./03-huong-dan-phat-trien-va-debug.md) — `--preflight`, `npm run doctor`, log
- [04-kiem-thu-va-ci.md](./04-kiem-thu-va-ci.md) — kiểm thử và CI
- [../02-thanh-phan/02-liva-storage.md](../02-thanh-phan/02-liva-storage.md) — tầng lưu trữ SQLite
- [../02-thanh-phan/06-liva-tools.md](../02-thanh-phan/06-liva-tools.md) — CLI `liva-tools`
- [../README.md](../README.md) — quy ước tài liệu
