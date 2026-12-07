---
title: "Bộ nhớ đa tầng và truy xuất kết hợp"
updated: 2026-12-07
commit: 445a1bf0
stale-ok: 5671a0c0
status: living
covers:
  - crates/liva-storage/src/lib.rs
  - crates/liva-storage/src/pragmas.rs
  - liva-native-core/src/db.rs
  - liva-native-core/src/db/csr_graph.rs
  - liva-native-core/src/crypto.rs
  - liva-native-core/src/agent/graph/memory_scope.rs
  - liva-native-core/src/db/fts_vietnamese.rs
  - liva-native-core/src/memory_retention.rs
---

# Bộ nhớ đa tầng và truy xuất kết hợp

Tài liệu này mô tả nơi LIVA lưu ký ức, cách truy hồi chúng khi trả lời và cách dữ liệu nhạy cảm được mã hoá. Dành cho người sửa tầng lưu trữ hoặc RAG. Điều kiện quan trọng nhất: **mọi thứ từ tầng vector trở lên chỉ chạy khi có model embedding** (`models/embedding/`); thiếu model thì RAG, đồ thị tri thức trên đường trả lời và việc lưu lượt hội thoại vào bộ nhớ dài hạn đều lặng lẽ bỏ qua. Chưa có số đo độ trễ nào cho các tầng dưới đây.

## 1. Bốn tầng như đang có

| Tầng | Thành phần | Nơi sống | Trạng thái |
|---|---|---|---|
| L0 — Active Recall | Cây tiền tố ký tự `FactTrie` + bộ quản lý câu hỏi ôn tập | RAM | **[MỘT PHẦN]** — bật bằng `LIVA_ENABLE_ACTIVE_RECALL=1` |
| L1 — SQLite WAL | Các bảng quan hệ: `facts`, `events`, `session_events`, `action_audit_ledger`, `cua_audit_ledger`, `turn_ledger`, `turn_events`, `lyra_reports`… | File DB | **[OK]** |
| L2 — Vector + FTS5 | `vec_idx` (sqlite-vec), `vectors_meta`, `vectors_fts` | File DB | **[MỘT PHẦN]** — cần model embedding |
| L3 — Đồ thị tri thức | `l3_nodes`, `l3_edges` + bản nén CSR trong RAM | File DB + RAM | **[TẮT MẶC ĐỊNH TRÊN ĐƯỜNG TRẢ LỜI]** — từ K58 (`QD-MEMORY-0712` mục 4), worker trích bộ ba vẫn chạy nền; bật lại trên đường RAG bằng `LIVA_L3_GRAPH_RECALL=1` hoặc `/memory/l3GraphRecall: true` trong `liva-config.json` (vẫn cần model embedding) |

## 2. L0 — Active Recall

- `FactTrie` (`crates/liva-storage/src/lib.rs#FactTrie::insert`): mỗi nút là một ký tự đã chuyển chữ thường (`TrieNode`, `crates/liva-storage/src/lib.rs:417-422`), danh sách `fact_keys` gắn ở nút kết thúc. Đây là trie từng ký tự, không phải radix trie (không nén đường đi).
- `crates/liva-storage/src/lib.rs#FactTrie::search` quét trượt trên câu người dùng, mỗi vị trí đi sâu tối đa 64 ký tự, trả về các khoá fact khớp.
- Bộ quản lý dùng ở runtime là `liva-native-core/src/active_recall.rs#ActiveRecallManager::try_intercept_turn`: nếu người dùng đang trả lời một câu hỏi ôn tập, hoặc câu hỏi khớp một fact đến hạn ôn, nó trả lời thẳng mà không gọi LLM. Bản `ActiveRecallManager` trong `liva-storage` đã đánh dấu `#[deprecated]`.

## 3. L1 — SQLite WAL và DbActor

`liva-native-core/src/db.rs#DatabasePool::new` mở hai pool trên cùng một file:

| Pool | Kích thước | Ghi chú |
|---|---|---|
| Ghi | tối đa 2 kết nối | Một kết nối được DbActor giữ suốt đời; mọi lệnh ghi ở runtime đi qua actor (xem [mô hình actor](./02-nguyen-ly-cognitive-actor.md)) |
| Đọc | mặc định 4 | Đổi bằng `LIVA_DB_READER_POOL_SIZE` hoặc `LIVA_DB_READERS`, chấp nhận 1–64 (`liva-native-core/src/db.rs#get_reader_pool_size`) |

