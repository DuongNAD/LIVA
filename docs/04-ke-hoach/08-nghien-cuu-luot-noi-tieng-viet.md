---
title: "Nghiên cứu nhận biết hết lượt và ngắt lời cho tiếng Việt"
updated: 2026-11-30
commit: 79907642
status: living
covers:
  - liva-native-core/src/webrtc/vad.rs
  - liva-native-core/src/webrtc/turn_taking.rs
  - liva-native-core/src/webrtc/turn_shadow.rs
  - liva-native-core/src/webrtc/session.rs
  - liva-native-core/src/webrtc/voice_coordinator.rs
  - liva-native-core/src/webrtc/pipeline.rs
  - liva-native-core/src/webrtc/prefill_ahead.rs
  - crates/liva-core-types/src/lib.rs
  - data/models-manifest.json
---

# Nghiên cứu nhận biết hết lượt và ngắt lời cho tiếng Việt

Tài liệu này khảo sát cách một trợ lý giọng nói thời gian thực quyết định **người dùng đã nói xong chưa** (phát hiện hết lượt) và **người dùng có đang ngắt lời không** (barge-in), rồi đối chiếu với những gì Lyra đang làm. Trọng tâm là điều riêng của tiếng Việt: ngôn ngữ có thanh điệu, câu lệnh rất ngắn ("dừng", "thôi") lẫn với tiếng đệm cũng rất ngắn ("ừ", "vâng", "dạ"), và một máy chỉ có CPU dùng chung cho VAD, STT, LLM và TTS. Đề xuất mới mang tên tạm `R5-1`…`R5-6` và **chưa** được thêm vào [lộ trình](./01-lo-trinh.md).

Tài liệu nối tiếp mục 3 của [đối chiếu harness bên ngoài](./03-doi-chieu-harness-ben-ngoai.md) (R1-2 thành N24, R1-3 thành N25) và dùng lại kết luận về STT tạm của [nghiên cứu ASR/TTS tiếng Việt](./06-nghien-cuu-asr-tts-tieng-viet.md) (R3-1). Phần đã nói ở hai tài liệu đó không chép lại.

**Cách đọc nguồn và giới hạn.** Mọi nguồn ngoài được đọc ngày 30/11/2026 qua công cụ đọc web của phiên làm việc (WebFetch, WebSearch). Công cụ này trả **bản tóm lược do model sinh**, không trả nguyên văn; tên trường và con số dưới đây lấy từ bản tóm lược và chưa so từng dòng với trang gốc. Tài liệu và mã đọc ở nhánh mặc định tại ngày đọc, không ghim commit. **Mọi con số của nguồn ngoài là số của họ** (bộ dữ liệu, cấu hình và máy của họ), không phải số đo trên Lyra. Nguồn nào chỉ biết qua kết quả tìm kiếm (không mở được trang gốc) thì ghi rõ ở cột "Loại". Phần "Lyra" đối chiếu với code ở `79907642` bằng grep và đọc trực tiếp; chỗ nào chỉ suy từ code mà chưa chạy thì ghi "suy từ code". Không có giấy phép nào được đọc ở mức văn bản pháp lý đầy đủ; đây không phải ý kiến pháp lý.

## 1. Nguồn

| # | Nguồn | URL đã đọc | Giấy phép (theo trang) | Loại | Ngày đọc |
|---|---|---|---|---|---|
| S1 | Smart Turn (Pipecat), README kho mã | https://github.com/pipecat-ai/smart-turn | BSD-2-Clause | Kho mã | 30/11/2026 |
| S2 | Smart Turn v3, model card | https://huggingface.co/pipecat-ai/smart-turn-v3 | bsd-2-clause | Model card | 30/11/2026 |
| S3 | Smart Turn v3, báo cáo đo theo phiên bản | https://huggingface.co/pipecat-ai/smart-turn-v3/blob/main/benchmarks/smart-turn-v3.0.md, `…/smart-turn-v3.1-cpu.md`, `…/smart-turn-v3.2-cpu.md`, `…/smart-turn-v3.2-gpu.md` | Như S2 | Báo cáo đo | 30/11/2026 |
| S4 | Daily, "Announcing Smart Turn v3, with CPU inference in just 12ms" (đăng 11/09/2025) | https://www.daily.co/blog/announcing-smart-turn-v3-with-cpu-inference-in-just-12ms/ | Bài viết công khai | Blog chính chủ | 30/11/2026 |
| S5 | Daily, "Smart Turn v3.2: Handling noisy environments and short responses" (đăng 07/01/2026) | https://www.daily.co/blog/smart-turn-v3-2-handling-noisy-environments-and-short-responses/ | Bài viết công khai | Blog chính chủ | 30/11/2026 |
| S6 | Bộ kiểm thử Smart Turn v3.2 | https://huggingface.co/datasets/pipecat-ai/smart-turn-data-v3.2-test | CC BY 4.0 | Thẻ dữ liệu | 30/11/2026 |
| S7 | Pipecat: tài liệu "speech input" và mã tham chiếu | https://docs.pipecat.ai/pipecat/learn/speech-input, https://reference-server.pipecat.ai/en/latest/_modules/pipecat/audio/vad/vad_analyzer.html, https://reference-server.pipecat.ai/en/latest/_modules/pipecat/audio/turn/smart_turn/base_smart_turn.html | Mã Pipecat: BSD-2-Clause (xem nguồn 2a của tài liệu R1) | Tài liệu, mã nguồn | 30/11/2026 |
| S8 | Pipecat: chiến lược mở lượt theo số từ (`MinWordsUserTurnStartStrategy`) | https://docs.pipecat.ai/server/utilities/user-turn-strategies, https://docs.pipecat.ai/pipecat/migration/migration-1.0 | Như S7 | Chỉ qua kết quả tìm kiếm; mã đã đọc ở tài liệu R1 mục 3.2 | 30/11/2026 |
| S9 | LiveKit Agents: tài liệu lượt nói | https://docs.livekit.io/agents/build/turns/, https://docs.livekit.io/agents/logic/turns/tuning.md, https://docs.livekit.io/agents/logic/turns/turn-detector.md | Mã Agents: Apache-2.0 (tài liệu R1); mô hình phát hiện lượt văn bản và `v1-mini`: "LiveKit Model License" (chưa đọc văn bản) | Tài liệu | 30/11/2026 |
| S10 | Silero VAD | https://github.com/snakers4/silero-vad, https://raw.githubusercontent.com/snakers4/silero-vad/master/src/silero_vad/utils_vad.py | MIT (thanh bên của kho; huy hiệu ghi khác, chưa mở file LICENSE) | Kho mã | 30/11/2026 |
| S11 | Namo Turn Detector v1, bản tiếng Việt (VideoSDK) | https://huggingface.co/videosdk-live/Namo-Turn-Detector-v1-Vietnamese | apache-2.0 | Model card | 30/11/2026 |
| S12 | TEN Turn Detection | https://github.com/TEN-framework/ten-turn-detection, https://huggingface.co/TEN-framework/TEN_Turn_Detection | Thẻ HF ghi Apache-2.0; README GitHub ghi Apache-2.0 "with additional restrictions" | Chỉ qua kết quả tìm kiếm | 30/11/2026 |
| S13 | Inoue, Jiang, Ekstedt, Kawahara, Skantze, "Multilingual Turn-taking Prediction Using Voice Activity Projection", LREC-COLING 2024 | https://arxiv.org/abs/2403.06487, https://arxiv.org/html/2403.06487v3 | Bài báo CC BY 4.0; giấy phép mã/mô hình không nêu | Bài báo | 30/11/2026 |
| S14 | Full-Duplex-Bench v1 và v1.5 | https://arxiv.org/abs/2503.04721, https://arxiv.org/html/2503.04721v3, https://arxiv.org/abs/2507.23159, https://github.com/DanielLin94144/Full-Duplex-Bench | Bài báo v1: CC BY-NC-SA 4.0; kho: file LICENSE chưa mở, README ghi riêng giấy phép từng phần dữ liệu (CANDOR bị giới hạn) | Bài báo, kho mã | 30/11/2026 |
| S15 | FireRedChat (pVAD chặn ngắt lời giả) | https://arxiv.org/abs/2509.06502 | Không thấy mã hay giấy phép mã trên trang | Bài báo (chỉ tóm tắt) | 30/11/2026 |

