---
title: "Mô hình actor và vòng một lượt hội thoại"
updated: 2026-12-05
commit: 430b913f
stale-ok: f9299d27
status: living
covers:
  - crates/liva-llm/src/actor.rs
  - liva-native-core/src/db_actor.rs
  - liva-native-core/src/lib.rs
  - liva-native-core/src/agent/graph/pipeline.rs
  - liva-native-core/src/webrtc/voice_coordinator.rs
  - liva-native-core/src/webrtc/turn_shadow.rs
  - liva-native-core/src/webrtc/pipeline.rs
  - liva-native-core/src/webrtc/prefill_ahead.rs
  - liva-native-core/src/cognitive/policy.rs
  - liva-ui/src/composables/useSpeakerPlayback.ts
---

# Mô hình actor và vòng một lượt hội thoại

Tài liệu này mô tả một lượt hội thoại đi qua lõi như thế nào, các actor nào thực sự chạy và cách lõi quyết định người dùng đã nói xong. Dành cho người sửa đường xử lý chat, thoại hoặc ghi DB. Khác biệt quan trọng nhất so với thiết kế: lõi có **hai đường xử lý riêng** (văn bản và giọng nói), và actor LLM ưu tiên ba cấp tuy được khởi động nhưng **không lệnh runtime nào gửi việc qua nó**.

## 1. Hai đường xử lý một lượt

| | Văn bản (`chat:completion`) | Giọng nói (widget) |
|---|---|---|
| Lối vào | `liva-native-core/src/commands/llm.rs#handle` (cũng như Telegram và API OpenAI) → `liva-native-core/src/lib.rs#handle_chat_completion_scoped` | `liva-native-core/src/webrtc/voice_coordinator.rs#VoiceCoordinator::ingest_mic_chunk` (VAD, ngắt lượt) → STT → `liva-native-core/src/webrtc/pipeline.rs#WebRTCActor::spawn_llm_and_tts` |
| Điều phối | Mã tuần tự trong một hàm | `StateGraph` dựng bởi `liva-native-core/src/agent/graph/pipeline.rs#build_pipeline_graph`, nút vào là `router`, các nút khác: `mcp_tool_exec`, `message_draft`, `tool_exec`, `chat_completion`, `vision` |
| Phạm vi bộ nhớ | `local`/`default` (lệnh IPC); Telegram dùng `telegram:<id>`, API OpenAI dùng hằng `MEMORY_OWNER`/`MEMORY_CONVERSATION` | `local`/`<conversation_id>` của phiên thoại |
| Trạng thái | **[OK]** | **[OK]** |

Đường văn bản, theo thứ tự trong `handle_chat_completion_scoped`:

1. Ghép các lát prompt theo độ ưu tiên: persona (P0), lược đồ công cụ MCP (P1, chỉ khi `LIVA_TOOL_CALLING` bật — từ N10b), lịch sử (P4), lượt người dùng mới nhất (bắt buộc giữ, kèm khối ký ức nếu có; từ N10b/N10d không còn lát ký ức P3 riêng). Dựng bằng `liva-native-core/src/llm/prompt/chat_prompt.rs#build_chat_prompt_slices`.
2. Truy hồi ký ức bằng `liva-native-core/src/agent/graph/memory_scope.rs#recall_context_scoped` — chỉ chạy khi có model embedding, không có thì bỏ qua (xem [bộ nhớ](./03-kien-truc-bo-nho-da-tang.md)). Kết quả vào khối `<recalled_memory>` đặt **sau** câu của người dùng trong lượt cuối, để lịch sử (dựng bằng câu gốc) vẫn là tiền tố KV của lượt sau (chi tiết ở [harness](./05-harness-va-system-prompt.md) mục 4 và 8). **[MỘT PHẦN]**
3. Active Recall: `liva-native-core/src/active_recall.rs#ActiveRecallManager::try_intercept_turn` có thể trả lời thẳng mà không gọi LLM; chỉ bật khi `LIVA_ENABLE_ACTIVE_RECALL=1` (`liva-native-core/src/active_recall.rs#ActiveRecallConfig::from_env`). **[MỘT PHẦN]**
4. Khoá engine llama.cpp dùng chung (`liva-native-core/src/llm/service.rs#LlmService::require_router`), tự tráo sang model expert theo độ khó nếu file model expert đã được cấu hình và tồn tại, rồi sinh có ngân sách token; khi `stream: true` từng mảnh được đẩy qua kênh `tx` (xem [IPC](./04-giao-thuc-ipc-tauri-v2.md)).
5. Lưu lượt hội thoại qua DbActor bằng `liva-native-core/src/agent/graph/memory_scope.rs#persist_turn_scoped` — cũng cần model embedding; thiếu thì lượt không được lưu vào bộ nhớ dài hạn.