PRAGMA cho mọi kết nối (`crates/liva-storage/src/pragmas.rs#configure_connection`):

| PRAGMA | Giá trị | Áp cho |
|---|---|---|
| `foreign_keys` | `ON` | mọi kết nối |
| `busy_timeout` | `5000` (ms) | mọi kết nối |
| `cache_size` | `-2000` (khoảng 2 MB) | mọi kết nối |
| `page_size` | `4096` | mọi kết nối |
| `mmap_size` | `268435456` (256 MB) | mọi kết nối |
| `temp_store` | `MEMORY` | mọi kết nối |
| `journal_mode` | `WAL` | kết nối ghi |
| `synchronous` | `NORMAL` | mọi kết nối |
| `journal_size_limit` | `67108864` (64 MB) | kết nối ghi |
| `wal_autocheckpoint` | `1000` (trang) | kết nối ghi |

**Sổ báo cáo `lyra_reports`** (migration 14; `liva-native-core/src/db/reports.rs`; N22a, `750d3e1d`; `liva-native-core/src/db.rs#SCHEMA_VERSION` nay là 15 vì N13e thêm migration 15, `turn_events`, xem dưới): mỗi báo cáo một dòng gồm `created_at`, `kind`, `level` (CHECK `info`/`important`/`urgent`), `title` (ngắn, không nhạy cảm: phần duy nhất được đẩy ra ngoài), `body` (BLOB: bản mã, cùng bộ mã hoá với các trường nhạy cảm khác, NULL nếu rỗng), `source`, `read_at`, `pushed_at`. Ghi qua writer actor (`liva-native-core/src/reports.rs#record_with`); đọc qua lệnh `reports:list`, đánh dấu đã đọc qua `reports:mark_read`, chỉ cấp cho cửa sổ dashboard (`liva-native-core/src/commands/reports.rs`). Màn hình là `liva-ui/src/components/dashboard/ReportsView.vue` (N22b, `c2ae49e1`). Từ N28 (`158545ea`) có thêm lệnh `reports:refresh_learning` (cũng chỉ dashboard) và nguồn báo cáo `learning_deadline` / `learning_daily` do `liva-native-core/src/learning_hub.rs` ghi từ Sirius và Vega; mỗi báo cáo mang khoá chống trùng trong cột `source` (`liva-native-core/src/learning_hub.rs#dedup_source`) và tiêu đề chung chung vì có thể bị đẩy qua Telegram. **[MỘT PHẦN]**

**Sự kiện theo lượt `turn_events`** (migration 15, N13e, `f5a00a85`; `liva-native-core/src/db/turn_events.rs`): mỗi lần `ExecPolicy` trả `ask` (hoặc có bản nháp tin nhắn chờ xác nhận) ghi một dòng `kind = 'ask'` kèm `tool`, `turn_id`, `ask_id`, `expires_at`; khi có kết cục ghi một dòng `kind = 'decision'` cùng `ask_id` với `decision` thuộc `approved`, `denied`, `expired` (ràng buộc CHECK; chỉ mục duy nhất trên `(ask_id, kind)` nên mỗi câu hỏi có tối đa một dòng mỗi loại). Chỉ lưu tên công cụ, không lưu tham số hay nội dung người dùng. Câu hỏi quá hạn được đóng thành `expired` khi ghi câu hỏi mới và một lần lúc khởi động (`liva-native-core/src/db/turn_events.rs#expire_open_asks`). Test: `liva-native-core/tests/turn_events_tests.rs`. **[OK]** cho cặp hỏi/quyết định của `ExecPolicy` và tin nhắn; chưa có lệnh đọc hay màn hình cho bảng này.