Không đọc được: mã `base_smart_turn.py` và `vad_analyzer.py` trên github.com và raw.githubusercontent.com (HTTP 503; đã đọc bản trên reference-server.pipecat.ai thay thế); hai bài ngôn ngữ học về ngữ điệu và lượt nói tiếng Việt tìm được qua tìm kiếm (Speech Prosody 2010 về "ờ/ừ" trong hội thoại điện thoại, và Ha & Grice 2017, *Journal of Pragmatics* 107) vì PDF trả về dạng nhị phân, nên tài liệu này **không** dùng kết luận của chúng.

## 2. Hiện trạng của Lyra

### 2.1 Các mốc thời gian đang chạy

Khung VAD mặc định 512 mẫu ở 16 kHz, tức 32 ms (`liva-native-core/src/webrtc/vad.rs#VadConfig::default`). `liva-native-core/src/webrtc/vad.rs#VadConfig::from_env` dựng cấu hình sản phẩm; mọi mốc dưới đây tính từ hằng số trong code, chưa đo trên máy thật.

| Mốc | Giá trị mặc định | Ở đâu |
|---|---|---|
| Ngưỡng xác suất tiếng nói của Silero | 0,5, một ngưỡng chung cho cả bắt đầu và kết thúc (không có ngưỡng trễ) | `liva-native-core/src/webrtc/vad.rs#VadConfig::default`, so sánh ở `liva-native-core/src/webrtc/vad.rs#VadEngine::run_inference` |
| Bắt đầu tiếng nói (`SpeechStart`) | 1 khung (32 ms) nếu xác suất từ 0,85, hoặc từ 0,70 kèm năng lượng RMS từ 4 lần ngưỡng năng lượng; còn lại 3 khung liên tiếp (96 ms) | `liva-native-core/src/webrtc/vad.rs#VadEngine::update_state_machine_with_metrics` |
| Âm thanh trước `SpeechStart` đưa vào lượt | 1 536 mẫu (96 ms) | `liva-native-core/src/webrtc/voice_coordinator.rs` gọi `TurnAudioBuffer::new(1536)` |
| Bản STT tạm cho prefill trước | 4 khung im lặng (128 ms), `LIVA_VAD_SPECULATIVE_FRAMES` | `liva-native-core/src/webrtc/vad.rs#VadConfig::from_env` |
| Hỏi Smart Turn | 6 khung im lặng (192 ms), `LIVA_VAD_PROBE_FRAMES` | như trên |
| Hết lượt do VAD | 14 khung im lặng (448 ms), `LIVA_VAD_END_FRAMES` | như trên |
| Lượt ngắn nhất được giữ | 1 600 mẫu (100 ms) | `liva-native-core/src/webrtc/session.rs#TurnAudioBuffer::MIN_TURN_SAMPLES` |
| Lượt dài nhất | 320 000 mẫu (20 s), quá thì cắt thành lượt mới | `liva-native-core/src/webrtc/session.rs#TurnAudioBuffer::MAX_TURN_SAMPLES` |
| Ngưỡng ngắt lời khi Lyra đang nói (N24) | 300 ms, đổi ra khung bằng làm tròn lên: 10 khung, tức 320 ms tiếng nói cộng dồn | `liva-native-core/src/webrtc/vad.rs#DEFAULT_BARGE_IN_MIN_MS`, `liva-native-core/src/webrtc/vad.rs#barge_in_sustained_frames` (test `sustained_frames_round_up_from_ms` khẳng định 10 khung) |
| Bản tạm ngắn nhất đáng prefill (N25) | 8 ký tự | `liva-native-core/src/webrtc/prefill_ahead.rs#MIN_PARTIAL_CHARS` |

### 2.2 Phát hiện hết lượt

- **Mô hình.** Smart Turn v3.2 bản CPU, `models/smart_turn_v3.2_cpu.onnx`, 8 679 182 byte, ghim revision Hugging Face trong `data/models-manifest.json` (nhóm `turn-shadow`, profile `full`, không bắt buộc). `liva-native-core/src/webrtc/turn_shadow.rs#SmartTurnClassifier::predict` dựng log-mel 80×800 của 8 giây cuối theo công thức của Pipecat rồi chạy ONNX với một luồng (`with_intra_threads(1)` trong `liva-native-core/src/webrtc/turn_shadow.rs#SmartTurnClassifier::new`).
- **Ba nhánh.** `crates/liva-core-types/src/lib.rs#AdaptiveTurnDecision::from_probability`: p > 0,92 là `ImmediateCutoff`, 0,50 ≤ p ≤ 0,92 là `HesitationWait`, p < 0,50 là `Incomplete`. Ở 192 ms im lặng, `liva-native-core/src/webrtc/voice_coordinator.rs#VoiceCoordinator::ingest_mic_chunk` hỏi mô hình qua `liva-native-core/src/webrtc/session.rs#VoiceSessionAudio::evaluate_turn`. Nhánh `ImmediateCutoff` chốt lượt ngay. Hai nhánh còn lại **chỉ ghi log và phát sự kiện** `voice:turn_arbitration`; lượt vẫn kết thúc khi VAD đếm đủ 14 khung im lặng (448 ms).
- **Hệ quả, suy từ code.** Mô hình chỉ **rút ngắn** được lượt, không bao giờ **kéo dài** được: kể cả khi nó nói "chưa xong" (p < 0,5), người dùng ngập ngừng quá 448 ms vẫn bị cắt. Pipecat làm ngược lại: khi mô hình nói chưa xong thì giữ lượt tới khi im lặng đủ `stop_secs` = 3 giây (S7, `base_smart_turn`). Ngưỡng 0,92 không có nguồn trong code hay comment; S1 và Pipecat coi p > 0,5 là xong (`TurnVerdict.complete` của Lyra cũng dùng 0,5 nhưng không ai đọc trường đó để quyết định).
- **Code mồ côi.** `ActiveTurnGate` (`liva-native-core/src/webrtc/turn_taking.rs` `ActiveTurnGate::new`, đã gỡ ở R55, `11da2489`) chỉ được tạo trong test của chính file đó (grep `ActiveTurnGate::new` trong `liva-native-core/src` và `liva-native-core/tests`). Đường chạy thật chỉ dùng hằng `liva-native-core/src/webrtc/turn_taking.rs` `ActiveTurnGate::SLA_DEADLINE_MS` (đường `ActiveTurnGate::` đã gỡ ở R55, `11da2489`; nay là hằng module `SLA_DEADLINE_MS`) để ghi cờ `sla_met`. Vì vậy biến `LIVA_TURN_SPECULATIVE_MS` (đọc trong `ActiveTurnGate::new`) không có tác dụng. Comment đầu `turn_taking.rs` ghi suy luận ONNX "≈ 11.2 ms" trên CPU; không có phép đo nào trong repo đi kèm con số đó.
- **Lệch nhỏ trong log.** Khi có bản STT tạm, `VoiceCoordinator::ingest_mic_chunk` ghi log "at 140ms mark" và gửi `silence_duration_ms: 140` cố định, trong khi mốc thật là 4 khung = 128 ms.

### 2.3 Ngắt lời

