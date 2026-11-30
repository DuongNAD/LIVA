---
title: "Crate liva-storage"
updated: 2026-11-28
commit: 2772cf35
stale-ok: 3e4a3ba1
status: living
covers:
  - crates/liva-storage/Cargo.toml
  - crates/liva-storage/build.rs
  - crates/liva-storage/src/lib.rs
  - crates/liva-storage/src/pragmas.rs
  - crates/liva-storage/src/sqlite_vec.rs
  - liva-native-core/src/db.rs
  - liva-native-core/src/db_actor.rs
---

# Crate liva-storage

`crates/liva-storage` gom các mảnh lưu trữ dùng chung: biên dịch tĩnh `sqlite-vec`, bộ PRAGMA cho mỗi kết nối SQLite, kiểu lệnh ghi `DbWriteCommand`/`DbActorHandle` và trie tra khoá fact `FactTrie`. Tài liệu dành cho người sửa tầng lưu trữ. Điểm cần biết trước: **actor ghi đang chạy thật nằm ở `liva-native-core/src/db_actor.rs`**, không phải vòng lặp `run_db_actor` của crate này (mục 4); và `ActiveRecallManager` của crate này đã bị đánh dấu `#[deprecated]` (mục 5).

## 1. Thành phần và ai dùng

| Thành phần | Khai báo | Nơi dùng ở runtime | Trạng thái |
|---|---|---|---|
| Đăng ký `sqlite-vec` | `crates/liva-storage/src/sqlite_vec.rs#register_sqlite_vec` | Mỗi kết nối của pool trong `liva-native-core/src/db.rs#CustomSqliteManager::connect` | **[OK]** |
| Bộ PRAGMA | `crates/liva-storage/src/pragmas.rs#configure_connection` | Như trên, re-export thành `db::configure_connection` | **[OK]** |
| `DbWriteCommand`, `DbActorHandle` | `crates/liva-storage/src/lib.rs#DbWriteCommand` | `liva-cua` ghi nhật ký audit qua handle này (`crates/liva-cua/src/audit.rs#run_audit_persistence_worker`); handle được bắc cầu sang actor của native-core | **[OK]** |
| Vòng lặp ghi `run_db_actor` | `crates/liva-storage/src/lib.rs#run_db_actor` | Không có; chỉ test của `liva-storage` và `liva-cua` gọi | **[THIẾU]** |
| `FactTrie` | `crates/liva-storage/src/lib.rs#FactTrie::search` | Active Recall trong `liva-native-core/src/active_recall.rs`, công cụ `crates/liva-tools/src/main.rs` | **[MỘT PHẦN]** — Active Recall tắt mặc định |
| `ActiveRecallManager`, `PendingRecall`, `FactChallenge` | `crates/liva-storage/src/lib.rs#ActiveRecallManager::try_intercept_turn` | Không có; `#[deprecated]`, thay bằng bản trong `liva-native-core` | **[THIẾU]** |

Phụ thuộc (`crates/liva-storage/Cargo.toml`): `rusqlite`, `libsqlite3-sys` 0.28 (feature `bundled`), `r2d2`, `r2d2_sqlite`, `tokio`, `tracing`, `thiserror`, `serde`; build-dependency `cc`. Lỗi chung là `StorageError` với ba biến thể `Db`, `Pool`, `Actor` (`crates/liva-storage/src/lib.rs:12-19`).

## 2. Biên dịch tĩnh `sqlite-vec`

`crates/liva-storage/build.rs#main` dùng crate `cc` biên dịch `c/sqlite-vec.c` (kèm `c/sqlite-vec.h`, include của `libsqlite3-sys` qua `DEP_SQLITE3_INCLUDE`) thành thư viện tĩnh `sqlite_vec`, định nghĩa `SQLITE_CORE=1` và `SQLITE_VEC_STATIC=1`. Cờ tối ưu đặt bằng `flag_if_supported`:

| Trình biên dịch | Cờ |
|---|---|
| MSVC | `/O2`, `/fp:fast`, `/arch:AVX2`, `/utf-8` (không định nghĩa `SQLITE_VEC_ENABLE_AVX` — chú thích trong file ghi nó gây lỗi cú pháp và crash trên MSVC) |
| Khác (GCC/Clang) | `-O3`, `-ffast-math`, `-mavx2`, `-mfma` |

Không cần nạp `vec0.dll` lúc chạy. Đăng ký có hai đường:

- `register_sqlite_vec()` gọi `sqlite3_auto_extension` đúng một lần, lưu kết quả vào `crates/liva-storage/src/sqlite_vec.rs#REGISTRATION_RESULT` (`OnceLock`) và trả `Result<(), rusqlite::Error>`; lần gọi sau trả lại đúng lỗi cũ thay vì `Ok(())` giả.
- `crates/liva-storage/src/sqlite_vec.rs#register_connection_sqlite_vec` khởi tạo trực tiếp trên một kết nối đã mở. `liva-native-core/src/db.rs#load_sqlite_vec` gọi cả hai, bỏ qua nếu `vec_version()` đã chạy được.

## 3. PRAGMA cho mỗi kết nối

`crates/liva-storage/src/pragmas.rs#configure_connection(conn, read_only)`:

| PRAGMA | Giá trị | Áp cho |
|---|---|---|
| `foreign_keys` | `ON` | mọi kết nối |
| `busy_timeout` | `5000` (ms) | mọi kết nối |
| `cache_size` | `-2000` (số âm tính theo KiB, khoảng 2 MB) | mọi kết nối |
| `page_size` | `4096` | mọi kết nối |
| `mmap_size` | `268435456` (256 MiB) | mọi kết nối |
| `temp_store` | `MEMORY` | mọi kết nối |
| `synchronous` | `NORMAL` | mọi kết nối |
| `journal_mode` | `WAL` | chỉ kết nối ghi |
| `journal_size_limit` | `67108864` (64 MiB) | chỉ kết nối ghi |
| `wal_autocheckpoint` | `1000` (trang) | chỉ kết nối ghi |

Pool đọc của native-core mở file với `SQLITE_OPEN_READ_ONLY` nên nhận `read_only = true` (`liva-native-core/src/db.rs#DatabasePool::new`). Số bảng do native-core tạo, không do crate này: xem [liva-native-core](./01-liva-native-core.md) mục 3.

## 4. Actor ghi

**Actor đang chạy — [OK]** (`liva-native-core/src/db_actor.rs#DbActorHandle::try_new`):

- Kênh Tokio có giới hạn 1024 lệnh; vòng lặp chạy trên luồng OS riêng tên `liva-db-writer-actor`, giữ một kết nối ghi cố định.
- Gom lô bằng `try_recv` tới tối đa 50 lệnh, **không chờ theo thời gian**: hàng đợi rỗng là xử lý ngay. Lô dừng khi gặp `Flush` hoặc `Execute`; lệnh đầu là `Flush` hoặc `Execute` thì chạy riêng.
- `liva-native-core/src/db_actor.rs#process_write_batch` tách `CheckpointWal` ra ngoài giao dịch (`PRAGMA wal_checkpoint(PASSIVE)` không chạy được trong transaction); phần còn lại chạy trong `BEGIN IMMEDIATE … COMMIT` (`liva-native-core/src/db_actor.rs#process_transactional_batch`). Một lệnh lỗi thì `ROLLBACK`, báo lỗi cho lệnh đó qua `oneshot` và báo rollback cho các lệnh khác trong lô.
- `DbWriteCommand` của native-core có 14 biến thể có kiểu (`PersistTurn`, `PersistTurnsBatch`, `Execute`, `CheckpointWal`, `ReinforceMemories`, `SaveAgentCheckpoint`, `UpdateFactRecallStats`, `TouchFactAccess`, `Flush`, `InsertL3Triple`, `InsertL3TriplesBatch`, `InsertL3Node`, `InsertL3Edge`, `AppendSessionEvent`) và cập nhật ảnh `CsrGraph` sau khi commit.
- `liva-native-core/src/db_actor.rs#DbActorHandle::to_storage_handle` tạo một `liva_storage::DbActorHandle` (kênh 256) và chuyển từng lệnh của crate này sang actor native-core. `build_app_state` đưa handle đó cho `liva-cua`.

