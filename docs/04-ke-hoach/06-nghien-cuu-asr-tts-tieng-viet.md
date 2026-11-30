---
title: "Nghiên cứu ASR và TTS tiếng Việt chạy cục bộ trên CPU"
updated: 2026-11-30
commit: 6c7357cf
status: living
covers:
  - data/models-manifest.json
  - liva-native-core/src/stt/mod.rs
  - liva-native-core/src/stt/parakeet.rs
  - liva-native-core/src/webrtc/pipeline.rs
  - liva-native-core/src/webrtc/voice_coordinator.rs
  - liva-native-core/src/webrtc/session.rs
  - liva-native-core/src/webrtc/vad.rs
  - liva-native-core/src/tts/mod.rs
  - liva-native-core/src/tts/piper.rs
  - liva-native-core/src/tts/vieneu/mod.rs
  - liva-native-core/src/bin/wer_bench.rs
  - liva-native-core/src/bin/vieneu_probe.rs
---

# Nghiên cứu ASR và TTS tiếng Việt chạy cục bộ trên CPU

Tài liệu này so sánh các mô hình nhận dạng tiếng nói (ASR) và tổng hợp tiếng nói (TTS) tiếng Việt chạy ngoại tuyến được trên PC Windows phổ thông, ưu tiên CPU. Mục tiêu là trả lời hai câu: **mặc định tốt nhất cho CPU** là gì, và **tầng chất lượng** (bật thêm khi máy đủ mạnh) là gì. Đề xuất mới mang tên tạm `R3-1`…`R3-7` và **chưa** được thêm vào [lộ trình](./01-lo-trinh.md).

Bối cảnh khi đọc: Lyra chạy STT, LLM (llama.cpp qua crate `llama-cpp-2` 0.1.156, `n_ctx` mặc định 4096) và TTS trên **cùng một CPU**, nên một mô hình "nhanh trên máy của nguồn" vẫn có thể làm chậm lượt nói khi LLM đang dùng nhân. Lõi đã có sẵn ONNX Runtime (crate `ort`) cho STT, TTS, VAD và embedding; thêm một runtime suy luận thứ hai là một chi phí riêng, được tính trong từng đánh giá.

**Cách đọc nguồn và giới hạn.** Mọi nguồn ngoài được đọc ngày 30/11/2026 qua công cụ đọc web của phiên làm việc (WebFetch, WebSearch). Công cụ này trả **bản tóm lược do model sinh**, không trả nguyên văn; tên trường và con số dưới đây lấy từ bản tóm lược và chưa so từng dòng với trang gốc. Kho mã và model card đọc ở nhánh mặc định tại ngày đọc, không ghim commit. **Mọi con số của nguồn ngoài là số của họ** (bộ dữ liệu, chuẩn hoá văn bản và máy của họ), không phải số đo trên Lyra, và WER giữa hai nguồn khác chuẩn hoá thì không so trực tiếp được. Chưa nghe thử bất kỳ mẫu âm thanh nào. Phần "Lyra" đối chiếu với code ở `6c7357cf` bằng grep và đọc trực tiếp; chỗ nào chỉ suy từ code mà chưa chạy thì ghi rõ. Không có giấy phép nào được đọc ở mức văn bản pháp lý đầy đủ, trừ trường hợp ghi "đã đọc file LICENSE"; đây không phải ý kiến pháp lý.

## 1. Nguồn