- **Đang nói (`TtsSpeaking`).** `liva-native-core/src/webrtc/pipeline.rs#WebRTCActor::handle_vad_start` không huỷ ngay mà giữ `pending_barge_in`; `liva-native-core/src/webrtc/pipeline.rs#WebRTCActor::handle_speech_sustained` huỷ khi VAD phát `SpeechSustained` (đủ 10 khung có tiếng). Nếu đoạn nói kết thúc trước đó, `liva-native-core/src/webrtc/pipeline.rs#WebRTCActor::handle_vad_end` ghi "TTS continues" và bỏ đoạn đó. Comment ở `DEFAULT_BARGE_IN_MIN_MS` ghi thẳng đánh đổi: lệnh "dừng" khoảng 0,2 s (số ước lượng trong comment, chưa đo) bị bỏ.
- **Chưa nói (`LlmGenerating`, `SttProcessing`, `Idle`).** `SpeechStart` huỷ ngay mọi tác vụ (`liva-native-core/src/webrtc/pipeline.rs#WebRTCActor::begin_speech`). Suy từ code: một tiếng đệm cuối câu nói sau khoảng lặng dài hơn 448 ms (ví dụ "…nhé. ạ") mở lượt mới và huỷ lượt vừa chốt; chưa dựng test.
- **Không có** phân biệt tiếng đệm với lệnh, không có STT trên đoạn ngắn, không có "phát tiếp sau ngắt lời giả".

### 2.4 Khử vọng (AEC) và ngắt lời

- AEC là Sonora AEC3 (comment đầu `liva-native-core/src/webrtc/aec.rs`). Mặc định **bật trên Windows, tắt trên hệ khác** (hằng `DEFAULT_AEC_ENABLED` hai nhánh `cfg` ở `liva-native-core/src/webrtc/session.rs:20-24`, đọc ở `liva-native-core/src/webrtc/session.rs#VoiceRuntimeConfig::from_env`). Tín hiệu tham chiếu được nạp ở `liva-native-core/src/webrtc/pipeline.rs#WebRTCActor::spawn_tts_receiver`; comment ngay đó vẫn ghi "opt-in, off by default", lệch với code.
- Khi đang nói và có ngưỡng ngắt lời, `VoiceCoordinator::ingest_mic_chunk` **giữ** tham chiếu AEC tới khi `SpeechSustained` xác nhận rồi mới xoá; lúc rảnh thì xoá ngay ở `Started`.
- `.env.example` đặt `LIVA_AEC_ENABLED=0` và `LIVA_TURN_SHADOW_ENABLED=0`. Ai chép file đó thành `.env` thì chạy **không AEC và không Smart Turn**, khác mặc định của code. Trường `note` của nhóm `turn-shadow` trong `data/models-manifest.json` cũng ghi "tắt mặc định", trong khi `VoiceRuntimeConfig::from_env` mặc định bật.

### 2.5 Prefill trước từ bản STT tạm (N25)

Mô tả đầy đủ ở [mô hình actor](../01-kien-truc/02-nguyen-ly-cognitive-actor.md) và hàng N25 của lộ trình. Điểm liên quan đến tài liệu này: bản tạm lấy ở 128 ms im lặng, **trước** khi Smart Turn được hỏi (192 ms); `liva-native-core/src/webrtc/prefill_ahead.rs#decide` bỏ bản tạm dưới 8 ký tự và bản không đổi; tính năng tắt mặc định (`liva-native-core/src/webrtc/prefill_ahead.rs#enabled`). Nghi vấn bộ đệm STT khi bản tạm chạy trên Parakeet đã ghi ở R3-1.

## 3. Phát hiện hết lượt: so sánh phương án

### 3.1 Bảng

| Phương án | Đầu vào | Tiếng Việt | Độ chính xác công bố (tiếng Việt) | Chi phí CPU (số của nguồn) | Giấy phép | Ghi chú cho Lyra |
|---|---|---|---|---|---|---|
| **Chỉ VAD, chờ im lặng cố định** | Âm thanh | Không phụ thuộc ngôn ngữ | — | Silero: dưới 1 ms mỗi khúc 30+ ms trên một luồng CPU, máy không nêu (S10) | MIT (S10) | Là đường dự phòng của Lyra khi thiếu model (448 ms). Pipecat mặc định `stop_secs` 0,2 s khi có Smart Turn (S7); LiveKit `min_delay` 0,5 s, `max_delay` 3,0 s (S9) |
| **Smart Turn v3.2 CPU** (S1–S6) | Âm thanh, tối đa 8 s | Có, một trong 23 ngôn ngữ (S1) | S3, 1 004 mẫu: v3.0 79,58% (FPR 18,43%, FNR 1,99%); v3.1 CPU 77,99% (8,86%, 13,15%); **v3.2 CPU 79,38% (8,86%, 11,75%)**; v3.2 GPU 82,47% (9,56%, 7,97%). Tiếng Anh v3.2 CPU: 94,26% trên 7 820 mẫu; toàn bộ 92,63% trên 31 527 mẫu. S4 (bài ra mắt v3) ghi tiếng Việt 81,27% (FP 14,84%, FN 3,88%), khác số v3.0 của S3, và cỡ mẫu tiếng Anh khác (2 846 so với 7 820), nên hai bảng nhiều khả năng đo trên hai bản tập kiểm khác nhau | S4: 12,6 ms (AWS c7a.2xlarge), 15,2 ms (c8g.2xlarge), 17,7 ms (Modal, 6 nhân), 33,8 ms (t3.2xlarge), 59,8 ms (c8g.medium), 94,8 ms (t3.medium), gồm cả tiền xử lý. Số luồng không nêu | BSD-2-Clause | Đang dùng. Tiếng Việt là một trong các ngôn ngữ yếu nhất của mô hình (S4). Bản GPU (32 MB, fp32) có số tiếng Việt tốt hơn bản CPU trong S3; chạy được trên CPU hay không, nhanh thế nào: chưa kiểm |
| LiveKit turn detector: văn bản (`MultilingualModel`) và đa phương thức (`v1`, `v1-mini`) (S9) | Văn bản STT tạm; hoặc âm thanh (`v1-mini` chỉ âm thanh) | **Không**: cả hai danh sách 14 ngôn ngữ đều không có tiếng Việt | Không có số tiếng Việt | Văn bản: khoảng 50–160 ms mỗi lượt trên CPU, dưới 500 MB RAM, 396 MB đĩa; `v1-mini`: 310–340 MB RAM mỗi bản nạp (S9) | LiveKit Model License (chưa đọc văn bản) | Loại: không có tiếng Việt, giấy phép riêng |
| **Namo Turn Detector v1, bản tiếng Việt** (S11) | Văn bản STT | Có, mô hình riêng cho tiếng Việt | Tự công bố trên "1000+" câu tiếng Việt, nguồn tập kiểm không nêu: accuracy 82,37%, precision 78,24%, recall 89,37%, F1 83,44% | "<13 ms" với ONNX lượng tử hoá, máy không nêu; file khoảng 135 MB | Apache-2.0 | Cùng khoảng độ chính xác với Smart Turn tiếng Việt theo số tự công bố, nhưng hai tập kiểm khác nhau nên không xếp hạng được. Cần bản STT tạm ở mỗi lần hỏi (xem 3.2) |
| TEN Turn Detection (S12) | Văn bản | Không (Anh, Trung) | — | Mô hình nền Qwen2.5-7B | Apache-2.0 kèm hạn chế (theo README, chưa đọc) | Loại: quá lớn cho CPU dùng chung, không có tiếng Việt |
| Voice Activity Projection, VAP (S13) | Âm thanh hai kênh, dự đoán liên tục | Không có mô hình tiếng Việt; bài báo dùng Anh, Trung, Nhật | Không có số tiếng Việt | Chưa kiểm | Giấy phép mã/mô hình không nêu trong bài | Nghiên cứu, không dùng được ngay. Giá trị ở kết luận về cao độ (3.3) |

### 3.2 Nhận xét