**Bộ nhớ thị giác chỉ-chữ `visual_observations` và chốt đồng ý dự phòng `visual_consent_guard`** (migration 16–17, U20 + U20-FU; `liva-native-core/src/db.rs#SCHEMA_VERSION` hiện là 18 sau K51; `liva-native-core/src/visual_memory/mod.rs`, `liva-native-core/src/visual_memory/policy.rs#PrivacyPolicy::evaluate_and_sanitize`, `liva-native-core/src/visual_memory/store.rs#purge_all_observations`, `liva-native-core/src/visual_memory/store.rs#set_db_pending_revoke`, `liva-native-core/src/visual_memory/uia_win.rs`, `liva-native-core/src/visual_memory/collector.rs#spawn_background_collector`): chỉ lưu văn bản cây UIA (duyệt BFS có ngân sách cứng `TraversalBudget`: `MAX_UIA_DEPTH` = 6, `MAX_UIA_NODES` = 128 node giữ, `MAX_VISITED_UIA_NODES` = 256 tổng node thăm, `UIA_CONNECTION_TIMEOUT_MS` = 150, `UIA_TRANSACTION_TIMEOUT_MS` = 200, `UIA_CAPTURE_BUDGET_MS` = 250) đã qua 4 lớp lọc quyền riêng tư (chặn cửa sổ nhạy cảm trước khi gọi UIA — fail-closed khi không đọc được tên tiến trình, tiến trình nâng quyền `TokenElevation` trên Windows, hoặc tiêu đề khớp từ khoá ẩn danh/ngân hàng; bỏ qua node `is_password`/`is_offscreen`; tẩy bí mật bằng `SecretScrubber`; khử trùng lặp bằng **keyed BLAKE3** qua `liva-native-core/src/crypto.rs#EncryptionEngine::keyed_blake3_hex`) và mã hoá AES-256-GCM (`v2:`) cho cả `process_name`, `title_enc` lẫn `text_enc`. **Không lưu ảnh màn hình, không dùng hook bàn phím, không tạo bảng FTS5 plaintext trên đĩa** (tìm kiếm chỉ giải mã trên RAM qua `search_recent_in_ram`; cắt hạn mức FIFO theo `id` đơn điệu kháng lùi đồng hồ; xoá sạch byte-level qua `purge_all_observations` với `PRAGMA secure_delete = ON` + `wal_checkpoint(TRUNCATE)`). Vòng thu thập nền (`liva-native-core/src/visual_memory/collector.rs#VisualCollector::tick_once`) mặc định tắt fail-closed theo đường dẫn tuyệt đối của `consent.json` được ghim một lần lúc khởi động cùng gốc SQLite DB (`liva-native-core/src/consent.rs#pin_consent_file_path_at_boot`, `liva-native-core/src/consent.rs#is_capture_active`, không rơi về đường dẫn tương đối theo CWD), tự tạm dừng khi game mode (`pausedReason = "game_mode"`), kiểm tra lại `liva-native-core/src/consent.rs#consent_epoch` ngay trước giao dịch SQLite để chặn đua TOCTOU khi thu hồi giữa chu kỳ, và nối `consent:revoke` với chuỗi bền vững 3 lớp (`consent.json` → tệp đánh dấu `.revoked.pending` → bảng `visual_consent_guard`, tự đồng bộ lại lúc boot qua `liva-native-core/src/consent.rs#reconcile_pending_revoke_with_db` hoặc phát cảnh báo `liva-native-core/src/consent.rs#UNPERSISTED_REVOKE_WARNING` nếu cả 3 lớp đều lỗi) cùng xoá sạch byte-level và hai lệnh `consent:stats` / `consent:purge` chỉ mở cho dashboard (`liva-native-core/src/commands/consent.rs#handle`, gắn `stateSeq` đơn điệu). Test: `liva-native-core/tests/visual_memory_u20_tests.rs`, `liva-native-core/tests/visual_memory_u20_runtime_tests.rs`.

**Sổ lượt `turn_ledger`** (migration 13, tạo ở `liva-native-core/src/db.rs#MIGRATIONS`; `liva-native-core/src/db/turn_ledger.rs`): mỗi lượt một dòng, mở lúc bắt đầu (`open_turn`) và đóng lúc kết thúc (`close_turn`) với `outcome` thuộc `completed`, `aborted`, `error`, `max_tokens`, `interrupted` (ràng buộc CHECK). Lúc khởi động, `repair_open_turns` đóng mọi dòng còn mở thành `interrupted`; việc này giả định một tiến trình chủ trên một file DB. Bảng này tách khỏi `turn_telemetry`, không đổi bảng đó. **[MỘT PHẦN]**: đường thoại ghi sổ từ N13b, đường chat văn bản, Telegram và API OpenAI từ N13c (`7fad0203`; `entry_path` là `chat`, `telegram` hoặc `openai`, `liva-native-core/src/agent/graph/turn_record.rs`). Cột `reused_prefix_tokens` có giá trị ở đường văn bản (`liva-native-core/src/agent/graph/turn_record.rs#chat_close`) nhưng vẫn trống ở đường thoại; `dropped_slices` luôn trống ở cả hai vì chưa có danh sách lát bị cắt. `partial_reply` trống ở đường văn bản; ở đường thoại, từ N23 (`7532132d`) nó có giá trị khi lượt bị huỷ sau khi người dùng đã nghe ≥ 1 mệnh đề: phần đã nghe được cắt tối đa 2 000 ký tự rồi mã hoá (`liva-native-core/src/agent/graph/heard_reply.rs#partial_reply_for_ledger`, bản mã bắt đầu bằng `v2:`), không bao giờ ghi plaintext. Điều kiện "đã nghe" xem [harness](./05-harness-va-system-prompt.md) mục 10 điểm 17. Giá trị `max_tokens` của `outcome` được ánh xạ ở đường văn bản (`StopReason::MaxTokens`); đường thoại chỉ ánh xạ `completed`, `aborted` và `error`. Cột `err_kind` (N13f, `d00da2c2`): với `outcome = 'error'` là nhãn lỗi; với `outcome = 'aborted'` của **đường thoại** là lý do huỷ thuộc tập đóng `liva-native-core/src/db/turn_ledger.rs#ABORT_ERR_KINDS` (`session_cancelled`, `user_cancelled`, `cancelled_before_generation`), hoặc trống khi nơi gọi chưa biết lý do (ví dụ guard bị drop). Đường văn bản vẫn đóng `aborted` với `err_kind` trống. Vì vậy `err_kind` khác rỗng **không còn đồng nghĩa với lỗi**: truy vấn "lượt lỗi" phải lọc theo `outcome`.