Trần token sinh (N14, `3e4a3ba1`): trước khi sinh, bước 4 đặt `request_max_tokens` từ trường `max_tokens` của payload (chỉ API OpenAI điền trường này) và xoá nó sau lượt; kết quả trả thêm `stop_reason` (`liva-native-core/src/llm/engine.rs#StopReason`). Trần thực tế còn tính với `LIVA_LLM_MAX_TOKENS` và phần ngữ cảnh còn lại (`liva-native-core/src/llm/engine.rs#max_new_tokens`; chi tiết ở [cấu hình](../03-phat-trien-van-hanh/01-cau-hinh-va-bien-moi-truong.md)). Đường thoại không có `max_tokens` của request nên chỉ chịu hai ràng buộc còn lại.

Sổ lượt (N13a/N13b, `4f914ff8`, `b27d1198`; N13c, `7fad0203`; C31c-2, `c9aa3d22`): nút `chat_completion` của đường thoại mở một dòng `turn_ledger` qua guard RAII `liva-native-core/src/agent/graph/turn_record.rs#ChatTurnGuard::open_voice` khi vào nút và đóng ở mọi lối ra với lý do `completed`, `aborted` hoặc `error` (`liva-native-core/src/agent/graph/turn_record.rs#map_turn_result`); nếu tác vụ LLM bị `JoinHandle::abort()` lúc `k = 0` trước khi lối ra tường minh kịp chạy, `Drop` của guard tự đóng dòng sổ với `outcome = 'aborted'` và `err_kind = 'session_cancelled'` (tránh treo `ended_at IS NULL`). Từ N13f (`d00da2c2`) lượt `aborted` của đường thoại mang nhãn lý do huỷ trong `err_kind`, thuộc tập đóng `liva-native-core/src/db/turn_ledger.rs#ABORT_ERR_KINDS` (`session_cancelled`, `user_cancelled`, `cancelled_before_generation`, và từ N13j thêm `barge_in`), nên `err_kind` khác rỗng không còn đồng nghĩa với lỗi; từ N13g (`a2b75dbd`) đường văn bản cũng ghi nhãn đó (không có chuỗi lỗi mang lý do thì ghi `user_cancelled`; harness mục 10 điểm 18). Từ N13j (`c69723dc`), `liva-native-core/src/webrtc/pipeline.rs#WebRTCActor::cancel_active_operations` nhận `VoiceCancelReason` (`BargeIn` hoặc `SessionCancelled`) và ghi lý do vào `liva-native-core/src/agent/graph/heard_reply.rs#SpokenTracker::mark_cancel_reason` (cùng `liva-native-core/src/webrtc/pipeline.rs#WebRTCPipelineHandle::last_cancel_reason`) trước khi tăng `active_session_id`: khi người dùng bắt đầu nói lúc trợ lý đang `LlmGenerating` hoặc `TtsSpeaking` (`handle_speech_sustained`, nhánh huỷ ngay của `handle_vad_start`, và `handle_vad_end` trực tiếp lúc lượt đang chạy), lý do là `VoiceCancelReason::BargeIn` → `err_kind = 'barge_in'`, còn `handle_interrupted`, `handle_speak_text`, `handle_llm_completed` giữ `session_cancelled`. Lượt thoại bị huỷ lúc `k = 0` thì tác vụ LLM bị `abort()` ngay (`liva-native-core/src/webrtc/pipeline.rs#WebRTCActor::cancel_active_operations`), nên dòng sổ do `Drop` của guard đóng; từ `79af845c` guard đọc lý do huỷ ở `SpokenTracker` (`liva-native-core/src/agent/graph/turn_record.rs#ChatTurnGuard::with_cancel_tracker`, gắn ở nút `chat_completion`), nên lượt bị ngắt lời mà bị `abort()` vẫn mang `barge_in`, còn huỷ vì lý do khác mang `session_cancelled` (test `liva-native-core/src/agent/graph/pipeline.rs#do_thi_abort_k0_sau_ngat_loi_ghi_barge_in`; trước C31c-2, dòng sổ của trường hợp này treo `ended_at IS NULL`). Từ N13h (`fda9020c`) lượt thoại thành công còn ghi `reused_prefix_tokens` và `outcome = 'max_tokens'` khi dừng vì chạm trần token (`TurnTokens` mang `reused_prefix_tokens` và `hit_max_tokens`). Từ N13i (`bd4b2c2f`) cột `dropped_slices` có giá trị ở cả hai đường: `CompletionOutput` mang `dropped_slice_ids` (nhãn lát do bộ dựng prompt đặt, không chứa lời người dùng), lượt thành công ghi mảng JSON các ID bị ngân sách bỏ (danh sách rỗng ghi `"[]"`), lượt lỗi hoặc huỷ chưa có kết quả ghi `NULL`. Từ N13c, đường văn bản (chat, Telegram, OpenAI) cũng ghi sổ này qua `liva-native-core/src/agent/graph/turn_record.rs#ChatTurnGuard::open`. Khi tráo model tự động lỗi, nút `chat_completion` ghi `tracing::warn!` rồi dùng model hiện có (N15, `9d4ba960`). Nút `router` cấp mã lượt (`turn_id`) và `chat_completion` dùng lại mã đó (N13e, `f5a00a85`), để cặp sự kiện hỏi/quyết định khi `ExecPolicy` trả `ask` gắn đúng lượt (bảng `turn_events`). Đường thoại lúc bị ngắt: nếu người dùng đã nghe ≥ 1 mệnh đề thì checkpoint có tin `assistant` gồm đúng các mệnh đề đó (N23, `7532132d`; `SpokenTracker` nối vào đường phát ở N23b, `4b3a10ed`). Từ M44 (PR #170, `8d6ed220`, `0b464947`) điều này đúng cả khi LLM đã sinh xong và lưu bản trả lời đầy đủ trước lúc TTS phát hết: `liva-native-core/src/webrtc/pipeline.rs#WebRTCActor::cancel_active_operations` chạy `liva-native-core/src/agent/graph/heard_reply.rs#reconcile_interrupted_turn` qua `draining_llm`, rút checkpoint về đúng k mệnh đề đã nghe (k = 0 thì gỡ tin `assistant`) và sửa dòng `turn_ledger` đã `completed` thành `aborted` kèm `partial_reply` mã hoá và `err_kind` theo lý do huỷ ở trên (`liva-native-core/src/agent/graph/turn_record.rs#reconcile_completed_turn_interrupted`); lượt đã nghe đủ (`liva-native-core/src/agent/graph/heard_reply.rs#SpokenTracker::all_clauses_heard`) hoặc đã về `Idle` thì giữ nguyên. Từ N23c (vỏ desktop `4faa0a5c`, PR #44; UI `0fd80d5d`, PR #45), đường production trên widget desktop đã nối xong qua IPC Tauri: khi một chunk loa phát hết tự nhiên trong `liva-ui/src/composables/useSpeakerPlayback.ts#useSpeakerPlayback` (không bắn khi dừng/flush hoặc thiếu `seq_id`), callback `onChunkEnded` trong `liva-ui/src/WidgetApp.vue#speaker` gửi `native_ipc_call` với lệnh `liva-desktop/src-tauri/src/lib.rs#VOICE_ACK_PLAYING_COMMAND` (`"voice:ack_playing"`), vỏ desktop kiểm quyền cửa sổ `widget` và payload `u32` (`liva-desktop/src-tauri/src/lib.rs#parse_voice_ack_playing_request`) rồi chuyển thẳng qua `liva-desktop/src-tauri/src/lib.rs#dispatch_voice_ack_playing` tới `liva-native-core/src/webrtc/voice_coordinator.rs#VoiceCoordinator::ack_playing` và `liva-native-core/src/webrtc/pipeline.rs#WebRTCPipelineHandle::on_ack_playing`; riêng nhánh khung nhị phân `OP_ACK_PLAYING` (`0x04`) qua `liva-native-core/src/webrtc/voice_coordinator.rs#VoiceCoordinator::on_client_frame` vẫn chưa có nơi gọi production ngoài test, và đầu-cuối trên giọng thật chưa đo (harness mục 10 điểm 17). Ngắt lời khi trợ lý đang nói chỉ có hiệu lực sau khi đoạn nói đủ ngưỡng thời lượng (N24, `ca15e598`, harness mục 10 điểm 16); ngoại lệ từ R52 (`148b4a43`, R5-2): đoạn ngắn đã kết thúc lúc `TtsSpeaking` được chạy STT một lần và chỉ huỷ lượt khi cả câu là lệnh dừng trong danh sách cố định, không phải tiếng đệm, không trùng mệnh đề đang phát (`liva-native-core/src/webrtc/stop_command.rs#classify`; chưa chạy trên giọng thật, harness mục 10 điểm 16). Từ C31b (`917cad37`), khi AEC bật, `WebRTCActor` nạp tham chiếu loa cho AEC3 theo nhịp từng khung loa 100 ms (`liva-native-core/src/webrtc/pipeline.rs#emit_speaker_clause_frames`, đệm đầu 2 khung, không dồn cả mệnh đề gây tràn bộ đệm 2 s) và trì hoãn `PipelineEvent::TtsCompleted` tới khi phát hết cộng đuôi trễ phòng 120 ms trước khi `reset_turn_dsp()` chuyển về `Idle` (huỷ ngay khi ngắt lời). **[MỘT PHẦN]**

## 2. Actor LLM và engine dùng chung

**Actor `liva-llm`** (`crates/liva-llm/src/actor.rs#LlmActor::run`):

- Hàng đợi ba cấp `High`/`Normal`/`Low` (`crates/liva-llm/src/actor.rs#Priority`); trước mỗi lệnh, vòng lặp rút hết kênh vào hàng đợi để lệnh ưu tiên cao được lấy trước.
- Mỗi lệnh sinh chạy trong `tokio::task::spawn_blocking`; trong lúc chờ, lệnh mới có ưu tiên cao hơn (hoặc `Shutdown`) bật cờ huỷ `Arc<AtomicBool>` của lệnh đang chạy (`crates/liva-llm/src/actor.rs#LlmActor::handle_command`).
- Được khởi động trong `liva-native-core/src/boot.rs#build_app_state` với kênh dung lượng 128.

**[THIẾU]** trên đường chạy: không có mã runtime nào gửi `GenerateText` vào actor. Chat văn bản, đường thoại và `vision:ask` đều khoá thẳng engine dùng chung `liva-native-core/src/llm/service.rs#SharedRouter` (`Arc<tokio::sync::Mutex<LlamaRouterManager>>`) và giữ khoá suốt lượt sinh. Vì vậy hai lượt đồng thời xếp hàng ở mutex này, không theo độ ưu tiên; huỷ lượt đang sinh đi qua lệnh `llm:cancel`, không qua cờ huỷ của actor.

## 3. DbActor: một luồng ghi SQLite duy nhất

Actor ghi đang chạy là của `liva-native-core`, không phải của `liva-storage`:

- `liva-native-core/src/db_actor.rs#DbActorHandle::try_new` mở kênh bounded dung lượng 1024 và một luồng hệ điều hành riêng tên `liva-db-writer-actor`.
- Gom lô: lấy lệnh đầu tiên, rồi rút **ngay** các lệnh đang chờ sẵn trong kênh, tối đa 50 lệnh; không chờ thêm theo thời gian. Lệnh `Execute` (closure tuỳ ý) và `Flush` cắt lô.
- Mỗi lô chạy trong `BEGIN IMMEDIATE … COMMIT`; một lệnh lỗi làm `ROLLBACK` cả lô và báo lỗi cho mọi lệnh trong lô (`liva-native-core/src/db_actor.rs#process_transactional_batch`).
- Sau `COMMIT`, nếu lô có thay đổi đồ thị tri thức, actor cập nhật bản dựng `CsrGraph` của nó và công bố ảnh chụp mới qua `ArcSwap` cho luồng đọc.
- `liva-cua` ghi nhật ký qua `liva_storage::DbActorHandle`; lõi cầu nối handle đó sang actor thật bằng `liva-native-core/src/db_actor.rs#DbActorHandle::to_storage_handle`.

`crates/liva-storage/src/lib.rs#run_db_actor` (async, có tham số cửa sổ thời gian) chỉ được dùng trong test. Ghi qua một luồng duy nhất làm giảm tranh chấp ghi, nhưng các kết nối vẫn đặt `busy_timeout = 5000` (`crates/liva-storage/src/pragmas.rs#configure_connection`) và lõi vẫn có nhánh nhận diện lỗi khoá tạm thời (`liva-native-core/src/db.rs#is_transient_sqlite_lock_error`).

## 4. Ngắt lượt thoại

VAD Silero chạy trên khung 512 mẫu ở 16 kHz (32 ms), ghép 64 mẫu ngữ cảnh trượt ở cuối khung trước thành đầu vào ONNX `[1, 576]` (32 mẫu ngữ cảnh ở 8 kHz) và xoá ngữ cảnh cùng trạng thái RNN khi reset phiên (`liva-native-core/src/webrtc/vad.rs#VadEngine::reset`). Ba mốc đếm theo số khung im lặng liên tiếp, đều đổi được bằng biến môi trường (`liva-native-core/src/webrtc/vad.rs#VadConfig::from_env`):

| Mốc | Mặc định | Việc xảy ra |
|---|---|---|
| `LIVA_VAD_SPECULATIVE_FRAMES` | 4 khung (~128 ms) | Chạy STT từng phần trên đoạn âm thanh đã có |
| `LIVA_VAD_PROBE_FRAMES` | 6 khung (~192 ms) | Hỏi bộ phân loại Smart Turn |
| `LIVA_VAD_END_FRAMES` | 14 khung (~448 ms) | VAD tự kết thúc lượt nếu chưa bị cắt sớm |

Mốc 4 và 6 khung còn có công tắc `LIVA_SPECULATIVE_PREFILL_ENABLED` / `LIVA_SILENCE_PROBE_ENABLED` (mặc định bật; tắt thì mốc tương ứng là `None`). Công tắc thứ nhất chỉ quyết định việc **chạy STT tạm** ở mốc 4 khung; việc prefill LLM từ bản tạm đó do một biến khác bật, `LIVA_SPECULATIVE_PREFILL` (tắt mặc định, xem phần "Prefill từ bản STT tạm" bên dưới).

**Nạp âm thanh vào STT trên đường thoại (R31, `e1aac80a`)** **[OK]**. Có ba lối vào `SttManager`, và với Parakeet (mặc định cho tiếng Việt) chúng khác nhau:

- Khúc mic trực tiếp trong lúc người dùng nói đi qua `liva-native-core/src/webrtc/pipeline.rs#feed_live_stt` (thân đồng bộ của `WebRTCActor::feed_stt_chunk`, không chờ khoá STT, bỏ khúc nếu lượt đã đổi) rồi `liva-native-core/src/stt/mod.rs#SttManager::feed_live_chunk`. Với Parakeet hàm này **không chạy suy luận** và trả `false`, vì kết quả của khúc không ai đọc; với Nemotron streaming vẫn chạy như cũ.
- Bản tạm ở mốc `LIVA_VAD_SPECULATIVE_FRAMES` (`liva-native-core/src/webrtc/voice_coordinator.rs#VoiceCoordinator::ingest_mic_chunk`, `is_last = false`) và bản cuối khi hết lượt (`liva-native-core/src/webrtc/pipeline.rs`, `is_last = true`) đều gọi `liva-native-core/src/stt/mod.rs#SttManager::feed_full_utterance`: hàm xoá bộ đệm Parakeet trước khi nạp cả câu, để bản tạm không để câu lại trong bộ đệm cho bản cuối nối thêm lần nữa. Theo mô tả của commit và comment trong code, đó là hành vi trước R31 (đọc từ diff, đợt tài liệu này không chạy lại bản cũ).
- Đường IPC `voice:stt_chunk` vẫn gọi `SttManager::feed_audio`, nối các khúc rồi `stt_stop`; có test khoá hành vi đó (`liva-native-core/src/stt/mod.rs#feed_audio_still_appends_chunks_for_ipc_path`).

Test dùng bộ giả mô phỏng bộ đệm của `ParakeetVi` (`liva-native-core/src/stt/mod.rs#parakeet_final_buffer_is_exactly_full_utterance_under_cap`, `#parakeet_final_buffer_keeps_tail_of_utterance_over_cap` cho trường hợp vượt trần `STREAMING_BUFFER_MAX_SAMPLES`, `#parakeet_only_speculative_probe_runs_non_final`) và `liva-native-core/src/webrtc/pipeline.rs#parakeet_live_chunks_run_no_inference_on_default_voice_path`. **Chưa đo:** lượng CPU tiết kiệm trên máy thật, và `wer_bench --engine parakeet --limit 100` (điều kiện (3) của R3-1 trong [nghiên cứu ASR/TTS](../04-ke-hoach/06-nghien-cuu-asr-tts-tieng-viet.md)) chưa chạy lại.

**Cổng từ đánh thức `WakeGate`** **[MỘT PHẦN]**. `liva-native-core/src/wake.rs#WakeGate::from_env` nằm giữa lúc VAD kết thúc lượt và `on_vad_end` trong `liva-native-core/src/webrtc/voice_coordinator.rs`: khi cổng chưa mở thì ở chế độ `asr_prefix`/`hybrid` lượt được chép STT một lần (`transcribe_for_wake`) và đối chiếu cụm đánh thức theo ranh giới từ (`matches_phrase`), còn ở `trained_model` cổng mở qua classifier chạy theo dòng âm thanh (`check_streaming`); không khớp thì lượt bị bỏ, không tới LLM. Tắt mặc định (`LIVA_WAKE_MODE=off`, mọi lượt đi tiếp); `asr_prefix`, `trained_model` hoặc `hybrid` mới bật cổng. Cụm mặc định (`DEFAULT_WAKE_PHRASES`) gồm `hey lyra,lyra,hey lira,hai lyra,hey laira,laira,lire,lyra oi,chao lyra,hey liva` (`LIVA_WAKE_PHRASES` ghi đè được), cổng mở `LIVA_WAKE_WINDOW_SECS` mặc định 45 s sau khớp; classifier mặc định vẫn là `wake_liva_en_v3.onnx` (ngưỡng `0,58`), và bản C28c `wake_lyra_best_medium.onnx` chỉ là opt-in qua `LIVA_WAKE_MODEL_PATHS` kèm đặt tay `LIVA_WAKE_THRESHOLD=0.85` (đo `0,00 FPPH` tiếng Việt và `1,00 FPPH` nhạc nền `musan_music`, chưa đạt đích `0,50` nên không bật mặc định). Khi thiếu file classifier cục bộ (`url: null`), cả `trained_model` lẫn `hybrid` tự lùi về `asr_prefix` kèm một dòng `WARN` nêu tên file thiếu, không gây lỗi cứng.

**Smart Turn v3.2** (`liva-native-core/src/webrtc/turn_shadow.rs#SmartTurnClassifier::evaluate_turn`) là bộ phân loại **âm thanh** dạng ONNX: nhận log-mel 80×800 của 8 giây cuối, trả xác suất người nói đã xong. `crates/liva-core-types/src/lib.rs#AdaptiveTurnDecision::from_probability` chia ba nhánh:

- `p > 0.92` — `ImmediateCutoff`: kết thúc lượt ngay ở mốc dò.
- `0.50 ≤ p ≤ 0.92` — `HesitationWait`; `p < 0.50` — `Incomplete`: chỉ phát sự kiện `voice:turn_arbitration`, chờ tiếp tới mốc kết thúc của VAD (trừ khi bật `LIVA_TURN_EXTEND_ENABLED`, xem bên dưới).

Trạng thái **[MỘT PHẦN]**: code bật mặc định (`LIVA_TURN_GATE_ENABLED`, rơi về `LIVA_TURN_SHADOW_ENABLED`, mặc định `true` — `liva-native-core/src/webrtc/session.rs#VoiceRuntimeConfig::from_env`) nhưng cần file `models/smart_turn_v3.2_cpu.onnx`; thiếu file thì chỉ còn VAD. Hằng `liva-native-core/src/webrtc/turn_taking.rs#SLA_DEADLINE_MS` (225 ms) chỉ dùng để ghi cờ `sla_met` vào log; độ trễ suy luận thực tế của Smart Turn chưa đo. `ActiveTurnGate` (đọc `LIVA_TURN_SPECULATIVE_MS`) là mã không ai gọi lúc chạy và đã bị gỡ ở R55 (`11da2489`); đường chạy thật là `VoiceCoordinator::ingest_mic_chunk` và `VoiceSessionAudio::evaluate_turn`.

**Kéo dài lượt (R5-3, `cf9c5299`)** **[MỘT PHẦN]**. Mô hình mặc định chỉ rút ngắn lượt, không kéo dài. Cờ `LIVA_TURN_EXTEND_ENABLED` (`liva-native-core/src/webrtc/turn_taking.rs#turn_extend_enabled`, **tắt mặc định**) bật cơ chế giữ lượt: nếu lần hỏi Smart Turn gần nhất trả `p < 0.50` (`Incomplete`) thì khi VAD báo hết tiếng nói, `liva-native-core/src/webrtc/session.rs#TurnAudioBuffer::set_turn_extension` giữ lượt thêm tối đa `TURN_EXTEND_MAX_MS` = 3000 ms (tính từ lúc VAD báo hết lượt, tức sau 14 khung im lặng). Nói tiếp trong lúc giữ thì gộp vào cùng lượt và không phát `Started`; hết hạn thì chốt như cũ. Tắt mặc định vì chưa đo trên giọng thật: một phần câu tiếng Việt đã xong mà mô hình coi là chưa xong sẽ phải chờ tới trần thay vì 448 ms; trần 3000 ms lấy theo hai hệ tham chiếu, chưa đo. Test (`liva-native-core/tests/turn_extension_tests.rs`) phủ logic bộ đệm, không chạy giọng thật.

**Prefill từ bản STT tạm (N25, `7413a786`)** **[MỘT PHẦN]**. Bản chép STT từng phần ở mốc 4 khung được gửi vào `liva-native-core/src/webrtc/pipeline.rs#WebRTCActor::handle_speculative_prefill`. Trước N25 hàm này chỉ lưu chuỗi vào một trường không ai đọc; nay nó hỏi `liva-native-core/src/webrtc/prefill_ahead.rs#decide` và, khi quyết định là bắt đầu, chạy `liva-native-core/src/llm/engine.rs#LlamaRouterManager::prefill_ahead_budgeted` trên luồng blocking: dựng prompt giống lượt thật (cùng `liva-native-core/src/llm/mod.rs#chat_messages_from_state` và `liva-native-core/src/webrtc/prefill_ahead.rs#voice_turn_messages`) rồi **chỉ prefill phần đuôi khác KV hiện có, không sinh token**; lượt thật dùng lại tiền tố chung qua cơ chế `common_len` sẵn có. Thiết kế cố ý bỏ phần sinh trước: bản tạm sai thì chỉ mất phần đuôi, không phải bỏ cả câu trả lời.

- Điều kiện bắt đầu (`decide`): bật bằng `LIVA_SPECULATIVE_PREFILL` (`1`/`true`/`on`/`yes`), pipeline đang `VadStart`, lượt cũ không còn ghi checkpoint, bản tạm dài ≥ `MIN_PARTIAL_CHARS` = 8 ký tự sau khi chuẩn hoá khoảng trắng và khác bản đã prefill.
- Huỷ: bản tạm mới huỷ lần cũ; cờ huỷ cũng bật ở các chỗ huỷ thao tác đang chạy (tiếng nói mới ở `handle_vad_start`, `handle_interrupted`, `handle_speak_text`) và khi bản STT cuối về (mọi nhánh). Cờ được hỏi trước mỗi khúc `n_ubatch` (`liva-native-core/src/llm/engine.rs#prefill_tail_with`) nên dừng chậm nhất sau một khúc; KV giữ phần đã decode xong.
- Không tranh khoá: prefill trước chỉ `try_lock` engine, chờ tối đa `AHEAD_LOCK_WAIT` = 400 ms rồi bỏ (log `skip_engine_busy`), và không giữ `GeneratingGuard`.
- Quan sát được: log `prefill_ahead` (`ahead_prefilled_tokens`, `ahead_prompt_tokens`, `ahead_ms`, `ahead_cancelled`), log so bản tạm với bản cuối (`ahead_partial_is_prefix`, `ahead_shared_chars`) và, ở lượt sinh kế tiếp, `ahead_reused_tokens` (số token dùng lại nhờ prefill trước; dấu vết cũ hơn `AHEAD_MARK_MAX_AGE` = 30 s bị bỏ).
- **Chưa đo.** Tắt mặc định vì prefill trước tranh CPU với STT cuối trên máy không GPU, và chưa có số đo trên máy thật cho thấy p50 `stt_done` → `first_token` không tăng (comment đầu `prefill_ahead.rs`). Test hiện có (`liva-native-core/tests/speculative_prefill_tests.rs`) chỉ phủ phần quyết định thuần, bộ lập lịch huỷ và các hàm tính số token dùng lại, không chạy model. Số token prefill sau `stt_done` giảm bao nhiêu, và một lượt thoại thật có chạy đúng chuỗi sự kiện hay không, đều chưa có bằng chứng.

## 5. Chính sách chạy công cụ

Cổng thật trên mọi lời gọi công cụ tới `mcp_tool_exec` là `ExecPolicy` (`auto` / `ask` / `block`) trong `liva-native-core/src/llm/tool_calling.rs#ExecPolicy::for_tool`: cấu hình người dùng thắng, rồi tới `LIVA_MCP_AUTOEXEC`, còn lại chỉ vài công cụ native trong `liva-native-core/src/llm/tool_calling.rs#NATIVE_AUTOEXEC` được tự chạy, mọi công cụ khác mặc định là `ask` (chỉ đề xuất). Ngoại lệ duy nhất ngoài danh sách đó từ N29: `find_file` của `liva-native-core/src/smart_drive.rs` (tìm file qua `ssd_search` của SmartDrive-OS, chỉ đọc) cũng là `auto`; mọi tên khác của cùng server ảo đó vẫn là `ask`. `liva-native-core/src/llm/tool_calling.rs#execute_call` từ chối công cụ không phải `auto`. **[OK]** cho nhánh từ khóa (`liva-native-core/src/agent/graph/intent.rs#route_intent`), là nhánh chạy mặc định. Nhánh để LLM tự chọn công cụ từ lược đồ (`liva-native-core/src/llm/tool_calling.rs#select_tool`) là **[MỘT PHẦN]**: tắt mặc định, bật bằng `LIVA_TOOL_CALLING=1` (`liva-native-core/src/llm/tool_calling.rs#enabled`); server MCP ngoài chỉ vào catalog qua `LIVA_TOOL_CALLING_SERVERS`.

Trần độ dài kết quả công cụ (N26, `c367280e`): mọi nhánh đẩy kết quả vào hội thoại (`ap_dung_chinh_sach_tool` khi `ask`, `mcp_tool_exec`, `tool_exec` và nhánh nhà thông minh trong `liva-native-core/src/agent/graph/pipeline.rs`) cắt qua `liva-native-core/src/llm/prompt/chat_prompt.rs#cap_tool_result` còn tối đa `MAX_TOOL_RESULT_CHARS` = 1 500 ký tự, nối dấu `TOOL_RESULT_TRUNCATED_MARK`. Kết quả **cũ** (trước tin `user` cuối) chỉ bị rút xuống `TRIMMED_TOOL_RESULT_CHARS` = 300 ký tự đúng lúc `liva-native-core/src/agent/state.rs#trim_messages` cắt bậc, để giữa hai lần cắt đầu lịch sử đứng yên và tiền tố KV giữ được. Hai trần này do code chọn tay, chưa đo độ dài kết quả công cụ thật (chú thích ngay trên hằng số).

Gửi tin nhắn đi theo hai pha: nút `message_draft` của đồ thị chỉ gọi `message:draft`; việc gửi chỉ xảy ra khi UI phát `message:confirm`. **[OK]**

Phân hạng rủi ro `RiskTier` (`liva-native-core/src/cognitive/policy.rs:9-29`) có năm mức: R0 (chỉ đọc), R1 (thay đổi hoàn tác được), R2 (quyền cấp sẵn trong phạm vi hẹp), R3 (bắt buộc người dùng duyệt), R4 (cấm hẳn). Bộ phân loại `liva-native-core/src/cognitive/policy.rs#PolicyEngine::classify_tool` chỉ được gọi từ `ScopedToolRegistry` và `ExecutorPolicy`, mà cả hai không có call-site runtime. **[THIẾU]** trên đường chạy.

## 6. Hạn chế đã biết

- Hai đường văn bản và giọng nói tách rời nên hành vi lệch nhau: chat văn bản không đi qua `StateGraph`, không chạy công cụ MCP mà chỉ đưa lược đồ của chúng vào prompt.
- Actor `liva-llm` và hàng đợi ưu tiên của nó là code chạy được nhưng chưa nối dây (mục 2).
- `.env.example` ghi Smart Turn ở "shadow mode" và đặt `LIVA_TURN_SHADOW_ENABLED=0`, trong khi code mặc định bật và dùng kết quả để cắt lượt (mục 4) — code là nguồn sự thật.
- Prefill từ bản STT tạm đã nối dây nhưng tắt mặc định và chưa đo trên máy thật (mục 4); `RiskTier` mới có phần khung (mục 5).

## Liên quan

- [Tổng quan kiến trúc](./01-tong-quan-va-tam-nhin.md) — workspace và bề mặt chạy
- [Bộ nhớ đa tầng](./03-kien-truc-bo-nho-da-tang.md) — những gì DbActor ghi và RAG đọc
- [IPC Tauri và giao thức stdin/stdout](./04-giao-thuc-ipc-tauri-v2.md) — cách lệnh và luồng token tới được lõi
- [Crate liva-llm](../02-thanh-phan/03-liva-llm.md) — chi tiết actor
- [Crate liva-native-core](../02-thanh-phan/01-liva-native-core.md)