1. **Smart Turn vẫn là lựa chọn hợp lý duy nhất có sẵn** trong nhóm đã đọc: chạy trên âm thanh nên không cần STT tạm, nhỏ (8 MB), giấy phép rõ, có tiếng Việt. Điểm yếu là số tiếng Việt: theo S3, khoảng 1/5 mẫu tiếng Việt bị phân loại sai ở ngưỡng mặc định của nguồn.
2. **Cách đọc FPR/FNR.** S3 không định nghĩa cột. Suy từ cặp precision/recall: lớp dương là "đã hết lượt", nên FPR là tỉ lệ câu **chưa xong** bị coi là xong (Lyra cắt lời người dùng), FNR là tỉ lệ câu **đã xong** bị coi là chưa xong (Lyra chờ thêm). Với Lyra hiện nay, FNR chỉ làm chậm tối đa tới mốc 448 ms (mục 2.2); còn FPR là lỗi người dùng cảm thấy rõ. Từ v3.0 lên v3.2 CPU, FPR tiếng Việt giảm (18,43% xuống 8,86%) còn FNR tăng (1,99% lên 11,75%).
3. **Ngưỡng 0,92 của Lyra là chưa có căn cứ đo.** Nó giảm FPR so với ngưỡng 0,5 của nguồn với cái giá FNR cao hơn, nhưng không ai đo đánh đổi đó trên tiếng Việt. S6 công bố tập kiểm (CC BY 4.0) có cột ngôn ngữ và nhãn `endpoint_bool`, đủ để quét ngưỡng trên đúng 1 004 mẫu tiếng Việt mà S3 dùng (R5-1).
4. **Bộ phát hiện theo văn bản tốn hơn ở Lyra so với ở nguồn.** Nó cần bản chép tạm mỗi lần hỏi. Ở Lyra, bản tạm của Parakeet là chạy lại trọn mô hình CTC 0,6B trên cửa sổ trượt (nghiên cứu ASR/TTS mục 2.1), trên cùng CPU với LLM. Chỉ đáng thử Namo như **tín hiệu phụ** cho các ca Smart Turn lưỡng lự, và chỉ sau khi có số đo của R5-1 và bộ đánh giá R5-4.
5. **Câu một âm tiết.** S1 ghi Smart Turn "not designed to run on very short audio segments". S5 ghi v3.2 phân loại sai các câu một từ như "yes", "okay" ít hơn 40% (số của họ, không tách theo ngôn ngữ). Trong S3, tập con `chirp3_3_short` (104 mẫu, không tách ngôn ngữ) đạt 78,85% ở v3.1 CPU và 91,35% ở v3.2 GPU; số v3.2 CPU của tập con này chưa đọc. Chưa có số nào cho câu một âm tiết tiếng Việt.

### 3.3 Điều riêng của tiếng Việt

- **Cao độ mang thanh điệu.** S13 làm phẳng F0 của âm thanh đầu vào lúc kiểm thử: độ chính xác dự đoán chuyển/giữ lượt giảm khoảng 2 điểm phần trăm ở tiếng Trung (−2,02 với mô hình đơn ngữ, −2,30 với mô hình đa ngữ) và tiếng Nhật (−1,37 / −1,81), không đổi đáng kể ở tiếng Anh (+0,09 / +0,12). Bài cũng cho thấy mô hình đơn ngữ chuyển sang ngôn ngữ khác kém, còn mô hình huấn luyện chung ba ngôn ngữ thì ngang mô hình đơn ngữ. Tiếng Việt không có trong bài; **suy luận, chưa kiểm**: một ngôn ngữ có thanh điệu cũng dùng cao độ khác tiếng Anh, nên luật thủ công kiểu "giọng đi xuống ở cuối là hết lượt" không chuyển sang được (thanh huyền, nặng, sắc đều mang đường cao độ riêng của từ), và mô hình học từ dữ liệu có tiếng Việt là hướng đúng hơn luật.
- **Tiếng đệm và lệnh đều rất ngắn.** Lệnh ngắt ("dừng", "thôi", "khoan") và tiếng đệm ("ừ", "ờ", "vâng", "dạ") đều có thể chỉ một âm tiết. Một ngưỡng thời lượng như N24 không phân biệt được hai nhóm này; chỉ nội dung (STT hoặc mô hình âm thanh được huấn luyện cho việc đó) phân biệt được. Pipecat đếm từ theo khoảng trắng (S8; tài liệu R1 mục 3.2); với tiếng Việt đó là đếm âm tiết, nên `min_words` lớn hơn 1 sẽ chặn đúng các lệnh ngắn nhất.
- **Ngập ngừng giữa câu.** Comment đầu `turn_taking.rs` liệt kê "ừm", "thì", "là" là tiếng ngập ngừng thường gặp. Không nguồn nào đã đọc đo độ dài khoảng lặng ngập ngừng của người nói tiếng Việt; khoảng 200–450 ms trong comment đó là mốc thiết kế, không phải số đo. Bộ đánh giá R5-4 có một nhóm riêng cho trường hợp này.

## 4. Ngắt lời: so sánh phương án

| Phương án | Cơ chế | Mặc định của nguồn | Phù hợp tiếng Việt | Chi phí CPU | Ghi chú cho Lyra |
|---|---|---|---|---|---|
| **Ngưỡng thời lượng tiếng nói** | Chỉ ngắt khi tiếng nói kéo dài đủ ngưỡng, chỉ lúc trợ lý đang nói | LiveKit `interruption.min_duration` 0,5 s (S9). Pipecat `start_secs` 0,2 s là ngưỡng mở tiếng nói của VAD, không riêng cho ngắt lời (S7) | Lọc được tiếng động ngắn; bỏ luôn lệnh một âm tiết | Không thêm | Đã có (N24, 300 ms). Chưa đo |
| Ngưỡng số từ | Cần STT tạm; đủ N từ mới ngắt, chỉ khi bot đang nói | Pipecat: tài liệu lấy ví dụ `min_words=3` (S8); LiveKit `min_words` 0 (S9) | Kém: đếm âm tiết, chặn lệnh ngắn | Một lần STT tạm mỗi lần kiểm | Không mượn (mục 6) |
| **STT trên đoạn ngắn + danh sách lệnh đóng** | Đoạn dưới ngưỡng thời lượng lúc đang nói: chạy STT một lần, khớp với danh sách lệnh dừng; tiếng đệm không ngắt | Không nguồn nào đã đọc làm đúng như vậy | Nhắm đúng cặp "dừng" / "ừ" | Một lần STT trên đoạn dưới khoảng 0,3 s, chỉ khi đang nói | Đề xuất R5-2 |
| Mô hình âm thanh phân biệt ngắt lời thật với tiếng đệm | LiveKit "adaptive": mô hình âm thanh, chặn tín hiệu VAD một lúc sau khi agent bắt đầu nói (S9) | Mặc định khi chạy trên LiveKit Cloud hoặc dev mode; tự host ngoài dev mode phải bật tay và bị tính phí khi vượt hạn mức tháng (S9) | Không rõ có tiếng Việt | Chưa kiểm | Loại: không chạy cục bộ độc lập, không có trọng số mở (mục 6) |
| VAD theo người nói chính (pVAD) | Chặn ngắt lời giả do tiếng ồn và người khác (S15) | Không có số trong phần đã đọc | Không phụ thuộc ngôn ngữ | Chưa kiểm | Không có mã hay trọng số công khai trong phần đã đọc; ghi lại làm hướng nghiên cứu |
| Phát tiếp sau ngắt lời giả | Tạm dừng phát, im lặng đủ lâu thì phát tiếp | LiveKit `false_interruption_timeout` 2,0 s, `resume_false_interruption` bật (S9) | Không phụ thuộc ngôn ngữ | Không đáng kể | Cần client tạm dừng được; giao thức hiện chỉ có `OP_FLUSH` (tài liệu R1 mục 3.2). Để sau |
| **Khử vọng (AEC)** | Trừ tiếng của chính trợ lý khỏi mic trước VAD | — | Không phụ thuộc ngôn ngữ | Đã chạy trong lõi | Đã có, mặc định bật trên Windows (mục 2.4). Chưa đo tỉ lệ tự ngắt khi tắt và khi bật |

Nhận xét:

1. **Ngưỡng 300 ms của Lyra thấp hơn 0,5 s của LiveKit**, nhưng cả hai đều trên độ dài một lệnh một âm tiết mà comment của Lyra ước lượng (khoảng 0,2 s, chưa đo). Hạ ngưỡng để bắt lệnh ngắn thì tiếng đệm và tiếng vọng cũng lọt qua; giữ ngưỡng thì lệnh ngắn bị bỏ. Cách thoát khỏi đánh đổi này mà không cần mô hình mới là R5-2: chỉ khi một đoạn **đã kết thúc** mà dưới ngưỡng, mới tốn một lần STT trên đoạn đó.
2. **Tiếng vọng đọc trúng lệnh.** Nếu AEC tắt hoặc chưa hội tụ, STT trên đoạn ngắn có thể chép ra đúng chữ Lyra đang nói, và câu trả lời của Lyra có thể chứa "thôi" hay "dừng". R5-2 phải so chữ chép được với mệnh đề đang phát (lõi đã biết mệnh đề nào đang gửi ra loa, xem tài liệu R1 mục 3.1) trước khi coi là lệnh.
3. **Đo theo cách của S14.** Full-Duplex-Bench v1 định nghĩa "takeover rate" là tỉ lệ lượt mà hệ thống giành lời (không tính tiếng đệm), và độ trễ phản hồi sau ngắt lời. Bản v1.5 thêm bốn tình huống chồng lời: người dùng ngắt lời, người dùng đệm, nói với người khác, tiếng nói nền, kèm độ trễ dừng. Dữ liệu của họ là tiếng Anh, và một phần (CANDOR) bị giới hạn phân phối, nên chỉ mượn **định nghĩa chỉ số** cho bộ đánh giá tiếng Việt (mục 7).

## 5. Prefill và suy đoán trên bản ASR tạm

Tài liệu R1 mục 3.4 đã so LiveKit (sinh trước LLM, mặc định bật, `preemptive_tts` tắt) với Pipecat (`SpeculationGate`, mặc định tắt) và chọn **chỉ prefill** cho Lyra; [nghiên cứu prefill trên CPU](./05-nghien-cuu-prefill-cpu-windows.md) (R2) giữ hướng đó. Tài liệu này chỉ thêm ba điểm:

- LiveKit giới hạn sinh trước: bỏ qua khi tiếng nói dài hơn 10 s, tối đa 3 lần mỗi lượt (S9; trang tuning ghi lý do "Long turns are more likely to mutate"). `prefill_ahead::decide` của Lyra không có trần số lần; nó chỉ bỏ bản tạm ngắn và bản không đổi. Trong code hiện tại bản tạm chỉ được lấy **một lần** mỗi đoạn im lặng (cờ `speculative_triggered` trong `liva-native-core/src/webrtc/session.rs#TurnAudioBuffer::ingest`), nên số lần prefill trước mỗi lượt bằng số lần người dùng ngừng đủ 128 ms; trần số lần chỉ đáng thêm nếu số đo N25 cho thấy nhiều lần huỷ.
- **Thứ tự mốc.** Bản tạm (128 ms) đến trước câu trả lời của Smart Turn (192 ms). Nếu R5-3 làm cho lượt có thể kéo dài khi mô hình nói "chưa xong", prefill trước sẽ bị huỷ và làm lại nhiều hơn ở đúng những câu ngập ngừng. Đây là lý do R5-3 phải ghi số lần huỷ prefill trước trong cùng phép đo.
- **Dấu thanh trong bản tạm.** Bản tạm và bản cuối có thể khác nhau chỉ ở dấu thanh (test `ghep_ban_tam_va_ban_cuoi` trong `prefill_ahead.rs` dùng đúng ví dụ "chơ"/"cho"). Engine dùng lại KV theo token, nên chỉ phần đuôi từ chỗ lệch bị prefill lại; không cần xử lý riêng cho tiếng Việt.

## 6. Ngưỡng mặc định đề xuất

"Giữ" nghĩa là chưa có căn cứ để đổi; con số nào đổi thì chỉ đổi sau phép đo ghi ở cột cuối. Không con số nào trong bảng là số đo trên Lyra.

| Tham số | Lyra hiện nay | Nguồn | Đề xuất | Căn cứ và điều kiện |
|---|---|---|---|---|
| Ngưỡng xác suất Silero | 0,5, một ngưỡng | Silero `threshold` 0,5, `neg_threshold` = max(threshold − 0,15; 0,01) cho đầu ra khỏi tiếng nói (S10, `get_speech_timestamps`); Pipecat `confidence` 0,7 kèm `min_volume` 0,6 (S7) | Giữ 0,5 cho bắt đầu; thử ngưỡng kết thúc 0,35 theo cách của Silero | Ngưỡng trễ làm khoảng im lặng ngắn giữa hai âm tiết ít bị tính là im lặng hơn (suy luận). Chỉ đổi nếu R5-6 cho thấy tỉ lệ cắt nhầm giảm mà độ trễ hết lượt p50 không tăng quá 32 ms (một khung) |
| Im lặng trước khi hỏi Smart Turn | 192 ms | Pipecat `stop_secs` 0,2 s khi dùng Smart Turn (S7) | Giữ | Khớp nguồn |
| Ngưỡng p để chốt lượt sớm | 0,92 | S1 và Pipecat: p > 0,5 là xong | Giữ tới khi có R5-1, rồi chọn theo bảng quét | Chọn giá trị nhỏ nhất mà FPR tiếng Việt trên tập S6 không vượt FPR tiếng Anh của nguồn ở 0,5 (3,75%, S3 v3.2 CPU); nếu không đạt ở ngưỡng nào thì giữ 0,92 và ghi lại |
| Chờ tối đa khi mô hình nói "chưa xong" (p < 0,5) | 448 ms (như mọi lượt) | Pipecat 3 s (`SmartTurnParams.stop_secs`, S7); LiveKit `max_delay` 3,0 s (S9) | Thêm nhánh kéo dài, trần 3,0 s theo hai nguồn, **tắt mặc định** | R5-3. Bật mặc định chỉ khi R5-4 cho thấy cắt nhầm giảm và p95 độ trễ hết lượt trên nhóm câu đã xong không tăng quá ngưỡng người điều phối đặt trước |
| Hết lượt do VAD khi không có mô hình hoặc mô hình lưỡng lự | 448 ms | LiveKit `min_delay` 0,5 s (S9) | Giữ | Cùng khoảng với nguồn |
| Âm thanh trước `SpeechStart` | 96 ms | Pipecat `pre_speech_ms` 500 (S7) | Thử 500 ms | Smart Turn nhận cả lượt (S1); phần đầu bị cắt có thể đổi đặc trưng (suy luận). Quét trong R5-6 |
| Ngưỡng ngắt lời khi đang nói | 300 ms (10 khung, 320 ms) | LiveKit 0,5 s (S9) | Giữ 300 ms, thêm R5-2 cho đoạn ngắn hơn | Hàng N24 còn mở phần đo |
| Phát tiếp sau ngắt lời giả | Không có | LiveKit 2,0 s (S9) | Không làm bây giờ | Cần client tạm dừng được |
| Trần số lần prefill trước mỗi lượt | Không có trần | LiveKit 3 lần, bỏ qua khi nói dài hơn 10 s (S9) | Giữ | Xem mục 5; chờ số đo N25 |

## 7. Bộ đánh giá nhỏ tiếng Việt

Mục tiêu: một bộ đủ nhỏ để chạy trên máy dev trong vài phút, đủ để chốt các ngưỡng ở mục 6, và chạy **ngoại tuyến** qua đúng mã của Lyra (`VadEngine`, `TurnAudioBuffer`, `SmartTurnClassifier`) chứ không qua micro thật, để hai lần chạy cho cùng kết quả.

### 7.1 Ba tập