**Hạn công việc `tasks` (K71 `TASK-DUE`):** bảng `tasks` có thêm hai cột tuỳ chọn `due_at` và `due_reminded_at` (UNIX giây), tự nâng cấp idempotent cho DB cũ qua `liva-native-core/src/db.rs#migrate_tasks_due_columns` kèm chỉ mục bộ phận `idx_tasks_due_pending`. Lệnh `add_task` / `update_task` / `get_tasks` (`liva-native-core/src/commands/task.rs#handle`) hỗ trợ đặt, đổi (tự xoá `due_reminded_at`) và xoá hạn; vòng đếm nền dùng lại của K27 (`liva-native-core/src/commands/timer.rs#spawn_timer_loop`) gọi `liva-native-core/src/commands/task.rs#tick_due_tasks` để đánh dấu nhắc nguyên tử đúng một lần cho công việc chưa hoàn tất và phát cùng sự kiện `TimerFiredEvent` đi qua đường thông báo hệ thống của K64.

## 4. L2 — Vector và FTS5

**sqlite-vec biên dịch tĩnh.** `crates/liva-storage/build.rs#main` biên dịch `c/sqlite-vec.c` bằng crate `cc` với `SQLITE_CORE`; trên MSVC thêm `/O2 /fp:fast /arch:AVX2`, trên toolchain khác `-O3 -ffast-math -mavx2 -mfma`. `crates/liva-storage/src/sqlite_vec.rs#register_sqlite_vec` đăng ký extension một lần cho mọi kết nối mới bằng `sqlite3_auto_extension`, kết quả giữ trong một `OnceLock`.

**Lược đồ.** `vec_idx` là bảng `vec0(embedding int8[384])` (`liva-native-core/src/db.rs#MEMORY_VECTOR_DIM`), không khai báo `distance_metric` nên dùng khoảng cách mặc định của vec0; vector được lượng tử hoá `int8` khi ghi và khi hỏi. Siêu dữ liệu nằm ở `vectors_meta` (`content`, `type`, `domain`, `category`, `last_accessed_at`, `access_count`, `decay_weight`…). `vectors_fts` là FTS5 với `tokenize="unicode61 remove_diacritics 0"` (giữ dấu tiếng Việt).

**Model embedding.** `liva-native-core/src/llm/embedder.rs#EmbeddingEngine::embed_query` chạy ONNX trên CPU; thư mục mặc định `models/embedding`, đổi bằng `LIVA_EMBEDDING_MODEL_DIR`; model khuyến nghị `intfloat/multilingual-e5-small` (384 chiều).

**Truy xuất kết hợp.** `liva-native-core/src/db.rs#search_hybrid_vectors` lấy `3 × top_k` ứng viên từ vector (`liva-native-core/src/db.rs#search_similar_vectors`) và từ FTS5 (`liva-native-core/src/db.rs#search_fts_vectors`), rồi cộng điểm Reciprocal Rank Fusion với `K = 60`:

$$\text{Score}(d) = \frac{w_{\text{vec}}}{60 + \text{Rank}_{\text{vec}}(d)} + \frac{w_{\text{fts}}}{60 + \text{Rank}_{\text{fts}}(d)}$$