| # | Nguồn | URL đã đọc | Giấy phép (theo trang) | Loại | Ngày đọc |
|---|---|---|---|---|---|
| A1 | NVIDIA Parakeet-CTC 0.6B Vietnamese | https://huggingface.co/nvidia/parakeet-ctc-0.6b-Vietnamese (thẻ và `README.md`) | NVIDIA Open Model License; trang ghi "ready for commercial/non-commercial use" | Model card | 30/11/2026 |
| A2 | Bản ONNX của A1 do OpenVoiceOS chuyển | https://huggingface.co/OpenVoiceOS/nvidia-parakeet-ctc-0.6b-vietnamese-onnx (thẻ và cây file `main`) | Trường license ghi "other", không có điều khoản riêng | Model card | 30/11/2026 |
| A3 | NVIDIA Nemotron 3.5 ASR streaming 0.6B | https://huggingface.co/nvidia/nemotron-3.5-asr-streaming-0.6b | OpenMDW-1.1; trang ghi "ready for commercial use" | Model card | 30/11/2026 |
| A4 | Bản ONNX INT4 của A3 | https://huggingface.co/onnx-community/nemotron-3.5-asr-streaming-0.6b-onnx-int4 | Trang ghi MIT (khác giấy phép của A3, chưa giải thích) | Model card | 30/11/2026 |
| A5 | NVIDIA Parakeet-TDT 0.6B v3 | https://huggingface.co/nvidia/parakeet-tdt-0.6b-v3 | CC BY 4.0 | Model card | 30/11/2026 |
| A6 | PhoWhisper (VinAI) | https://github.com/VinAIResearch/PhoWhisper, https://huggingface.co/vinai/PhoWhisper-large, bài báo https://arxiv.org/abs/2406.02555 (bản HTML https://ar5iv.labs.arxiv.org/html/2406.02555) | BSD-3-Clause | Kho mã, model card, bài báo | 30/11/2026 |
| A7 | OpenAI Whisper large-v3-turbo | https://huggingface.co/openai/whisper-large-v3-turbo | MIT | Model card | 30/11/2026 |
| A8 | Bài báo Dolphin (bảng WER Whisper large-v3 theo ngôn ngữ) | https://arxiv.org/html/2503.20212 | Giấy phép bài báo của arXiv; giấy phép model Dolphin không nêu trong bài | Bài báo | 30/11/2026 |
| A9 | whisper.cpp | https://github.com/ggml-org/whisper.cpp | MIT | Kho mã (README) | 30/11/2026 |
| A10 | sherpa-onnx | https://github.com/k2-fsa/sherpa-onnx; danh sách model https://k2-fsa.github.io/sherpa/onnx/pretrained_models/offline-transducer/zipformer-transducer-models.html và https://k2-fsa.github.io/sherpa/onnx/pretrained_models/online-transducer/zipformer-transducer-models.html | Apache-2.0 (mã); trang danh sách model không ghi giấy phép model | Kho mã, tài liệu | 30/11/2026 |
| A11 | Zipformer-30M-RNNT-6000h (hynt) | https://huggingface.co/hynt/Zipformer-30M-RNNT-6000h | CC-BY-NC-ND-4.0 | Model card | 30/11/2026 |
| A12 | Nguồn của `sherpa-onnx-zipformer-vi-2025-04-20` | https://huggingface.co/zzasdf/viet_iter3_pseudo_label | Thẻ ghi apache-2.0; README trống | Model card | 30/11/2026 |
| A13 | ChunkFormer-CTC-large-vie | https://huggingface.co/khanhld/chunkformer-ctc-large-vie | CC BY-NC 4.0 | Model card | 30/11/2026 |
| T1 | Piper, giọng `vi_VN-vais1000-medium` | https://huggingface.co/rhasspy/piper-voices/blob/main/vi/vi_VN/vais1000/medium/MODEL_CARD | Dữ liệu VAIS-1000: CC BY 4.0; kho `piper-voices`: MIT | Model card | 30/11/2026 |
| T2 | Piper (mã hiện hành) và chính sách giấy phép giọng | https://github.com/OHF-Voice/piper1-gpl, https://github.com/OHF-Voice/piper1-gpl/blob/main/docs/LICENSING.md | Mã: GPL-3.0-or-later; dự án không cấp giấy phép cho giọng | Kho mã, tài liệu | 30/11/2026 |
| T3 | MMS-TTS tiếng Việt (Meta) | https://huggingface.co/facebook/mms-tts-vie | CC-BY-NC 4.0 | Model card | 30/11/2026 |
| T4 | VieNeu-TTS v3 Turbo | https://huggingface.co/pnnbao-ump/VieNeu-TTS-v3-Turbo (thẻ và cây `onnx_update`), https://raw.githubusercontent.com/pnnbao97/VieNeu-TTS/main/README.md | Model: Apache-2.0 (thẻ HF, phủ cả bản ONNX và giọng preset); mã: Apache-2.0 (README) | Model card, README | 30/11/2026 |
| T5 | MOSS-Audio-Tokenizer-Nano-ONNX (codec của VieNeu) | https://huggingface.co/OpenMOSS-Team/MOSS-Audio-Tokenizer-Nano-ONNX | Apache-2.0 | Model card | 30/11/2026 |
| T6 | sea-g2p (G2P của VieNeu) | https://github.com/pnnbao97/sea-g2p | Kho: Apache-2.0; file `sea_g2p.bin` không ghi giấy phép riêng | Kho mã | 30/11/2026 |
| T7 | F5-TTS và các bản tinh chỉnh tiếng Việt | https://huggingface.co/SWivid/F5-TTS, https://github.com/nguyenthienhy/F5-TTS-Vietnamese; giấy phép các bản `hynt/F5-TTS-Vietnamese-100h`, `hynt/F5-TTS-Vietnamese-ViVoice` lấy từ kết quả WebSearch | Model gốc: CC-BY-NC-4.0; mã F5-TTS-Vietnamese: MIT; bản 100h: CC-BY-NC-SA-4.0 | Model card, kho mã, kết quả tìm kiếm | 30/11/2026 |
| T8 | XTTS-v2 (Coqui) và viXTTS | https://huggingface.co/coqui/XTTS-v2, https://huggingface.co/coqui/XTTS-v2/blob/main/LICENSE.txt, https://huggingface.co/capleaf/viXTTS | Coqui Public Model License: "allows only non-commercial use" (đã đọc file LICENSE.txt) | Model card, giấy phép | 30/11/2026 |
| T9 | Kokoro-82M | https://huggingface.co/hexgrad/Kokoro-82M, https://huggingface.co/hexgrad/Kokoro-82M/blob/main/VOICES.md | Apache-2.0 | Model card | 30/11/2026 |

Không đọc được: bản PDF của PhoWhisper trên OpenReview (trang chặn bằng bước xác minh trình duyệt; đã dùng bản arXiv thay thế); trang https://coqui.ai/cpml (404; đã dùng `LICENSE.txt` trong kho XTTS-v2 thay thế); thẻ `SWivid/F5TTS_v1_Base` (401).

## 2. Hiện trạng của Lyra

### 2.1 ASR