| Tập | Nội dung | Nguồn và giấy phép | Dùng để đo |
|---|---|---|---|
| **A. Smart Turn công khai** | 1 004 mẫu tiếng Việt của tập kiểm v3.2 (cỡ mẫu theo bảng tiếng Việt của S3); cột `language`, `endpoint_bool`, `synthetic`, `dataset` (S6) | S6, CC BY 4.0. Tải lúc chạy, **không** đưa vào repo (toàn bộ tập 4,84 GB theo S6); ghi công nguồn trong báo cáo kết quả | Bản Rust của Lyra cho cùng kết quả như nguồn không; quét ngưỡng p (R5-1) |
| **B. Câu tự thu, một người nói một lượt** | Câu nói với Lyra, ghi âm ở máy dev, gán nhãn tay | Người thu là người trong nhóm, có đồng ý bằng văn bản; tệp WAV **ngoài repo**, repo chỉ giữ kịch bản câu và file nhãn | Cắt nhầm, độ trễ hết lượt, ảnh hưởng của R5-3 và R5-6 |
| **C. Ngắt lời trong lúc Lyra nói** | Phát một câu trả lời của Lyra qua loa, người thu nói chen vào; thu cả kênh mic và kênh tham chiếu loa | Như B | Bỏ sót lệnh dừng, ngắt nhầm do tiếng đệm và tiếng vọng, độ trễ dừng (R5-2), có AEC và không AEC |

### 7.2 Nhóm câu cho tập B và C

Mỗi nhóm cần ít nhất 20 đoạn cho mỗi người thu (con số đặt trước để có mẫu số chung, sửa được), ít nhất 3 người thu, có cả giọng Bắc và giọng Nam. Dưới 3 người thì ghi rõ là "thử sơ bộ".

| Nhóm | Ví dụ | Nhãn đúng |
|---|---|---|
| B1. Câu ngắn trọn ý | "mấy giờ rồi", "tắt đèn", "có", "không" | Hết lượt |
| B2. Câu có ngập ngừng giữa câu | "mở nhạc… ừm… nhạc trịnh", "cho tôi hỏi là… mai có mưa không" | Chưa hết ở chỗ ngập ngừng; hết ở cuối |
| B3. Dừng ở hư từ, chưa trọn ý | "nhắc tôi lúc…", "gửi cho…" rồi im 1 s | Chưa hết |
| B4. Câu kết bằng tiểu từ | "…được không", "…nhé", "…à", "…ạ" | Hết lượt |
| B5. Đọc dãy số có ngắt | số điện thoại đọc theo cụm | Chưa hết ở giữa các cụm |
| B6. Tiểu từ nói sau khoảng lặng | "…mai nhé." (im 0,6 s) "ạ" | Một lượt; tiếng sau không được huỷ lượt đã chốt (kiểm nghi vấn ở mục 2.3) |
| C1. Lệnh dừng một hai âm tiết | "dừng", "thôi", "khoan", "dừng lại", "stop" | Phải ngắt |
| C2. Tiếng đệm | "ừ", "ờ", "vâng", "dạ", "ok" | Không ngắt |
| C3. Câu chen dài | "không phải, ý tôi là…" | Phải ngắt |
| C4. Không người nói | chỉ có tiếng Lyra qua loa, có và không AEC | Không ngắt |

File nhãn mỗi đoạn ghi: tên tệp, nhóm, người thu (mã ẩn danh), vùng giọng, thời điểm kết thúc tiếng nói thật (gán tay, ms), nhãn đúng, và với tập C thì thời điểm bắt đầu chen lời.

### 7.3 Chỉ số

- **Cắt nhầm** (tập B, nhóm B2, B3, B5): tỉ lệ đoạn mà Lyra chốt lượt trước nhãn "hết". Tương ứng FPR của S3 và "takeover rate" phần xử lý ngập ngừng của S14.
- **Độ trễ hết lượt** (tập B, nhóm B1, B4): từ thời điểm kết thúc tiếng nói thật tới lúc Lyra chốt lượt; báo p50 và p95. Trong chạy ngoại tuyến, mốc chốt tính theo số khung đã đưa vào cộng thời gian suy luận đo thật của Smart Turn.
- **Bỏ sót lệnh dừng** (C1), **ngắt nhầm** (C2, C4), **độ trễ dừng** (C1, C3: từ lúc bắt đầu chen lời tới lúc Lyra gửi `OP_FLUSH`; lõi đã ghi log "Barge-in flush latency" với `speech_start_to_flush_us` ở `WebRTCActor::begin_speech`).
- **Mỗi số kèm**: commit, tên CPU, số nhân, số luồng ONNX Runtime, AEC bật hay tắt, giá trị mọi biến `LIVA_VAD_*` và `LIVA_TURN_*` đang đặt.

### 7.4 Công cụ chạy

Một binary đo mới trong `liva-native-core/src/bin/` (tên tạm `turn_eval`, theo khuôn của `wer_bench`): đọc file nhãn, đưa từng WAV qua `VadEngine::process_audio` và `TurnAudioBuffer::ingest` theo khúc 512 mẫu, gọi `SmartTurnClassifier::evaluate_turn` đúng ở các mốc như đường thật, rồi ghi kết quả JSON và bảng Markdown. Không mở micro, không cần LLM. Tập A chỉ cần `SmartTurnClassifier::predict` trên từng mẫu.

## 8. Không nên làm

- **Dùng bộ phát hiện lượt của LiveKit** (văn bản hay `v1-mini`). Không có tiếng Việt trong cả hai danh sách ngôn ngữ, giấy phép là LiveKit Model License chứ không phải giấy phép mã nguồn mở thông dụng, và mỗi bản nạp tốn 310–500 MB RAM theo S9.
- **Dùng chế độ ngắt lời "adaptive" của LiveKit.** Theo S9, chế độ này là mặc định trên LiveKit Cloud và dev mode, còn tự host ngoài dev mode thì bị tính phí khi vượt hạn mức. Lyra không mở cổng mạng và không phụ thuộc dịch vụ ngoài.
- **TEN Turn Detection.** Mô hình nền 7B trên CPU dùng chung với LLM là không chịu được; không có tiếng Việt (S12).
- **Thay Smart Turn bằng bộ phát hiện theo văn bản làm cổng chính.** Phải có STT tạm mỗi lần hỏi; ở Lyra, đó là một lần chạy lại Parakeet 0,6B (mục 3.2). Số của Namo là tự công bố, tập kiểm không nêu nguồn.
- **Đặt ngưỡng số từ lớn hơn 1 cho ngắt lời kiểu Pipecat.** Đếm theo khoảng trắng ở tiếng Việt là đếm âm tiết; lệnh dừng phổ biến nhất chỉ có một âm tiết.
- **Hạ `LIVA_VAD_BARGE_IN_MIN_MS` về 0 hay về cỡ một âm tiết để bắt lệnh "dừng".** Tiếng đệm và tiếng vọng lọt qua cùng lúc. Dùng R5-2.
- **Luật thủ công theo cao độ cuối câu** (giọng đi xuống là hết lượt) chép từ kinh nghiệm tiếng Anh. Tiếng Việt dùng cao độ cho thanh điệu; S13 cho thấy ở ngôn ngữ có thanh điệu (tiếng Trung), mô hình dựa vào cao độ khác hẳn tiếng Anh. Suy luận, chưa kiểm cho tiếng Việt.
- **Lấy số độ chính xác của S3, S4, S11 làm số của Lyra.** Lyra chạy bản Rust tự viết của bước trích đặc trưng; chỉ R5-1 cho biết bản đó có khớp nguồn không.
- **Đưa tệp ghi âm giọng người thật vào repo**, kể cả của người trong nhóm. Giọng nói là dữ liệu sinh trắc; repo chỉ giữ kịch bản và nhãn.
- **Bật R5-3 mặc định trước khi đo.** Theo S3, khoảng 11,75% câu tiếng Việt đã xong bị mô hình (bản CPU) coi là chưa xong; với nhánh kéo dài, những câu đó sẽ chờ tới trần thay vì 448 ms.

## 9. Bảng đề xuất

Mọi điều kiện nghiệm thu chỉ nói về hành vi của Lyra. "Đo" nghĩa là chạy ở build release và ghi cấu hình như mục 7.3.