Đường RAG gọi với `w_vec = w_fts = 1.0` và `top_k` lấy từ `LIVA_RAG_TOP_K` (1–20, mặc định 3) (`liva-native-core/src/agent/graph/memory_scope.rs#recall_context_scoped`, qua `liva-native-core/src/agent/graph/memory_scope.rs#ConversationMemoryScope::search_recalled_hits`). Từ K52 (`d0a8e51c`), truy hồi áp ba lớp lọc trước khi chèn prompt: (1) ngưỡng độ tương đồng cosine ước lượng `LIVA_RAG_MIN_SIMILARITY` (mặc định `0.832`, đặt `0` để tắt; tính bằng `liva-native-core/src/db.rs#vector_distance_to_similarity` và áp trong `liva-native-core/src/db.rs#search_similar_vectors_with_min_similarity` **trước** bước sắp theo suy giảm Ebbinghaus để nhiễu mới không đẩy mất ký ức cũ liên quan); (2) loại `LIVA_RAG_EXCLUDE_RECENT_TURNS` (mặc định `5`, `0–50`) lượt gần nhất cùng `(owner_domain, conversation_category)` qua `liva-native-core/src/db.rs#list_recent_conversation_vec_ids` để tránh lặp lại lượt đang nằm sẵn trong cửa sổ ngắn hạn; và (3) gắn tiền tố ngày tuyệt đối UTC `[YYYY-MM-DD]` cho mỗi ký ức qua `liva-native-core/src/agent/graph/memory_scope.rs#ConversationMemoryScope::format_recalled_hits`. Không có bước xếp hạng lại (reranker) nào.

**Ghi nhận truy cập.** Mỗi lần RAG trả kết quả, DbActor cập nhật `last_accessed_at` và tăng `access_count` của các vector được dùng (`liva-native-core/src/db_actor.rs#DbActorHandle::reinforce_memories`).

## 5. L3 — Đồ thị tri thức CSR