- **Hai engine.** Nemotron (RNN-T streaming đa ngôn ngữ, khoá nhóm `stt` trong `data/models-manifest.json`, bắt buộc) và Parakeet-CTC tiếng Việt (khoá nhóm `stt-vi-hq` cùng file, profile `full`, không bắt buộc). Parakeet là engine tiếng Việt mặc định: `liva-native-core/src/stt/mod.rs#prefers_parakeet_vi` trả `true` khi `LIVA_STT_VI_ENGINE` trống; nạp lười ở `liva-native-core/src/stt/mod.rs#SttManager::ensure_parakeet_loaded`, nạp hỏng thì lùi về Nemotron và ghi lý do. Đường từ đánh thức luôn dùng Nemotron (`liva-native-core/src/stt/mod.rs#SttManager::transcribe_for_wake`).
- **Kích thước trên đĩa** (cộng trường `bytes` trong manifest): Nemotron INT4 7 file 791 032 761 byte (khoảng 0,79 GB); Parakeet FP32 3 file 2 476 923 114 byte (khoảng 2,48 GB), trong đó `model.onnx_data` 2 475 958 276 byte. Comment ở `liva-native-core/src/stt/mod.rs#SttManager::check_idle_unload` ghi Parakeet chiếm khoảng 2,4 GB RAM và được dỡ khi rảnh.
- **Parakeet chạy thế nào.** `liva-native-core/src/stt/parakeet.rs#ParakeetVi::load` mở một phiên ONNX Runtime với số luồng `LIVA_PARAKEET_THREADS` (mặc định 4). `liva-native-core/src/stt/parakeet.rs#ParakeetVi::feed_chunk` mô phỏng streaming: mỗi lần gọi với `is_last = false` chạy **trọn** mô hình CTC trên cửa sổ cuối tối đa `STREAMING_WINDOW_MAX_SAMPLES` = 21 760 mẫu (1,36 s ở 16 kHz, tính từ hằng số); lần gọi cuối chạy trên toàn bộ bộ đệm rồi qua bộ lọc chống ảo giác.
- **Đường thoại mặc định.** Lúc VAD báo hết nói, `liva-native-core/src/webrtc/pipeline.rs#WebRTCActor::handle_vad_end` gọi `feed_audio(&audio_data, true)`. Trong lúc người dùng đang nói, `liva-native-core/src/webrtc/pipeline.rs#WebRTCActor::feed_stt_chunk` gọi `feed_chunk(&chunk, false)` cho từng khúc mic và **bỏ kết quả** (`let _ = …`). Suy từ code, chưa đo: với Parakeet, mỗi khúc mic (khi giành được khoá bằng `try_lock`) tốn một lần chạy mô hình 0,6B mà không dùng tới kết quả, trên cùng CPU với LLM.
- **Nghi vấn về bộ đệm, suy từ code, chưa dựng test.** `liva-native-core/src/webrtc/vad.rs#VadConfig::from_env` bật thăm dò sớm mặc định (`LIVA_SPECULATIVE_PREFILL_ENABLED`, mốc `LIVA_VAD_SPECULATIVE_FRAMES` = 4 khung). Khi đó `liva-native-core/src/webrtc/voice_coordinator.rs#VoiceCoordinator::ingest_mic_chunk` gọi `feed_audio(&audio, false)` với **toàn bộ** câu tới lúc đó. Trong `liva-native-core/src/stt/mod.rs#SttManager::feed_audio_inner`, lời gọi với `is_last = false` đặt `is_streaming = true`; lời gọi cuối chỉ `reset_stream()` khi `is_streaming` là `false`, rồi chuyển âm thanh vào `ParakeetVi::feed_chunk`, hàm này **nối thêm** vào bộ đệm. Nếu không có `reset_stream()` nào chen giữa (đã thấy reset ở `WebRTCActor::reset_turn_dsp` và khi bắt đầu nói, chưa lần hết các đường gửi `ResetDsp`), bộ đệm lúc kết thúc chứa các khúc mic, bản thăm dò và toàn bộ câu nối tiếp nhau, tức bản chép cuối có thể lặp nội dung hoặc bị bộ lọc chống ảo giác loại. Bộ đệm có trần `liva-native-core/src/stt/parakeet.rs#STREAMING_BUFFER_MAX_SAMPLES` = 320 000 mẫu (20 s ở 16 kHz); vượt trần thì `ParakeetVi::feed_chunk` cắt bỏ phần **đầu** bộ đệm. Vì vậy hệ quả khác nhau theo độ dài: tổng âm thanh dồn lại dưới 20 s thì có thể lặp nội dung, vượt 20 s thì phần đầu câu có thể bị mất. Hệ quả phụ của cùng nghi vấn: khi `is_streaming` còn `true` mà không ai reset, `SttManager::check_idle_unload` trả `false` ngay đầu hàm, nên Parakeet không được dỡ khỏi RAM lúc rảnh. `wer_bench` không đi qua đường này vì nó gọi thẳng `feed_audio(audio, true)` (`liva-native-core/src/bin/wer_bench.rs#run_engine`). Đề xuất kiểm ở R3-1.
- **Số đo của Lyra** (lưu trữ, không phải nguồn sự thật hiện hành): [`wer-fleurs-vi.md`](../99-luu-tru/bao-cao-lich-su/wer-fleurs-vi.md) và `wer-fleurs-vi.json` cùng thư mục, đo 04/08/2026 bằng `wer_bench` trên 100 câu đầu của FLEURS `vi_vn` test (3 024 từ tham chiếu), qua đúng API `SttManager::feed_audio(audio, true)`. Kết quả: Nemotron WER 15,01%, RTF 0,310, độ trễ cuối câu p50 3 772 ms; Parakeet WER 12,00%, RTF 0,059, p50 667 ms. Báo cáo không ghi cấu hình CPU của máy đo (lệnh tái lập là PowerShell, tức máy Windows). Chuẩn hoá văn bản là của `wer_bench` (`normalize_words`), khác chuẩn hoá của NVIDIA, nên không so trực tiếp với số trong model card.
- **Số liệu mâu thuẫn trong repo.** Comment đầu `liva-native-core/src/stt/parakeet.rs` ghi "FLEURS-vi WER ~5.15% vs Nemotron 14.45%". Theo A1, 5,15 là WER của Parakeet trên **LSVSC**, còn FLEURS là 6,86; 14,45 là WER FLEURS của bản Nemotron INT4 theo A4. Comment trong `.env.example` (khối `LIVA_STT_VI_ENGINE`) ghi Parakeet "không có partial streaming", trong khi `ParakeetVi::feed_chunk` có nhánh phát bản tạm.

### 2.2 TTS