| Đề xuất | Căn cứ | Nghiệm thu kiểm chứng được | Rủi ro |
|---|---|---|---|
| **R5-1** Đo Smart Turn bản Rust của Lyra trên 1 004 mẫu tiếng Việt của tập kiểm v3.2 | Mục 3.1, 3.2 (S3, S6); mục 2.2 | (1) Chạy `SmartTurnClassifier::predict` trên mọi mẫu `language = vie` của S6; báo accuracy, FPR, FNR ở ngưỡng 0,5 cạnh số của S3 v3.2 CPU (79,38%; 8,86%; 11,75%). Chênh accuracy quá 1 điểm phần trăm thì coi là nghi vấn lệch bước trích đặc trưng, mở việc riêng để tìm, không chỉnh ngưỡng bù. (2) Bảng FPR/FNR theo ngưỡng 0,50 tới 0,95 bước 0,05, tách `synthetic` đúng/sai. (3) Thời gian `predict` p50/p95 trên máy đo, một luồng như code. (4) Kết quả ghi vào tài liệu thoại, kèm ghi công S6. Dữ liệu không vào repo | Nghĩa của `endpoint_bool` là suy từ tên cột (S6 không định nghĩa); kiểm bằng cách so tỉ lệ đúng ở ngưỡng 0,5 với S3 trước khi dùng bảng quét |
| **R5-2** Lệnh dừng ngắn trong lúc Lyra đang nói | Mục 2.3, 3.3, 4 | (1) Test actor với STT giả: đang `TtsSpeaking`, một đoạn dưới ngưỡng N24 mà STT trả "dừng" thì lượt bị huỷ (`session_id` đổi); trả "ừ" hoặc chuỗi rỗng thì TTS chạy tiếp; trả đúng chữ của mệnh đề đang phát thì không huỷ. (2) Danh sách lệnh và tiếng đệm là hằng có tên trong code, có test khoá nội dung. (3) STT chỉ chạy cho đoạn **đã kết thúc** dưới ngưỡng lúc `TtsSpeaking`, không chạy lúc rảnh (test đếm số lần gọi STT giả). (4) Trên tập C của R5-4: báo tỉ lệ bỏ sót C1, ngắt nhầm C2/C4 và độ trễ dừng p50/p95 trước và sau, có AEC và không AEC | STT trên đoạn rất ngắn có thể sai hoặc bị bộ lọc chống ảo giác của Parakeet loại; độ trễ dừng của lệnh ngắn bằng thời gian chờ hết đoạn cộng một lần STT; tranh CPU với TTS đang tổng hợp |
| **R5-3** Kéo dài lượt khi Smart Turn nói "chưa xong" | Mục 2.2, 6 (S7, S9) | (1) Test VAD/điều phối: lần hỏi gần nhất trả `Incomplete` thì `SpeechEnd` không phát ở khung 14 mà ở trần cấu hình; `HesitationWait` và không có mô hình thì vẫn khung 14; người dùng nói tiếp thì trạng thái kéo dài bị xoá. (2) Biến môi trường mới, tắt mặc định, trần mặc định 3,0 s. (3) Trên tập B của R5-4: tỉ lệ cắt nhầm nhóm B2/B3/B5 và p95 độ trễ hết lượt nhóm B1/B4, bật so với tắt; ghi số lần huỷ prefill trước nếu N25 bật | Câu đã xong mà mô hình coi là chưa xong (FNR theo S3) sẽ chờ tới trần; trên tiếng Việt, tỉ lệ đó của nguồn không nhỏ |
| **R5-4** Bộ đánh giá lượt nói tiếng Việt và công cụ `turn_eval` | Mục 7 (S6, S14) | (1) Binary đo trong `liva-native-core/src/bin/` chạy tập A và B ngoại tuyến; hai lần chạy liên tiếp trên cùng dữ liệu cho cùng JSON (trừ trường thời gian suy luận). (2) Lược đồ file nhãn và kịch bản câu nằm trong repo; tệp WAV nằm ngoài, đường dẫn lấy từ biến môi trường. (3) Tập B đủ số đoạn mỗi nhóm như mục 7.2, hoặc báo cáo ghi "thử sơ bộ". (4) Báo cáo đầu tiên có đủ chỉ số mục 7.3 cho cấu hình mặc định hiện nay | Tập tự thu nhỏ cho số nhiễu; giọng và mic của nhóm không đại diện người dùng; tập C khó lặp lại vì phụ thuộc loa và phòng |
| **R5-5** Sửa mã mồ côi và ghi chú lệch về lượt nói | Mục 2.2, 2.4 | (1) `ActiveTurnGate` hoặc được nối vào đường chạy thật, hoặc bị gỡ cùng biến `LIVA_TURN_SPECULATIVE_MS`; grep không còn biến không có tác dụng. (2) Log và payload bản tạm ghi số ms tính từ số khung thật, không ghi 140 cố định. (3) Trường `note` nhóm `turn-shadow` trong `data/models-manifest.json`, khối Smart Turn và AEC trong `.env.example`, và comment AEC trong `WebRTCActor::spawn_tts_receiver` khớp mặc định của `VoiceRuntimeConfig::from_env` | Không đáng kể. Chạm file ngoài phạm vi R5 nên cần một việc riêng; đổi `.env.example` sang bật AEC và Smart Turn là đổi hành vi cho người chép file đó, cần người điều phối quyết |
| **R5-6** Quét tham số VAD trên tập B | Mục 6 (S7, S10) | Chỉ làm sau R5-4. (1) Ba biến thể, mỗi lần đổi một: ngưỡng kết thúc 0,35 (ngưỡng trễ kiểu Silero), âm thanh trước `SpeechStart` 500 ms, ngưỡng p chốt sớm chọn từ R5-1. (2) Mỗi biến thể báo cắt nhầm và độ trễ hết lượt p50/p95 cạnh cấu hình hiện tại. (3) Chỉ đổi mặc định khi đạt điều kiện ở cột "Căn cứ và điều kiện" của mục 6 | Tối ưu theo tập nhỏ dễ khớp quá với vài người thu; giữ lại một phần tập B không dùng để chọn tham số |

**Ngoài bảng.** Ba điểm là hiện trạng, không phải đề xuất, nên thuộc mục "Hạn chế đã biết" của [mô hình actor](../01-kien-truc/02-nguyen-ly-cognitive-actor.md) hoặc [liva-native-core](../02-thanh-phan/01-liva-native-core.md): (a) Smart Turn chỉ rút ngắn được lượt, nhánh `Incomplete` không kéo dài (mục 2.2); (b) `ActiveTurnGate` là code mồ côi và `LIVA_TURN_SPECULATIVE_MS` không có tác dụng (mục 2.2); (c) lệnh ngắt một âm tiết bị bỏ khi Lyra đang nói (mục 2.3). Tài liệu [đối chiếu harness](./03-doi-chieu-harness-ben-ngoai.md) mục 3.2 ghi "AEC là tuỳ chọn, tắt mặc định", nay lệch với `DEFAULT_AEC_ENABLED` trên Windows. Việc R5 không được sửa các file đó: **người điều phối cần giao một việc riêng**.

## 10. Điều chưa kiểm

1. Mọi con số và tên trường của nguồn ngoài lấy từ bản tóm lược của công cụ đọc web. Trước khi dùng một con số làm căn cứ quyết định, nên mở lại trang gốc.
2. Định nghĩa FPR/FNR của S3 và nghĩa của `endpoint_bool` trong S6: suy luận, nguồn không ghi.
3. Vì sao số tiếng Việt của S4 (81,27%) khác bảng v3.0 của S3 (79,58%): chưa kiểm; giả thuyết là hai bản tập kiểm khác nhau (cỡ mẫu tiếng Anh khác).
4. Số luồng CPU trong các phép đo độ trễ của S4; độ trễ của bản Smart Turn GPU (fp32) khi chạy trên CPU.
5. Văn bản LiveKit Model License; giấy phép đầy đủ của TEN (S12) và của kho Full-Duplex-Bench (S14); file LICENSE của Silero (S10, thanh bên và huy hiệu ghi khác nhau).
6. Thân hàm của Pipecat quyết định **khi nào** gọi lại Smart Turn (S7 không cho thấy); mặc định của `MinWordsUserTurnStartStrategy` (chỉ biết qua kết quả tìm kiếm).
7. Mô hình đằng sau chế độ "adaptive" của LiveKit và việc nó có tiếng Việt hay không.
8. Hai bài ngôn ngữ học về ngữ điệu, tiểu từ cuối câu và lượt nói tiếng Việt (mục 1, "Không đọc được").
9. Trên Lyra: thời gian suy luận thật của Smart Turn, tỉ lệ tự ngắt do tiếng vọng khi AEC tắt và khi bật, và nghi vấn tiểu từ sau khoảng lặng huỷ lượt đã chốt (mục 2.3): chưa đo, chưa dựng test.