**Vòng lặp của crate này — [THIẾU]** (`crates/liva-storage/src/lib.rs#run_db_actor`): là hàm `async` chạy trên Tokio, nhận `max_batch_size` và `max_batch_wait` làm tham số, có cùng kiểu xử lý `BEGIN IMMEDIATE`/`ROLLBACK`/`COMMIT` (`crates/liva-storage/src/lib.rs#process_transactional_batch`). `DbWriteCommand` ở đây có 4 biến thể: `Execute`, `Flush`, `CheckpointWal`, `AppendSessionEvent` (ghi vào bảng `session_events`, trả `rowid`). Chưa có đường chạy nào gọi vòng lặp này.

Actor tuần tự hoá việc ghi nhưng không bỏ được hoàn toàn lỗi khoá: native-core vẫn có `liva-native-core/src/db.rs#is_transient_sqlite_lock_error` để thử lại khi gặp `SQLITE_BUSY`/`SQLITE_LOCKED`. Thông lượng ghi: chưa đo.

## 5. Trie khoá fact

`FactTrie` là trie theo từng ký tự, không nén cạnh: mỗi nút giữ `children: Vec<(char, TrieNode)>` đã sắp xếp để tìm nhị phân, cờ kết thúc từ và danh sách `fact_keys` (`crates/liva-storage/src/lib.rs:417-422`).

- `crates/liva-storage/src/lib.rs#FactTrie::insert`: `trim` + chữ thường rồi chèn; gắn `fact_key` ở nút cuối, không trùng lặp.
- `crates/liva-storage/src/lib.rs#FactTrie::search`: với mỗi vị trí bắt đầu trong câu người dùng, đi xuống trie tối đa 64 ký tự (`MAX_MATCH_DEPTH`), gom mọi `fact_key` gặp trên đường, bỏ trùng. Độ trễ: chưa đo.
- `crates/liva-storage/src/lib.rs#FactTrie::search_prefix`: tới nút tiền tố rồi gom toàn bộ cây con; tiền tố rỗng trả mọi khoá.

Bản `ActiveRecallManager` trong crate này (trie + `pending_challenges` + `try_intercept_turn(user_text, session_id)`) mang `#[deprecated(note = "Use liva_native_core::active_recall::ActiveRecallManager instead")]`. Bản đang dùng là `liva-native-core/src/active_recall.rs#ActiveRecallManager::try_intercept_turn`, nhận thêm `DatabasePool` và `EncryptionEngine`, và chỉ chạy khi `LIVA_ENABLE_ACTIVE_RECALL` bật.

## 6. Hạn chế đã biết

- Hai cài đặt actor ghi song song tồn tại; bản trong crate này không chạy ở runtime nhưng vẫn được test riêng, nên hai bản có thể lệch nhau mà không ai thấy.
- Các kiểu Active Recall cũ trong crate vẫn được export và vẫn có test, dù đã deprecated.
- Chưa có số đo thông lượng ghi hay độ trễ tra trie.

## Liên quan

- [liva-native-core](./01-liva-native-core.md) — `DatabasePool`, trình tự khởi động, Active Recall
- [liva-cua](./05-liva-cua.md) — dùng `DbActorHandle` cho nhật ký audit
- [liva-tools](./06-liva-tools.md) — công cụ dòng lệnh dùng `FactTrie`
- [Kiến trúc bộ nhớ đa tầng](../01-kien-truc/03-kien-truc-bo-nho-da-tang.md) — bảng, vector, đồ thị L3
- [Sao lưu và xử lý sự cố](../03-phat-trien-van-hanh/05-sao-luu-va-xu-ly-su-co.md) — WAL, khôi phục DB