- **Piper** `vi_VN-vais1000-medium` (nhóm `tts-vi`, bắt buộc, 63 201 294 byte, mục có `dest` là `models/piper/vi_VN-vais1000-medium.onnx` trong `data/models-manifest.json`): VITS một lượt, chạy bằng mã Rust của Lyra (`liva-native-core/src/tts/piper.rs#PiperVoice::synthesize`), âm vị hoá bằng `espeak-ng` ngoài tiến trình. Theo T1, giọng này có một người nói, 22 050 Hz, tinh chỉnh từ giọng gốc tiếng Anh `hifi_tts_92`. Lyra không dùng mã nguồn của Piper (T2), nên GPL-3.0 của Piper không áp vào lõi; giấy phép của `espeak-ng` chưa kiểm trong đợt này.
- **Piper tiếng Anh** `en_US-lessac-medium` (nhóm `tts-en`, profile `full`, mục có `dest` là `models/piper/en_US-lessac-medium.onnx` trong `data/models-manifest.json`). Theo T2 (`LICENSING.md`), dữ liệu lessac giới hạn ở "research and exploration of speech technologies" và dự án Piper không có quyền dùng thương mại cho các giọng này. Đây là rủi ro giấy phép của một file Lyra đang phân phối, ngoài phạm vi tiếng Việt; ghi ở mục "Ngoài bảng" của mục 7.
- **VieNeu-TTS v3 Turbo** (nhóm `tts-premium`, 8 file, 570 343 528 byte, khoảng 0,57 GB): bật bằng `LIVA_TTS_VIENEU` hoặc cấu hình (`liva-native-core/src/tts/mod.rs#vieneu_settings`). Mô hình ngôn ngữ tự hồi quy sinh mã âm thanh, codec MOSS giải mã ra 48 kHz (comment đầu `liva-native-core/src/tts/vieneu/mod.rs`); trần `MAX_NEW_FRAMES` = 300 khung ở 12,5 Hz, tức 24 s mỗi lần tổng hợp. Chỉ có giọng preset: comment ở `liva-native-core/src/tts/vieneu/mod.rs` ghi nhân bản từ wav là việc sau (U17b ở lộ trình).
- **Số đo VieNeu của Lyra** (lưu trữ): [lộ trình sửa lỗi cũ, mục 7.2](../99-luu-tru/bao-cao-lich-su/03-lo-trinh-sua-loi-va-nang-cap.md), đo 22/07/2026 bằng `vieneu_probe` ở build **release** trên máy dev (không ghi cấu hình CPU): RTF 0,309 (13 ký tự), 0,324 (64), 0,347 (134), 0,437 (253). Cùng tài liệu ghi con số "RTF ~1,75" là số đo ở build **debug**. Manifest vẫn ghi "RTF ~1,75 trên CPU" ở trường `note` của khoá nhóm `tts-premium` trong `data/models-manifest.json`, và `liva-ui/src/components/dashboard/VoiceManagementView.vue` hiện "(~1,75×)" cho người dùng: cả hai là số debug đã lỗi thời.
- **Chia câu cho TTS.** `TtsChunker` cắt mệnh đề tối đa `liva-native-core/src/tts/mod.rs#MAX_WORDS` = 25 từ, mệnh đề đầu tối đa `liva-native-core/src/tts/mod.rs#FIRST_CHUNK_MAX_WORDS` = 9 từ (cả hai là `const` nội bộ của module, không `pub`). Mọi số RTF theo độ dài câu nên đọc trong vùng đó.
- **Kokoro** là dự phòng tiếng Anh, không có trong manifest (xem [mô hình AI và tài nguyên](../03-phat-trien-van-hanh/02-mo-hinh-ai-va-tai-nguyen.md)). Theo T9, Kokoro-82M không có giọng tiếng Việt.
- **Nhân bản giọng ngoài lõi:** dịch vụ Python `liva-voice/` dùng GPT-SoVITS, chạy tay, không nối vào lõi ([liva-voice](../02-thanh-phan/09-liva-voice.md)). Tài liệu này không đánh giá lại GPT-SoVITS.

## 3. ASR: so sánh phương án

Cột "WER" ghi bộ dữ liệu và nguồn. Ký hiệu "(trong huấn luyện)" nghĩa là nguồn tự ghi bộ đó có mặt trong dữ liệu huấn luyện, nên con số không phải đo trên dữ liệu chưa thấy. "Chưa kiểm" là không tìm được số trong nguồn đã đọc.

| Mô hình | Kiểu | Chạy bằng | Cỡ | WER tiếng Việt (%) | RTF CPU | Giấy phép | Ghi chú cho Lyra |
|---|---|---|---|---|---|---|---|
| **Parakeet-CTC 0.6B Vietnamese** (A1, A2) | CTC, cả câu; không nói hỗ trợ streaming | ONNX Runtime (Lyra đang dùng) | 600M tham số; FP32 2,48 GB (manifest); INT8 `model.int8.onnx` 654 MB (cây file A2) | A1: FLEURS 6,86 (trong huấn luyện); LSVSC 5,15 (trong huấn luyện); MCV-Vi-20 8,58 (trong huấn luyện); VIVOS 5,96; VLSP 2021 T2 8,99; GigaSpeech2 11,23. Lyra: FLEURS 100 câu 12,00 | Nguồn: chưa kiểm. Lyra: 0,059 (máy dev, mục 2.1) | NVIDIA Open Model License (A1); bản ONNX ghi "other" | Đang là mặc định. Bản INT8 chưa đo trên Lyra |
| **Nemotron 3.5 ASR streaming 0.6B** (A3, A4) | FastConformer RNN-T cache-aware, streaming, khúc 80–1 120 ms | ONNX Runtime (Lyra đang dùng bản INT4) | 600M tham số; INT4 0,79 GB (manifest) | A3: FLEURS 13,41 (khúc 80 ms) và 11,18 (1,12 s), có chỉ định ngôn ngữ. A4 (INT4): FLEURS 14,45. Lyra: FLEURS 100 câu 15,01 | Nguồn: chưa kiểm (A3 chỉ có số H100). Lyra: 0,310 | OpenMDW-1.1 (A3); A4 ghi MIT | Bản ONNX tối ưu cho khúc 560 ms (A4). Dùng cho từ đánh thức và dự phòng |
| Parakeet-TDT 0.6B v3 (A5) | TDT | — | 600M | Không có tiếng Việt (25 ngôn ngữ châu Âu) | — | CC BY 4.0 | Loại |
| **Whisper large-v3 / large-v3-turbo** (A7, A8, A9) | Encoder-decoder tự hồi quy, cả khúc 30 s | whisper.cpp (ggml) hoặc ONNX | large-v3 khoảng 1,55B; turbo 809M, decoder 4 lớp thay 32 (A7). whisper.cpp "large": 2,9 GiB đĩa, khoảng 3,9 GB RAM (A9) | A8: large-v3 FLEURS 8,9; CommonVoice17 14,8; Dataocean 18,9. Turbo: không có số tiếng Việt | Chưa kiểm (A9 không có số đo trong README) | MIT (mô hình, whisper.cpp) | Thêm runtime ggml thứ hai cạnh llama.cpp |
| **PhoWhisper** tiny/base/small/medium/large (A6) | Kiến trúc Whisper (tiny…large-v2), tinh chỉnh 844 giờ tiếng Việt | Như Whisper (chuyển sang whisper.cpp hay ONNX: chưa kiểm) | 39M / 74M / 244M / 769M / 1,55B | CMV-Vi: 19,05 / 16,19 / 11,08 / 8,27 / 8,14. VIVOS: 10,41 / 8,46 / 6,33 / 4,97 / 4,67. VLSP 2020 T1: 20,74 / 19,70 / 15,93 / 14,12 / 13,75. VLSP 2020 T2: 49,85 / 43,01 / 32,96 / 26,85 / 26,68 | Chưa kiểm | BSD-3-Clause | Giấy phép rõ nhất trong nhóm Whisper tiếng Việt |
| Zipformer-30M-RNNT-6000h (A11); bản sherpa `zipformer-vi-30M-int8-2026-02-09` (A10) | Transducer; A10 xếp vào nhóm offline | sherpa-onnx | 30M; INT8 khoảng 32 MB (A10) | A11: VLSP2020 T1 12,29; VLSP2023 public 10,40; VLSP2025 public 7,97; GigaSpeech2 7,56 | A10: 0,011 (ví dụ chạy 1 luồng, không ghi máy) | **CC-BY-NC-ND-4.0** | Loại vì phi thương mại |
| `sherpa-onnx-zipformer-vi-2025-04-20` (A10, nguồn A12) | Transducer, offline | sherpa-onnx | fp32 khoảng 258 MB; INT8 khoảng 74 MB (A10) | Không có trên A10/A12. Bảng của A11 ghi "VietASR-ZipFormer-68M-70,000h": VLSP2020 T1 14,45; GigaSpeech2 6,88 (số của bên thứ ba, chưa xác định là cùng checkpoint) | A10: 0,061 (INT8), 0,063 (fp32), 1 luồng, không ghi máy | Thẻ ghi apache-2.0, README trống | Giấy phép và xuất xứ chưa đủ rõ để phân phối |
| ChunkFormer-CTC-large-vie (A13) | CTC, khúc có ngữ cảnh, nhận âm thanh dài | Mã riêng (PyTorch) | 110M | VIVOS 4,18; Common Voice 6,66; VLSP T1 14,09 | Chưa kiểm | **CC BY-NC 4.0** | Loại vì phi thương mại |