- `CsrGraph` (`liva-native-core/src/db/csr_graph.rs:31-61`) lưu đồ thị dạng Compressed Sparse Row (`row_ptr`, `col_indices`, `weights`); `liva-native-core/src/db/csr_graph.rs#CsrGraph::compile_csr` chuẩn hoá trọng số mỗi hàng về tổng 1.
- Lúc khởi động đồ thị được dựng từ `l3_nodes`/`l3_edges`. Luồng phóng chiếu chạy nền (`liva-native-core/src/memory_consolidation.rs#spawn_projection_consumer`) trích bộ ba từ nội dung lượt hội thoại, ghi vào DB qua DbActor và công bố đồ thị mới. Từ U13b (`dfbf9df4`) bộ trích (`liva-native-core/src/cognitive/triple_extractor.rs#extract_triples`) chỉ lấy dòng của người dùng hoặc văn bản không gắn nhãn: dòng của trợ lý (`LIVA:`, `Assistant:`, `Lyra:`, `Trợ lý:` và các dòng nối tiếp sau nhãn) bị bỏ, câu hỏi (kết thúc bằng `?`) không thành bộ ba, thực thể dài hơn `MAX_ENTITY_CHARS` = 40 ký tự hoặc hơn `MAX_ENTITY_WORDS` = 7 từ bị loại. Trước đó ngưỡng là 80 ký tự và cả câu trả lời của trợ lý từng thành chủ thể của một cạnh (đo ở U13, xem hàng U13 ở §4.1 của [lộ trình](../04-ke-hoach/01-lo-trinh.md)).
- Luồng đọc lấy ảnh chụp đã biên dịch qua `ArcSwap` (`liva-native-core/src/db.rs#DatabasePool::get_compiled_csr_graph`), không giữ khoá ở trạng thái ổn định. Khi `delete_conversation`, `delete_subject` hoặc `sweep_conversation_retention` (`liva-native-core/src/db/deletion.rs#delete_conversation`) xoá cạnh L3 trên SQLite, `liva-native-core/src/db/csr_graph.rs#mark_l3_graph_mutated` tăng bộ đếm thế hệ và lần đọc kế tiếp tự gọi `liva-native-core/src/db.rs#DatabasePool::rebuild_csr_graph` để dựng lại CSR sạch. Khi ghi qua DbActor, actor sửa bản dựng riêng của nó rồi thay cả ảnh chụp, không sửa tại chỗ.
- **Cô lập phạm vi & xoá tận gốc L3 (K51, migration 18 / BL-53 / N77):** `l3_edges` có các cột `owner_domain`, `category`, `source_vec_id`, `created_at` và `valid_to` (dự phòng cho K55). `liva-native-core/src/memory_consolidation.rs#process_pending_batch` gắn đúng `domain`/`category`/`eventId`/`timestamp` của lượt nguồn khi chèn cạnh (dữ liệu cũ nâng từ schema < 18 được gán `memory_owner:local` + `conversation:legacy`, cô lập khỏi Telegram DM/nhóm và bị xoá khi `delete_subject("local")`). Trên đường RAG, `liva-native-core/src/agent/graph/memory_scope.rs#graph_context_block_scoped` lọc đồ thị bằng `liva-native-core/src/db/csr_graph.rs#CsrGraph::filter_by_scope` theo `(scope.storage_domain(), scope.recall_category())` **trước** khi tìm hạt giống, chạy PPR và liệt kê cạnh (`graph_context_block` mặc định khoá vào `memory_owner:local`, không còn đọc toàn cục). Nhờ đó bộ ba từ Telegram DM không lọt vào nhóm Telegram hay chủ khác. `delete_conversation`, `sweep_conversation_retention` và `delete_subject` đều xoá cạnh L3 khớp phạm vi cùng các nút `l3_nodes` mồ côi (giữ nút dùng chung), rồi kích hoạt dựng lại CSR.
- Trên đường RAG (`liva-native-core/src/agent/graph/memory_scope.rs#recall_memory_from_db`, gọi `liva-native-core/src/agent/graph/memory_scope.rs#graph_context_block_scoped`, từ U13b + K51 + K58): **mặc định tắt** từ K58 (`liva-native-core/src/agent/graph/memory_scope.rs#DEFAULT_L3_GRAPH_RECALL_ENABLED = false`, `QD-MEMORY-0712` mục 4) vì đo A/B trên bộ K50 (`data/eval/memory_vi.json`, `n = 3`, `gemma-4-E4B-it-qat-UD-Q4_K_XL`) không tăng độ đúng ở bất kỳ nhóm nào mà tăng token ký ức và chèn cạnh nhiễu; bật lại qua `LIVA_L3_GRAPH_RECALL=1` (ưu tiên) hoặc khoá `/memory/l3GraphRecall` (hoặc `/memory/l3_graph_recall`) trong `liva-config.json` (`liva-native-core/src/agent/graph/memory_scope.rs#l3_graph_recall_enabled`). Khi tắt, đường trả lời bỏ qua hoàn toàn `get_compiled_csr_graph()` và PPR nhưng worker trích bộ ba (`memory_consolidation.rs`) vẫn chạy nền và toàn bộ code L3 được giữ nguyên. Khi bật, tìm tối đa `GRAPH_MAX_SEEDS` = 3 nút hạt giống trong đồ thị con khớp phạm vi (so khớp sau khi chuẩn hoá NFC và chữ thường, nên chuỗi tiếng Việt gõ dạng tổ hợp vẫn khớp: `liva-native-core/src/db/csr_graph.rs#fold_for_match`), chạy Personalized PageRank `GRAPH_PPR_ITERATIONS` = 4 vòng, hệ số giảm 0.85, giữ `GRAPH_PPR_TOP_K` = 8 nút (trước U13b là 3 vòng và 3 nút, và nút ở bước thứ ba bị cắt khỏi khối ký ức) (`liva-native-core/src/db/csr_graph.rs#CsrGraph::personalized_pagerank_readonly`). Khối đưa vào prompt liệt kê **cạnh có quan hệ** giữa các nút được kích hoạt, dạng `- [Tri thức] Trâm works_at Zeta Labs` (`liva-native-core/src/db/csr_graph.rs#CsrGraph::edges_among`, chỉ cạnh gốc, không kèm cạnh ngược tự thêm cho đồ thị hai chiều), rồi mới tới nút có thuộc tính hoặc nút chưa nằm trong cạnh nào. Bước này nằm sau điều kiện "có model embedding" trong `recall_context_scoped`, nên thiếu model thì đồ thị không được đọc.

## 6. Mã hoá dữ liệu

Engine: `EncryptionEngine` (`liva-native-core/src/crypto.rs#EncryptionEngine::new`).