## 11. Kết quả đo N34 (`R5-1`): Smart Turn v3.2 CPU trên tiếng Việt

Đo ngày `2026-12-02` trên WIN1 (`Intel(R) Core(TM) i5-14600KF`, 20 luồng, Windows 11 Pro `10.0.26300` x64, `CPU_AVG` nền `8,77%`, Free RAM `33,39 GB`) bằng binary release mới `liva-native-core/src/bin/smart_turn_eval.rs` gọi trực tiếp `liva-native-core/src/webrtc/turn_shadow.rs#SmartTurnClassifier::predict` (1 luồng ONNX Runtime CPU như production, build từ `origin/main` `21b0e6f4`).

- **Ghi công & provenance dữ liệu (`QD-DATA`, giữ ngoài repo):** [`pipecat-ai/smart-turn-data-v3.2-test`](https://huggingface.co/datasets/pipecat-ai/smart-turn-data-v3.2-test) (giấy phép **CC BY 4.0**, revision ghim `dfc179241fee65b0efe81ca37786f41ce26f38ec`, tổng `1 004` mẫu `language = vie`: `499` `endpoint_bool = true`, `505` `endpoint_bool = false`; toàn bộ `1 004` mẫu đều `synthetic = true`, `0` mẫu `synthetic = false`, tất cả 16 kHz mono).
- **Mô hình:** `models/smart_turn_v3.2_cpu.onnx` (`8 679 182 B`, SHA-256 `2bb026316b14a660486a75b1733cd3fbab8c2fd0314dc9af7be49f8cca967e4f`, BSD-2-Clause).
- **Đối chiếu ngưỡng `0,50` với nguồn S3 (v3.2 CPU, 1 004 mẫu):**
  - **Accuracy:** **`79,68%`** (`TP = 381`, `TN = 419`, `FP = 86`, `FN = 118`) so với nguồn **`79,38%`** — chênh **`+0,30` điểm phần trăm** (`≤ 1,0` pp → **khớp nguồn**, không có nghi vấn lệch bước trích log-mel Rust).
  - **Kiểu bảng nguồn (`FP/N`, `FN/N`):** `FP/N = 8,57%` (nguồn `8,86%`, chênh `−0,29` pp), `FN/N = 11,75%` (nguồn `11,75%`, khớp tuyệt đối `0,00` pp).
  - **Tỉ lệ có điều kiện chuẩn:** `FPR = FP/(FP+TN) = 17,03%`, `FNR = FN/(FN+TP) = 23,65%`, `Precision = 0,816`, `Recall = 0,764`, `F1 = 0,789`.
- **Thời gian `SmartTurnClassifier::predict` (1 luồng CPU, gồm dựng log-mel 80×800 và suy luận ONNX, `n = 1 004`):** `min = 33,75 ms`, **`p50 = 37,60 ms`**, **`p95 = 108,40 ms`**, `max = 131,81 ms`, `mean = 49,78 ms`. *(Số thực đo này thay cho con số chưa kiểm "≈ 11,2 ms" trong comment đầu `turn_taking.rs`.)*

### Bảng quét ngưỡng `0,50` tới `0,95` (`language = vie`, `N = 1 004`)

Tách theo cột `synthetic`: nhóm `synthetic = true` gồm toàn bộ `1 004` mẫu (bảng dưới); nhóm `synthetic = false` có **`0` mẫu** trong tập kiểm công khai `pipecat-ai/smart-turn-data-v3.2-test`.

| Ngưỡng `p` | N | TP | TN | FP | FN | Accuracy (%) | FPR chuẩn `FP/(FP+TN)` (%) | FNR chuẩn `FN/(FN+TP)` (%) | `FP/N` kiểu nguồn (%) | `FN/N` kiểu nguồn (%) | Precision | Recall | F1 |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 0,50 | 1004 | 381 | 419 | 86 | 118 | 79,68 | 17,03 | 23,65 | 8,57 | 11,75 | 0,816 | 0,764 | 0,789 |
| 0,55 | 1004 | 372 | 423 | 82 | 127 | 79,18 | 16,24 | 25,45 | 8,17 | 12,65 | 0,819 | 0,745 | 0,781 |
| 0,60 | 1004 | 359 | 429 | 76 | 140 | 78,49 | 15,05 | 28,06 | 7,57 | 13,94 | 0,825 | 0,719 | 0,769 |
| 0,65 | 1004 | 339 | 437 | 68 | 160 | 77,29 | 13,47 | 32,06 | 6,77 | 15,94 | 0,833 | 0,679 | 0,748 |
| 0,70 | 1004 | 321 | 445 | 60 | 178 | 76,29 | 11,88 | 35,67 | 5,98 | 17,73 | 0,843 | 0,643 | 0,730 |
| 0,75 | 1004 | 296 | 455 | 50 | 203 | 74,80 | 9,90 | 40,68 | 4,98 | 20,22 | 0,855 | 0,593 | 0,701 |
| 0,80 | 1004 | 266 | 464 | 41 | 233 | 72,71 | 8,12 | 46,69 | 4,08 | 23,21 | 0,866 | 0,533 | 0,660 |
| 0,85 | 1004 | 231 | 477 | 28 | 268 | 70,52 | 5,54 | 53,71 | 2,79 | 26,69 | 0,892 | 0,463 | 0,609 |
| 0,90 | 1004 | 167 | 487 | 18 | 332 | 65,14 | 3,56 | 66,53 | 1,79 | 33,07 | 0,903 | 0,335 | 0,488 |
| 0,95 | 1004 | 73 | 499 | 6 | 426 | 56,97 | 1,19 | 85,37 | 0,60 | 42,43 | 0,924 | 0,146 | 0,253 |

**Hệ quả cho cấu hình hiện tại:** Ngưỡng `ImmediateCutoff` `0,92` của Lyra nằm giữa `0,90` (`FPR 3,56%`, `Recall 33,5%`) và `0,95` (`FPR 1,19%`, `Recall 14,6%`), giữ cắt nhầm rất thấp và rơi an toàn về timeout VAD 448 ms cho phần còn lại. Vì `100%` mẫu `vie` trong S6 là `synthetic = true`, cần giữ nguyên ngưỡng cho tới khi đo thêm giọng người thật ở `R5-4`.

## Liên quan

- [Lộ trình và việc còn mở](./01-lo-trinh.md): hàng N24 (ngưỡng ngắt lời) và N25 (prefill trước)
- [Đối chiếu harness bên ngoài](./03-doi-chieu-harness-ben-ngoai.md): mục 3, Pipecat và LiveKit; đề xuất R1-2, R1-3
- [Nghiên cứu prefill trên CPU Windows](./05-nghien-cuu-prefill-cpu-windows.md): ngân sách prefill, N25
- [Nghiên cứu ASR và TTS tiếng Việt](./06-nghien-cuu-asr-tts-tieng-viet.md): R3-1, bản tạm của Parakeet
- [Mô hình actor](../01-kien-truc/02-nguyen-ly-cognitive-actor.md): mục 4, cổng lượt nói và prefill trước
- [Crate liva-native-core](../02-thanh-phan/01-liva-native-core.md): mục 6, đường ống thoại
- [Mô hình AI và tài nguyên](../03-phat-trien-van-hanh/02-mo-hinh-ai-va-tai-nguyen.md): nhóm `turn-shadow`