Nhận xét:

1. **Không ứng viên nào có giấy phép thương mại rõ ràng mà vượt hẳn Parakeet trên số của nguồn.** So trên cùng FLEURS: Parakeet 6,86 (A1, có trong huấn luyện), Whisper large-v3 8,9 (A8), Nemotron 11,18–13,41 (A3). So trên VIVOS: PhoWhisper-large 4,67 (A6), Parakeet 5,96 (A1). Hai cặp này khác chuẩn hoá văn bản, nên chỉ đủ để nói "cùng khoảng", không đủ để xếp hạng.
2. **VLSP 2020 T1 và VLSP 2021 T1 là hai bộ khác nhau.** Số 13,60 của Parakeet (A1) là VLSP 2021, số 13,75 của PhoWhisper-large (A6) là VLSP 2020; không so được.
3. **Streaming thật cho tiếng Việt chỉ có Nemotron** trong nhóm đã đọc. Trang danh sách model streaming của sherpa-onnx không có model tiếng Việt trong phần đã đọc (100 000 ký tự đầu; phần sau chưa đọc). Parakeet "streaming" của Lyra là chạy lại toàn bộ trên cửa sổ trượt (mục 2.1), không phải streaming theo trạng thái.
4. **Mô hình Whisper tự hồi quy** cần một decoder chạy theo từng token; trên CPU dùng chung với LLM, đó là cùng loại tải với LLM. Chưa có số RTF CPU từ nguồn chính chủ cho tiếng Việt.

## 4. TTS: so sánh phương án

| Mô hình | Kiến trúc | Cỡ | Bằng chứng chất lượng | RTF / độ trễ CPU | Nhân bản giọng | Giấy phép |
|---|---|---|---|---|---|---|
| **Piper `vi_VN-vais1000-medium`** (T1) | VITS một lượt, 22 050 Hz, 1 giọng | 63 MB (manifest) | Không có MOS hay thử nghe công khai trong nguồn đã đọc | Nguồn: chưa kiểm. Lyra: chưa có số trong tài liệu sống | Không | Dữ liệu VAIS-1000 CC BY 4.0, giọng gốc `hifi_tts_92` CC BY 4.0 (T2): cần ghi công |
| MMS-TTS `vie` (T3) | VITS, khoảng 36,3M tham số | — | Không có MOS tiếng Việt trên thẻ | Chưa kiểm | Không | **CC-BY-NC 4.0**: loại |
| **VieNeu-TTS v3 Turbo** (T4) | Mô hình ngôn ngữ tự hồi quy + codec MOSS, 48 kHz | 0,1B tham số (T4); 0,57 GB trong manifest Lyra | Không có MOS, CER hay thử nghe công khai; thẻ chỉ xếp hạng bằng sao, không nêu phương pháp | T4 (i5 thế hệ 12, 6 nhân P, Windows 11, ONNX Runtime 1.24, 6 luồng): fp32 RTF 0,55–0,62, âm thanh đầu 260–400 ms; INT8 RTF 0,35–0,37, âm thanh đầu 140–195 ms, cần CPU có VNNI; hai luồng song song fp32 RTF 1,19. Lyra (release, mục 2.2): 0,309–0,437 | Có, từ đoạn mẫu 3–8 s (gói Python của họ); Lyra chưa có | Apache-2.0 (T4); codec Apache-2.0 (T5); `sea-g2p` Apache-2.0, file `.bin` chưa ghi riêng (T6) |
| VieNeu-TTS v3 Nano (T4) | Như trên, bản nhỏ, 24 kHz | Chưa kiểm | T4 chỉ mô tả định tính: chất lượng thấp hơn Turbo, rõ nhất với tiếng Anh và câu trộn Anh-Việt | T4: RTF 0,22 (16 bước), 0,11 (8 bước), cùng máy như trên | Chưa kiểm | Chưa kiểm riêng cho Nano |
| F5-TTS tiếng Việt (T7) | Flow matching | Chưa kiểm | Không có MOS trong nguồn đã đọc | Chưa kiểm trên CPU; ví dụ cài đặt dùng CUDA | Có, đoạn mẫu dưới 10 s | Model gốc **CC-BY-NC-4.0** (dữ liệu Emilia); bản 100h **CC-BY-NC-SA-4.0**: loại |
| XTTS-v2 / viXTTS (T8) | GPT + decoder, 24 kHz | Chưa kiểm | viXTTS tự ghi chất lượng kém với câu dưới 10 từ tiếng Việt; XTTS-v2 gốc không có tiếng Việt | Chưa kiểm | Có, khoảng 6 s | **CPML, chỉ phi thương mại**: loại |
| Kokoro-82M (T9) | — | 82M | — | — | — | Apache-2.0, nhưng **không có tiếng Việt**: loại cho tiếng Việt |