| Thuộc tính | Giá trị trong code |
|---|---|
| Thuật toán | AES-256-GCM với nonce 16 byte (`liva-native-core/src/crypto.rs#Aes256Gcm16`), tag 16 byte |
| Khoá mỗi bản ghi | HKDF-SHA256(khoá gốc, salt ngẫu nhiên 16 byte của bản ghi, `info = "liva-facts-encryption-v2"`) (`liva-native-core/src/crypto.rs#EncryptionEngine::derive_key`) |
| Định dạng | `v2:salt:iv:tag:cipher` (hex) (`liva-native-core/src/crypto.rs#EncryptionEngine::encrypt`); định dạng v1 cũ chỉ còn đọc và được nâng lên v2 lúc khởi động (`liva-native-core/src/db.rs#migrate_facts_encryption`) |
| Khoá gốc | Khoá thiết bị 32 byte sinh tự động, niêm phong bằng Windows DPAPI trong file `.device_key` cạnh DB (`liva-native-core/src/keystore.rs#DEVICE_KEY_FILE`), hoặc `LIVA_ENCRYPTION_KEY` để khôi phục |

Dữ liệu được mã hoá:

- `facts.value` (`liva-native-core/src/db.rs#set_fact`).
- `vectors_meta.content` khi `type = "conversation_turn"` (`liva-native-core/src/db.rs#upsert_vector`); các lượt này cũng **không** được chép vào `vectors_fts`, nên chỉ tìm được bằng vector.

Các loại vector khác và phần lớn các bảng còn lại lưu ở dạng rõ.

Kho bí mật của vỏ desktop (khoá API…) là Stronghold, khoá dẫn xuất bằng Argon2id (`liva-desktop/src-tauri/src/lib.rs#derive_vault_key`, tham số mặc định của `rust-argon2` 2.1.0: 19 MiB, 2 lượt) từ một bí mật máy niêm phong DPAPI (`.vault_secret`) hoặc `LIVA_STRONGHOLD_PASSWORD`. Không có bước nào hỏi mật khẩu người dùng.

## 7. Suy giảm và dọn dẹp

- **Hai hàm suy giảm.** (a) **[THIẾU]** `liva-native-core/src/db/fts_vietnamese.rs#compute_ebbinghaus_decay` tính `exp(-tuổi / (τ · (1 + 0.2 · min(access_count, 5))))` với τ = 180 ngày cho fact cá nhân/sở thích, 30 ngày cho loại khác, kẹp trong [0.1, 1]; fact do người dùng sửa, khai báo rõ hoặc được ghim luôn bằng 1. Hàm này (và bản RRF có suy giảm trong cùng file) không có call-site ngoài test. (b) **[OK]** `liva-native-core/src/db.rs#search_similar_vectors` nhân điểm tương tự với hệ số `exp(-Δngày / (30 · (1 + 0.2 · ln(1 + n))))` kẹp trong [0.05, 1] (Δngày tính từ `last_accessed_at`, không có thì từ `created_at`; n là `access_count`), nên thứ hạng nhánh vector trong RRF có suy giảm theo thời gian; mỗi lần RAG trả ký ức, `liva-native-core/src/agent/graph/memory_scope.rs#recall_context_scoped` gọi `reinforce_memories` làm mới `last_accessed_at` và tăng `access_count`. Cột `decay_weight` có nhân vào điểm nhưng chỉ được ghi bằng hằng 1.0 khi chèn hoặc upsert (`liva-native-core/src/db.rs`), nên trên thực tế không ảnh hưởng thứ hạng.
- **Xoá theo tuổi** **[MỘT PHẦN]**. Chỉ chạy khi đặt `LIVA_MEMORY_RETENTION_DAYS` (tối đa 36 500); mặc định không tự xoá gì. Khi bật, worker quét mỗi `LIVA_MEMORY_RETENTION_INTERVAL_SECS` (mặc định 3 600 s) và xoá hội thoại cũ theo lô `LIVA_MEMORY_RETENTION_BATCH_SIZE` (mặc định 10, tối đa 25) (`liva-native-core/src/memory_retention.rs#RetentionPolicy::from_env`). Không có bước tỉa cạnh đồ thị theo trọng số.

## 8. Hạn chế đã biết