Nhận xét:

1. **Không mô hình nào có MOS hay thử nghe công khai cho tiếng Việt** trong các nguồn đã đọc. So chất lượng giữa Piper và VieNeu hiện chỉ dựa vào tai người dùng. Vì vậy đề xuất R3-6 là một phép thử nghe có giao thức, trước mọi quyết định đổi giọng mặc định.
2. **VieNeu là ứng viên tầng chất lượng duy nhất còn lại sau khi lọc giấy phép.** F5-TTS, XTTS và MMS đều phi thương mại.
3. **Số RTF của VieNeu theo nguồn (0,55–0,62 fp32) cao hơn số Lyra đo (0,31–0,44).** Hai phép đo khác máy, khác số luồng và khác độ dài câu; chưa đủ để nói bản Rust của Lyra nhanh hơn. Điều chắc chắn hơn là chiều ngược lại của T4: **hai luồng song song đẩy RTF lên 1,19**, tức chậm hơn thời gian thực khi CPU bị chia. Đó đúng là tình huống của Lyra khi LLM đang sinh.
4. **Nhân bản giọng trong lõi:** T5 có sẵn đồ thị mã hoá `moss_audio_tokenizer_encode.onnx` (sóng âm sang mã), tức trả lời được câu hỏi thứ nhất của U17b ("MOSS có nhánh encode không"): có, ở dạng ONNX. Câu hỏi thứ hai (speaker encoder 192 chiều nào) **chưa kiểm**: thư mục `onnx_update` của T4 không có file speaker encoder hay khử nhiễu nào.

## 5. Đề xuất "mặc định cho CPU" và "tầng chất lượng"

| Vai trò | ASR | TTS |
|---|---|---|
| **Mặc định cho CPU** | Giữ Parakeet-CTC tiếng Việt (đang là mặc định), sau khi R3-1 xác nhận hoặc sửa nghi vấn bộ đệm. Thử bản INT8 của chính A2 (R3-2): cùng mô hình, cùng runtime, file nhỏ hơn khoảng 3,8 lần (654 MB so với 2,48 GB, tính từ hai số trên). Nemotron giữ vai trò từ đánh thức và dự phòng | Giữ Piper `vais1000`: một lượt, nhỏ, đã là mặc định. Chưa có ứng viên nào đủ bằng chứng để thay |
| **Tầng chất lượng** | Không đề xuất mô hình mới. Parakeet đã ở cùng khoảng WER với Whisper large-v3 và PhoWhisper-large trên số của nguồn, mà nhẹ hơn và không cần runtime mới. PhoWhisper chỉ đáng đo (R3-7) nếu R3-1/R3-2 cho thấy Parakeet có lỗi hệ thống trên tiếng Việt hội thoại | VieNeu v3 Turbo (đang opt-in), bật INT8 khi CPU có VNNI (R3-3), dùng khi máy không bận, giữ Piper làm giọng thường trực khi LLM đang chiếm CPU. Nhân bản giọng theo hướng R3-5 |

## 6. Không nên làm

- **Thêm sherpa-onnx chỉ để chạy Zipformer tiếng Việt.** Model 30M có số tốt nhất (A11) là CC-BY-NC-ND; model 70k giờ (A12) có README trống nên xuất xứ dữ liệu và giấy phép chưa đủ để phân phối. Lyra đã chạy ONNX trực tiếp qua `ort`; thêm một runtime C++ thứ hai vì một model không phân phối được là tốn mà không được gì.
- **Thêm whisper.cpp cạnh llama.cpp cho Whisper/PhoWhisper** trước khi có lý do từ R3-7. Đó là bản ggml thứ hai trong cùng tiến trình (xung đột ký hiệu hay không: chưa kiểm), và mô hình 0,8–1,55B tham số tự hồi quy trên CPU dùng chung với LLM. Số WER của nguồn không cho thấy lợi thế rõ so với Parakeet.
- **Dùng F5-TTS, XTTS-v2, viXTTS, MMS-TTS, ChunkFormer, Zipformer-30M trong bản phân phối.** Giấy phép phi thương mại (T3, T7, T8, A11, A13). Với F5-TTS, các bản tinh chỉnh tiếng Việt kế thừa giới hạn của model gốc dù nhãn của bản tinh chỉnh ghi gì (T7, kết quả tìm kiếm; chưa đọc văn bản giấy phép của từng bản).
- **Dùng Parakeet-TDT v3 hay Kokoro cho tiếng Việt:** không có tiếng Việt (A5, T9).
- **Đổi giọng mặc định sang VieNeu chỉ dựa vào RTF.** T4 cho thấy RTF vượt 1 khi CPU bị chia cho hai luồng; trên Lyra, LLM là luồng thứ hai. Chưa có phép đo nào trên Lyra khi LLM đang sinh cùng lúc.
- **Bật INT8 của VieNeu không điều kiện.** T4 ghi CPU không có VNNI có thể cho âm thanh méo. Phải dò tính năng CPU, không bật theo cấu hình mặc định.
- **Lấy WER trong model card làm số của Lyra.** Chuẩn hoá văn bản khác nhau và một số bộ nằm trong dữ liệu huấn luyện (A1). Số của Lyra chỉ đến từ `wer_bench`.

## 7. Bảng đề xuất

Mọi điều kiện nghiệm thu chỉ nói về hành vi của Lyra. "Đo" nghĩa là chạy ở build release, ghi cấu hình CPU (tên CPU, số nhân, số luồng ORT) cạnh kết quả.

| Đề xuất | Căn cứ | Nghiệm thu kiểm chứng được | Rủi ro |
|---|---|---|---|
| **R3-1** Xác nhận hoặc sửa nghi vấn bộ đệm STT trên đường thoại mặc định; bỏ lần chạy Parakeet có kết quả bị vứt | Mục 2.1 (`WebRTCActor::feed_stt_chunk`, `SttManager::feed_audio_inner`, `ParakeetVi::feed_chunk`) | (0) Trước khi sửa: một test trên `SttManager` với bộ nhận dạng giả cài trait `ParakeetRecognizer` **mô phỏng bộ đệm** như `ParakeetVi`: `feed_chunk` nối mẫu vào bộ đệm, `reset_stream` xoá bộ đệm, và khi `is_last = true` thì chụp lại nội dung bộ đệm lúc đó. (Bộ giả sẵn có `LoadedParakeetTestDouble` trong `liva-native-core/src/stt/mod.rs` không giữ bộ đệm và `reset_stream` rỗng, nên không dùng được cho việc này.) **Seam cần có trước:** trong code hiện tại, `SttManager::feed_audio_inner` gọi `self.init()?` khi `engine` là `None`, **trước** nhánh Parakeet; `init()` nạp model Nemotron thật, nên trong test không có model thì `feed_audio` lỗi trước khi tới bộ giả (`SttManager::feed_chunk` thì không gọi `init()`). Người làm R3-1 phải thêm một seam chỉ cho test, theo một trong hai cách: dời `init()` xuống sau nhánh Parakeet (chỉ nạp Nemotron khi thật sự cần; đây là thay đổi hành vi, phải kiểm đường đánh thức và đường lùi về Nemotron vẫn nạp đúng lúc), hoặc thêm hàm `#[cfg(test)]` cài bộ giả có bộ đệm vào `parakeet` và đánh dấu bỏ qua `init()`. Ngoài ra nhánh Parakeet chỉ chạy khi `should_use_parakeet()` đúng, tức `use_parakeet_vi` là `true` (đọc từ `LIVA_STT_VI_ENGINE` lúc `SttManager::new`) và ngôn ngữ là tiếng Việt (mặc định đọc từ `LIVA_STT_LANGUAGE`): test phải tự đặt hai điều kiện này (ví dụ `set_language("vi")` và một hàm test đặt `use_parakeet_vi = true` như `record_parakeet_pending_for_test`), không dựa vào biến môi trường của máy chạy. Kịch bản: gọi `SttManager::feed_chunk(khúc, false)` vài khúc, rồi `feed_audio(câu_tạm, false)`, rồi `feed_audio(câu_đủ, true)`. Khẳng định: **bộ đệm chụp lúc `is_last = true` bằng đúng `câu_đủ`** (tương đương: có ít nhất một `reset_stream` sau lời gọi không-cuối cuối cùng và trước lời gọi cuối). Dùng tổng âm thanh dưới 20 s để kiểm trường hợp lặp; thêm một ca vượt 20 s (trần `STREAMING_BUFFER_MAX_SAMPLES`) để kiểm trường hợp mất đầu câu. Không khẳng định trên tham số của lời gọi cuối, vì tham số đó luôn là `câu_đủ` kể cả khi lỗi còn. Test qua ngay trên code hiện tại thì nghi vấn sai: sửa lại mô tả ở mục 2.1 và chỉ giữ phần (2). (1) Sau khi sửa, test (0) qua. (2) Trong lúc người dùng nói, Parakeet không chạy cho các khúc mà kết quả không ai đọc. Vì `WebRTCActor::feed_stt_chunk` là hàm riêng của actor và chạy trong `spawn_blocking`, cách kiểm đề xuất là tách thân closure thành một hàm đồng bộ nhận `&Mutex<SttManager>` (hoặc tương đương) rồi test hàm đó với bộ giả ở (0): số lần bộ giả nhận `feed_chunk(false)` bằng 0, hoặc kết quả được dùng ở một chỗ có tên. Nếu không tách seam, chấp nhận kiểm bằng đọc code và ghi rõ trong mô tả thay đổi là "kiểm bằng đọc code, chưa có test". (3) `wer_bench --engine parakeet --limit 100` cho WER không đổi so với 12,00% (±0,1 điểm) | Thấp. Nếu bản tạm của Parakeet đang được giao diện dùng (chưa kiểm), bỏ nó làm mất chữ chạy trên màn hình |
| **R3-2** Đo bản INT8 của Parakeet (A2, `model.int8.onnx`) | Mục 3, mục 5 | (1) `wer_bench --engine parakeet` trên cùng 100 câu FLEURS: WER INT8 không cao hơn FP32 quá 0,5 điểm (ngưỡng đặt trước, sửa được nếu người điều phối muốn). (2) RTF và độ trễ cuối câu p50/p95 của INT8 so với FP32 trên cùng máy. (3) RAM sau khi nạp (đọc từ công cụ hệ thống) cho cả hai bản. (4) Nếu nhận: thêm mục manifest có `sha256` và URL ghim revision như các mục khác; `scripts/check-installer-config.test.mjs` vẫn qua | ONNX INT8 có thể chậm hơn FP32 trên CPU không có lệnh số nguyên phù hợp; phải đo, không suy |
| **R3-3** VieNeu INT8 có điều kiện VNNI, và đo VieNeu khi LLM đang sinh | Mục 4 (T4) | (0) Tìm artifact INT8 của VieNeu v3 Turbo có giấy phép Apache-2.0 và ghim được revision; không tìm được thì dừng ở (3). (1) Lõi dò VNNI lúc chạy; không có VNNI thì không bao giờ chọn INT8 (test với cờ CPU giả lập). (2) `vieneu_probe` ở release với bốn câu của mục 7.2 lộ trình cũ: RTF INT8 và fp32 trên cùng máy. (3) Đo RTF của VieNeu fp32 khi một lượt LLM đang sinh song song trên cùng máy; ghi kết quả vào tài liệu thoại. Nếu RTF vượt 1 thì ghi rõ "VieNeu không dùng được khi LLM đang sinh trên máy này" | INT8 sai trên CPU thiếu VNNI là lỗi âm thầm (âm thanh méo, không báo lỗi) |
| **R3-4** Sửa số liệu lỗi thời về ASR/TTS trong repo | Mục 2.1, 2.2 | Grep `1,75` trong `data/models-manifest.json` và `liva-ui/src` không còn số RTF debug của VieNeu; comment đầu `liva-native-core/src/stt/parakeet.rs` ghi đúng bộ dữ liệu (FLEURS 6,86 và LSVSC 5,15 theo A1, hoặc số `wer_bench` của Lyra); comment `.env.example` về Parakeet khớp hành vi của `ParakeetVi::feed_chunk` | Không đáng kể. Việc này chạm file ngoài phạm vi của R3, nên cần một việc riêng |
| **R3-5** Nhân bản giọng VieNeu trong lõi: bước 1 là trả lời câu hỏi còn mở của U17b | Mục 4 (T4, T5) | (0) Xác định speaker encoder mà VieNeu v3 Turbo dùng để sinh `speaker_emb` 192 chiều trong `voices_v3_turbo.json`, kèm giấy phép và bản ONNX; ghi vào hàng U17b. (1) Chạy `moss_audio_tokenizer_encode.onnx` (T5) trên một wav 3–8 s, giải mã lại bằng codec Lyra đang dùng, và người dùng nghe được giọng gốc (thử khứ hồi, không cần mô hình TTS). (2) Chỉ khi (0) và (1) xong mới làm phần nạp giọng vào `VieNeuVoice` | Không tìm được speaker encoder có giấy phép rõ thì U17b vẫn bị chặn. Nhân bản giọng là bề mặt lạm dụng (giả giọng người khác); cần quyết định riêng về đồng ý của chủ giọng |
| **R3-6** Thử nghe mù Piper và VieNeu trên câu trả lời thật của Lyra | Mục 4, nhận xét 1 | (1) Bộ câu cố định (đề xuất 20 câu, lấy từ lượt trả lời thật, trong vùng 9–25 từ của `TtsChunker`), lưu trong repo. (2) WAV sinh với seed cố định (`LIVA_VIENEU_SEED`), chuẩn hoá về cùng tần số lấy mẫu và độ lớn trước khi nghe. (3) Người nghe không biết mẫu nào của mô hình nào; chấm 1–5. (4) Ghi số người nghe, điểm trung bình và khoảng tin cậy; dưới 5 người nghe thì ghi rõ là thử nghe sơ bộ, không gọi là MOS | Mẫu nhỏ cho kết quả nhiễu. Chuẩn hoá 48 kHz về 22 050 Hz làm mất phần lợi thế của VieNeu; nên nghe ở tần số gốc nhưng cùng độ lớn |
| **R3-7** Đo PhoWhisper bằng `wer_bench`, có điều kiện | Mục 3 | Chỉ làm nếu R3-1/R3-2 xong và có bằng chứng Parakeet sai có hệ thống trên tiếng Việt hội thoại (ví dụ một bộ câu thu từ người dùng thật cho WER cao hơn rõ FLEURS). (1) Chọn cỡ `small` hoặc `medium` (244M/769M). (2) Chạy trên cùng 100 câu FLEURS và bộ câu thật, cùng chuẩn hoá của `wer_bench`. (3) Ghi WER, RTF và RAM cạnh Parakeet. Không thêm runtime vào lõi trong bước đo | Thêm runtime (whisper.cpp hay đồ thị ONNX encoder-decoder) là việc lớn; bước đo có thể làm ngoài lõi |