- Thiếu model embedding thì L2, L3 trên đường trả lời và việc lưu lượt hội thoại đều tắt mà không báo lỗi cho người dùng (chỉ có log `WARN` lúc khởi động).
- Mã hoá chỉ phủ `facts.value` và nội dung lượt hội thoại; các loại ký ức khác — gồm `l3_nodes`/`l3_edges` — hiện vẫn lưu dạng rõ trên SQLite (K51 đã ghi phương án mã hoá L3 cho vòng sau: mã hoá `label`/`properties` bằng AES-256-GCM `v2:` kèm `id` là keyed BLAKE3 để giữ khoá ngoại, giải mã khi nạp vào CSR trên RAM; chưa cài trong K51).
- Hàm suy giảm `compute_ebbinghaus_decay` và bản RRF có suy giảm trong `fts_vietnamese.rs` chỉ có test gọi; suy giảm thật trên đường trả lời nằm trong `search_similar_vectors` (mục 7).
- Khối đồ thị L3 và các đoạn ký ức tìm được vẫn **cùng chịu một trần** `liva-native-core/src/llm/prompt/chat_prompt.rs#MAX_RECALLED_MEMORY_CHARS` = 1 500 ký tự, cắt từ đuôi (`liva-native-core/src/llm/prompt/chat_prompt.rs#recalled_memory_block`); không có ngân sách ký tự riêng cho đồ thị. **Thứ tự đã đổi hai lần.** U13c (`f10f1ab2`) đặt đồ thị trước RAG để trần không cắt mất nó; số đo lặp lại cho thấy thứ tự đó làm câu trả lời bỏ tên "Zeta Labs" (xem hàng U13 ở §3 và §4.1 của [lộ trình](../04-ke-hoach/01-lo-trinh.md)). U13d (`84dac6a0`) đưa về **RAG trước, đồ thị sau**: `liva-native-core/src/agent/graph/memory_scope.rs#combine_memory_parts` đo tổng độ dài như `recalled_memory_block` (số ký tự sau `neutralize_block_tags`, nay `pub(crate)` ở `chat_prompt.rs`); nếu RAG + `\n` + đồ thị vượt trần thì bỏ dần dòng **cuối** của RAG tới khi vừa, không cắt giữa dòng, nên đồ thị không bị trần cắt; nếu riêng đồ thị đã vượt trần thì trả chỉ đồ thị và `recalled_memory_block` cắt như cũ; một trong hai phần rỗng thì giữ nguyên phần kia. `recalled_memory_block` khi phải cắt vẫn lùi về ranh giới dòng gần nhất (nếu phần giữ lại không có dòng nào thì cắt cứng). Test khoá: `rag_dai_vuot_tran_van_giu_du_ba_su_that_do_thi`, `ca_hai_vua_tran_thi_rag_dung_truoc_do_thi` và `rag_dai_chi_bo_nguyen_dong_va_khong_cat_do_thi` (đều trong `memory_scope.rs`), `khoi_ky_uc_cat_o_ranh_gioi_muc_khong_cat_giua_su_that` (trong `chat_prompt.rs`). Hệ quả chưa đo: một đồ thị đủ lớn tự nó vượt 1 500 ký tự thì vẫn bị cắt từ đuôi. Trần này chưa đo (comment trên hằng ghi "chưa đo, chốt sau"). Ảnh hưởng của thứ tự lên chất lượng câu trả lời: sau U13d tiêu chí "nhắc đủ ba chi tiết" đo được 3/5 lần trên model thật, chưa đủ để kết luận (U13 vẫn mở ở §3 của lộ trình).
- U13b đã đổi dữ liệu mẫu của `liva-native-core/tests/semantic_consolidation_tests.rs` bằng cách dời sự thật từ dòng trợ lý sang dòng người dùng (vì dòng trợ lý nay không sinh bộ ba), và thêm `liva-native-core/src/memory_consolidation.rs#luot_tro_ly_khong_sinh_thuc_the_l3`. Lượt phản biện của U13b ghi "CẦN SỬA", trong đó có nhận xét (mức nhỏ) rằng test mới chưa kiểm đúng điều nó tuyên bố; điểm này chưa được sửa và đợt tài liệu này không xác định test nào.
- Chưa có số đo độ trễ cho trie, truy vấn kết hợp hay PPR; mọi con số kiểu "< 0.1 ms" trong tài liệu cũ không có nguồn.

## Liên quan

- [Mô hình actor và vòng một lượt hội thoại](./02-nguyen-ly-cognitive-actor.md) — DbActor và hai đường gọi RAG
- [Tổng quan kiến trúc](./01-tong-quan-va-tam-nhin.md)
- [Crate liva-storage](../02-thanh-phan/02-liva-storage.md) — PRAGMA, sqlite-vec, `FactTrie`
- [Mô hình AI và tài nguyên](../03-phat-trien-van-hanh/02-mo-hinh-ai-va-tai-nguyen.md) — lấy model embedding ở đâu
- [Sao lưu và xử lý sự cố](../03-phat-trien-van-hanh/05-sao-luu-va-xu-ly-su-co.md)