**Ngoài bảng.** Hai điểm là hiện trạng, không phải đề xuất, nên thuộc mục "Hạn chế đã biết" của tài liệu thành phần: (a) nghi vấn bộ đệm STT và lần chạy Parakeet có kết quả bị bỏ (mục 2.1) thuộc [liva-native-core](../02-thanh-phan/01-liva-native-core.md); (b) giọng `en_US-lessac-medium` trong nhóm `tts-en` mang giới hạn chỉ nghiên cứu theo T2, thuộc [mô hình AI và tài nguyên](../03-phat-trien-van-hanh/02-mo-hinh-ai-va-tai-nguyen.md). Việc R3 không được sửa hai file đó: **người điều phối cần giao một việc riêng** để ghi hai điểm này, và quyết định có thay giọng tiếng Anh bằng giọng gốc CC BY 4.0 hay CC0 như T2 gợi ý hay không.

## 8. Điều chưa kiểm

1. Mọi con số và tên trường của nguồn ngoài lấy từ bản tóm lược của công cụ đọc web. Trước khi dùng một con số làm căn cứ quyết định, nên mở lại trang gốc.
2. Văn bản đầy đủ của NVIDIA Open Model License, OpenMDW-1.1 và giấy phép "other" của bản ONNX A2 chưa đọc; mới chỉ biết tên giấy phép và câu "ready for commercial use" trên thẻ. A4 ghi MIT trong khi A3 ghi OpenMDW-1.1; chưa rõ bản nào ràng buộc.
3. RTF trên CPU của Parakeet, Nemotron, Whisper, PhoWhisper và Piper theo nguồn chính chủ: không tìm thấy. Số RTF của Lyra là số lưu trữ, máy không ghi cấu hình.
4. Phần sau 100 000 ký tự của hai trang danh sách model sherpa-onnx chưa đọc; có thể có model tiếng Việt khác ở đó.
5. Có hay không giao diện đang dùng bản tạm của Parakeet (liên quan R3-1); đường gửi `ResetDsp` chưa lần hết.
6. Speaker encoder của VieNeu v3 Turbo; giấy phép riêng của `sea_g2p.bin` và của bản Nano.
7. Giấy phép của `espeak-ng` mà Lyra gọi ngoài tiến trình.
8. Chưa nghe bất kỳ mẫu nào; mọi nhận định về chất lượng giọng trong tài liệu này là của nguồn.

## Liên quan

- [Lộ trình và việc còn mở](./01-lo-trinh.md): hàng U17b (nhân bản giọng VieNeu)
- [Đối chiếu harness bên ngoài](./03-doi-chieu-harness-ben-ngoai.md): mẫu tài liệu nghiên cứu cùng loại, đề xuất R1-1…R1-5
- [Crate liva-native-core](../02-thanh-phan/01-liva-native-core.md): mục 6, đường ống thoại
- [Mô hình AI và tài nguyên](../03-phat-trien-van-hanh/02-mo-hinh-ai-va-tai-nguyen.md): nhóm model, kích thước, profile tải
- [liva-voice](../02-thanh-phan/09-liva-voice.md): dịch vụ nhân bản giọng Python ngoài lõi
- [WER tiếng Việt qua đường ống STT (lưu trữ)](../99-luu-tru/bao-cao-lich-su/wer-fleurs-vi.md): số đo `wer_bench` ngày 04/08/2026
