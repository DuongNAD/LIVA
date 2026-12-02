---
title: "Thành phần liva-voice: dịch vụ nhân bản giọng nói (Python)"
updated: 2026-12-02
commit: ec03190d
status: living
covers:
  - liva-voice/liva_api.py
  - liva-voice/liva_voice.py
  - liva-voice/requirements.txt
  - liva-voice/src/voice_pipeline.py
  - liva-voice/src/audio_processor.py
  - liva-voice/src/speaker_verifier.py
  - liva-voice/src/hallucination_filter.py
  - liva-voice/src/vietnamese_normalizer.py
  - liva-voice/src/gpt_sovits_core.py
  - liva-voice/src/vram_manager.py
  - liva-voice/src/safety.py
  - liva-voice/tests/test_safety.py
  - liva-voice/tests/test_api_vram.py
  - liva-voice/test_integration.py
  - liva-voice/test_voices.py
---

# Thành phần liva-voice: dịch vụ nhân bản giọng nói (Python)

`liva-voice/` là một dịch vụ Python riêng, dựng trên FastAPI, chạy bằng tay. Nó làm hai việc: nhân bản giọng nói từ một URL âm thanh bằng GPT-SoVITS, và đọc văn bản thành tiếng bằng `edge-tts`. Dịch vụ không thuộc Cargo workspace, không nằm trong bộ cài desktop, và không phải backend Python cũ (`liva-ai-engine`/`liva-gateway`) đã bị xoá. Tài liệu mô tả code tại commit `ec03190d` (sửa lỗi `VRAMManager.release`, `GPULockContext` và `GET /health` trên nền đợt gia cố `e0cd2dc3`).

Không có thành phần nào của LIVA gọi tới dịch vụ này (mục 6). Theo định nghĩa ở [docs/README.md §4.2](../README.md#42-nhãn-trạng-thái), vì vậy không mục nào ở đây đạt **[OK]**. Tài liệu dùng **[MỘT PHẦN]** cho phần chạy được khi có người tự khởi động dịch vụ và đủ các điều kiện ghi kèm, và **[THIẾU]** cho phần mồ côi hoặc phần mà theo đọc code không thể đi tới kết quả.

Mọi trích dẫn Python dưới đây ghi đường dẫn đầy đủ kèm tên hàm hoặc lớp. `scripts/docs-citations.mjs` không nhận đuôi `.py`, nên các trích dẫn này không được máy kiểm; người viết đã mở từng chỗ tại `e0cd2dc3`.

## 1. Vai trò và các file

| File | Vai trò |
|---|---|
| `liva-voice/liva_api.py` | Điểm vào HTTP: ứng dụng FastAPI `app`, 10 route, hàm `run_server` |
| `liva-voice/liva_voice.py` | Điểm vào CLI: hàm `main` gọi `VoicePipeline.clone_voice` đúng một lần rồi thoát |
| `liva-voice/src/voice_pipeline.py` | Lớp `VoicePipeline`: điều phối sáu bước nhân bản (mục 4) |
| `liva-voice/src/audio_processor.py` | Lớp `AudioProcessor`: tải bằng `yt-dlp`, cắt đoạn bằng Silero VAD |
| `liva-voice/src/speaker_verifier.py` | Lớp `SpeakerVerifier`: lọc đoạn theo giọng tham chiếu bằng SpeechBrain ECAPA-TDNN |
| `liva-voice/src/hallucination_filter.py` | Lớp `HallucinationFilter`: loại bản chép Whisper đáng ngờ |
| `liva-voice/src/vietnamese_normalizer.py` | Lớp `VietnameseNormalizer`: đổi số, từ viết tắt, từ ngoại lai thành chữ |
| `liva-voice/src/gpt_sovits_core.py` | Lớp `GPTSoVITSCore`: chạy script train/inference của một bản checkout GPT-SoVITS bên ngoài |
| `liva-voice/src/vram_manager.py` | Lớp `VRAMManager` và `GPULockContext`: khoá GPU toàn cục, bảng ngân sách VRAM |
| `liva-voice/src/safety.py` | Kiểm đầu vào, chỉ dùng thư viện chuẩn: `validate_voice_name`, `safe_child`, `validate_audio_url`, `resolve_reference_audio` (mục 8) |
| `liva-voice/tests/test_safety.py` | Unit test của `safety.py` và lệnh `yt-dlp` (mục 7) |
| `liva-voice/tests/test_api_vram.py` | Unit & FastAPI `TestClient` test cho `VRAMManager.release`, `GPULockContext`, `GET /health` và `POST /clone` (mục 7) |
| `liva-voice/test_voices.py`, `liva-voice/test_integration.py` | Script thử chạy bằng tay (mục 7) |
| `liva-voice/workspace/voice_samples/` | 7 file `.mp3` do `test_voices.py` sinh ra, được git theo dõi |

## 2. Khởi động và địa chỉ lắng nghe

```bash
cd liva-voice
python liva_api.py                     # nghe 127.0.0.1:8765
python liva_api.py --host 0.0.0.0      # chủ động mở ra mọi network interface
```

- **Địa chỉ mặc định là `127.0.0.1:8765`.** Giá trị này khai báo hai lần trong `liva-voice/liva_api.py`: ở tham số mặc định của hàm `run_server` và ở `argparse` trong khối `if __name__ == "__main__"`. Chỉ có hai tuỳ chọn `--host` và `--port`. Dịch vụ không đọc biến môi trường nào: tìm `os.environ`/`getenv` trong `liva-voice/` chỉ ra một chỗ, `GPTSoVITSCore.run_subprocess`, nơi gộp môi trường cho tiến trình con.
- Mặc định chỉ nhận kết nối từ chính máy này, giống bề mặt HTTP tuỳ chọn của lõi (`liva-native-core/src/openai_api.rs#configured_addr`). Ai truyền `--host 0.0.0.0` là chủ động mở ra mạng LAN một cổng không có xác thực. Mặc định `127.0.0.1` có từ commit `e0cd2dc3`; trước đó là `0.0.0.0`. Khẳng định "lõi không mở cổng" vẫn đúng vì không gì trong LIVA khởi động dịch vụ này (mục 6).
- **Vẫn không có xác thực, không có CORS.** `app` không gắn middleware hay dependency nào. Tìm `auth`, `token`, `api_key`, `cors`, `middleware`, `origin` (không phân biệt hoa thường) trong `liva-voice/` không ra kết quả nào liên quan; chỉ khớp `__author__`, chữ "Token" trong tên bước "Semantic Token Extraction" và biến `original`.
- Lệnh dựng `FastAPI(...)` không tắt `docs_url`/`redoc_url`. Vì vậy FastAPI tự phục vụ thêm `/docs`, `/redoc` và `/openapi.json`. Đây là mặc định của FastAPI và không nằm trong 10 route ở mục 3.
- **Tác dụng phụ lúc nạp mô-đun.** Dòng `pipeline = VoicePipeline()` chạy ở cấp mô-đun, nên ngay lúc khởi động nó:
  - tạo `./workspace` theo thư mục làm việc hiện tại;
  - nạp `torch` và `torchaudio`, vì các file trong `src/` import hai gói này ở đầu file. Thiếu chúng thì dịch vụ không khởi động được;
  - dựng `VietnameseNormalizer`. Hàm `VietnameseNormalizer._init_num2words` tự chạy `pip install num2words` khi import thất bại;
  - dựng `GPTSoVITSCore`, lớp này dò thư mục GPT-SoVITS (mục 4.2).
- **Mô-đun được nạp hai lần.** `run_server` truyền chuỗi `"liva_api:app"` cho `uvicorn.run`. Khi chạy `python liva_api.py`, file chạy lần đầu dưới tên `__main__`, rồi uvicorn import lại nó dưới tên `liva_api`. Mọi lệnh ở cấp mô-đun, kể cả `VoicePipeline()`, vì thế chạy hai lần.
- **Đường dẫn tương đối.** `./workspace`, `pretrained_models/` (SpeechBrain) và `./models/active/` (hàm `GPTSoVITSCore.hot_swap`) đều tính theo thư mục làm việc, nên phải `cd liva-voice` trước khi chạy. Nếu chạy từ gốc repo, `./models/active/` sẽ rơi vào thư mục `models/` của repo.

## 3. Endpoint

Có 10 route, đếm theo decorator `@app.` trong `liva-voice/liva_api.py`: 9 HTTP và 1 WebSocket. Trạng thái tác vụ nhân bản nằm trong dict `tasks` ở bộ nhớ: mất khi khởi động lại, và không bao giờ được dọn.

| Route | Đầu vào | Đầu ra | Dùng gì | Trạng thái |
|---|---|---|---|---|
| `GET /` | — | Hằng `{"service", "version": "2.0.0", "status": "ready"}` (hàm `root`) | — | **[MỘT PHẦN]** khi dịch vụ chạy |
| `GET /health` | — | Trả `{"service": "healthy", "gpu_available", "vram_free_mb"?, "vram_total_mb"?}` (hàm `health`) | `torch.cuda` qua `VRAMManager.cuda_available()` | **[MỘT PHẦN]**: đã sửa ở `ec03190d`, trả 200 JSON hợp lệ cho cả CPU lẫn CUDA (xem bên dưới) |
| `POST /clone` | JSON `CloneRequest`: `audio_url`, `voice_name` (bắt buộc); `reference_audio` (tuỳ chọn; đường dẫn tương đối theo `workspace/`, hoặc tuyệt đối nhưng phải nằm trong `workspace/`; phải là file có sẵn **trên máy chạy dịch vụ**); `do_speaker_verify` (mặc định `true`) | `CloneResponse`: `status` luôn là `"success"`, `message`, `task_id` là 8 ký tự đầu của một `uuid4` (hàm `clone_voice`). Đầu vào sai (tên giọng, URL, `reference_audio`) trả 400 trước khi lên lịch tác vụ. Việc chạy nền qua `BackgroundTasks` và hàm `run_clone_task` | Đường ống ở mục 4 | **[MỘT PHẦN]**: đã sửa lỗi `_debug` & nhả `gpu_lock` ở `ec03190d` (chạy tới `completed` với stub ML); vẫn cần bộ ML ngoài (mục 4.2, 4.3) |
| `GET /status/{task_id}` | `task_id` | `TaskStatus`: `task_id`, `status` (`pending`/`running`/`completed`/`failed`), `result`, `error`; 404 nếu không có (hàm `get_status`) | dict `tasks` | **[MỘT PHẦN]** |
| `GET /result/{task_id}` | `task_id` | `model_path`, `sample_path`, `stats`; 404 nếu không có, 400 nếu chưa `completed` (hàm `get_result`) | dict `tasks` | **[MỘT PHẦN]**: trả 200 sau khi `/clone` đạt `completed` |
| `GET /voices` | — | `{"voices": [...]}`: tên các thư mục con của `workspace/models` (`VoicePipeline.list_voices`) | hệ thống file | **[MỘT PHẦN]** |
| `DELETE /voices/{voice_name}` | `voice_name` | `{"status": "deleted", "voice_name"}`; 400 nếu tên không hợp lệ, 404 nếu không có (hàm `delete_voice`) | `validate_voice_name`, `safe_child`, `shutil.rmtree` | **[MỘT PHẦN]**: đã chặn `..` và dấu phân cách (mục 8); vẫn không xác thực |
| `POST /inference` | Ba tham số kiểu vô hướng `voice_name`, `text`, `reference_audio` (tuỳ chọn, cùng quy tắc như `/clone`). FastAPI đọc tham số vô hướng từ **query string**, không từ body JSON | File WAV (`FileResponse`, `audio/wav`, tên `<voice_name>_output.wav`); 400 nếu đầu vào sai, 404/500 (hàm `run_inference`) | `VietnameseNormalizer` và script `inference.py` của GPT-SoVITS | **[MỘT PHẦN]**: cần bản checkout GPT-SoVITS và một thư mục `workspace/models/<voice_name>` có sẵn; không còn bị kẹt `gpu_lock` sau `/clone` (mục 4.3) |
| `POST /tts` | JSON `{"text"}` | `{"status": "ok", "audio": "<base64>"}`; 500 nếu lỗi (hàm `http_tts`) | `edge-tts`, giọng cố định `vi-VN-HoaiMyNeural`, `rate="+10%"` | **[MỘT PHẦN]**: cần Internet; văn bản được gửi lên dịch vụ trực tuyến của Microsoft |
| `WS /ws` | Khung text JSON `{"type": "set_voice", "voice"}` hoặc `{"type": "tts", "text"}` | `{"type": "audio", "data": "<base64>"}`. Lỗi chỉ in ra stdout, không báo về client (hàm `websocket_endpoint`) | `edge-tts`; giọng mặc định `vi-VN-HoaiMyNeural`, giữ riêng cho từng kết nối | **[MỘT PHẦN]**: như `/tts`. JSON hỏng làm đóng kết nối |

**Sửa lỗi `/health` ở `ec03190d`.** Trước `ec03190d`, `VRAMManager.is_cuda_available` là `@property`, nên truy cập qua lớp trả về chính đối tượng `property` (luôn truthy và làm `fastapi.encoders.jsonable_encoder` ném `ValueError` → 500). Từ `ec03190d`, `VRAMManager` cung cấp `@staticmethod cuda_available() -> bool` và descriptor `_ClassOrInstanceProperty` cho `is_cuda_available` (trả `bool` thật qua cả lớp lẫn instance); hàm `health` và `VoicePipeline` dùng `VRAMManager.cuda_available()`, đã được kiểm bằng FastAPI `TestClient` trong `liva-voice/tests/test_api_vram.py`.

## 4. Đường ống nhân bản giọng

### 4.1 Sáu bước

`/clone` và CLI `liva-voice/liva_voice.py` cùng gọi `VoicePipeline.clone_voice` (`liva-voice/src/voice_pipeline.py`). Cả hàm chạy bên trong `GPULockContext`, nên mỗi lúc chỉ có một lượt nhân bản.

1. **Tải và cắt đoạn** (`AudioProcessor.process_url`). `AudioProcessor.download` kiểm URL bằng `validate_audio_url`, rồi gọi `yt-dlp -x --audio-format wav --postprocessor-args "-ar 16000 -ac 1" -o <đường dẫn> -- <url>` (có `--` trước URL) để ghi ra `workspace/raw/download.wav`, tức WAV 16 kHz mono. `AudioProcessor.vad_chunking` cắt file bằng `load_silero_vad()` với ngưỡng `0.5`, đoạn nói dài 1000 ms đến 12 s, khoảng lặng tối thiểu 300 ms, đệm 200 ms mỗi đầu; kết quả là `workspace/chunks/chunk_NNNN.wav`. Nếu `import silero_vad` thất bại, `AudioProcessor._manual_chunking` cắt đều mỗi đoạn 10 s và bỏ đoạn ngắn hơn 1 s. File tải về bị xoá sau khi cắt.
2. **Xác minh người nói** (`VoicePipeline._step2_speaker_verify`) **[MỘT PHẦN]**. Bước này chỉ chạy khi `do_speaker_verify` bật và có `reference_audio`. Model là `speechbrain/spkrec-ecapa-voxceleb`; một đoạn được giữ khi độ tương đồng cosine đạt ít nhất `0.80` (`SIMILARITY_THRESHOLD` trong `liva-voice/src/speaker_verifier.py`). Có lỗi bất kỳ thì bước này bị bỏ qua và mọi đoạn được giữ lại.
3. **Chép lời** (`VoicePipeline._step3_transcribe`). Dùng faster-whisper `large-v3-turbo` nếu VRAM trống đạt ít nhất 1400 MB × 1.3 = 1820 MB (`VRAMManager.can_allocate`), ngược lại dùng `small`. Không có CUDA thì VRAM trống được tính là 0, nên luôn chạy `small` trên CPU. `compute_type` là `int8` ở cả hai nhánh. Các tham số chép: `language="vi"`, `condition_on_previous_text=False`, `no_speech_threshold=0.6`. Sau đó `HallucinationFilter.filter` loại một đoạn khi gặp một trong các điều kiện sau: văn bản ngắn hơn 2 ký tự; `no_speech_prob` lớn hơn 0.6; tốc độ nằm ngoài khoảng 1.0–5.0 từ/giây; khớp một mẫu trong `HALLUCINATION_PATTERNS`; hoặc tỉ lệ từ nghi ngờ vượt 0.2.
4. **Chuẩn hoá** (`VietnameseNormalizer.normalize`). Chuyển văn bản về chữ thường, đổi số thành chữ bằng `num2words(..., lang='vi')`, rồi thay từ viết tắt và từ ngoại lai theo từ điển viết sẵn.
5. **Train** (`VoicePipeline._step5_train_tts`):
   - `GPTSoVITSCore.prepare_data` chép các đoạn sang `workspace/models/<voice_name>/raw/NNNN.wav` và ghi `metadata.csv`, mỗi dòng dạng `NNNN.wav|văn bản`.
   - `GPTSoVITSCore.train` chạy lần lượt `extract_semantic.py`, `extract_feature.py`, `train_sovits.py`, `train_gpt.py` bằng lệnh `python` lấy từ PATH (không phải trình thông dịch đang chạy dịch vụ). Tham số train: `train_steps=1000`, `save_steps=100`, `batch_size=4`; batch hạ xuống 2 khi VRAM trống dưới 2000 MB.
   - `GPTSoVITSCore.hot_swap` chép `model.pth` sang `./models/active/`.
6. **Kiểm tra** (`VoicePipeline._step6_validate`). Gọi `inference.py`, lấy file `*.wav` đầu tiên mà `glob` trả về trong `workspace/chunks` làm audio tham chiếu, và ghi ra `sample.wav`. Không tìm thấy GPT-SoVITS thì bỏ qua bước này nhưng vẫn trả về đường dẫn `sample.wav`.

### 4.2 GPT-SoVITS **[MỘT PHẦN]**

GPT-SoVITS không có trong `requirements.txt`. Phía API dựng `VoicePipeline()` không tham số, nên thư mục GPT-SoVITS chỉ có thể đến từ `GPTSoVITSCore._find_gpt_sovits`, hàm dò bốn chỗ theo thứ tự: `./GPT-SoVITS`, `./gpt_sovits`, `../GPT-SoVITS`, `~/GPT-SoVITS`. Chỉ CLI mới nhận đường dẫn tường minh qua `--gpt-dir`.

Tên năm script ở mục 4.1 là giả định của code, chưa ai đối chiếu với repo GPT-SoVITS thượng nguồn. Chính chú thích trong `GPTSoVITSCore.step2_extract_acoustic` ghi rằng bản gốc dùng tên khác ("get_mel.py hoặc tương tự"). Thiếu thư mục hoặc thiếu script thì mỗi bước in cảnh báo rồi trả `False`, nhưng `GPTSoVITSCore.train` vẫn trả về `output_dir` mà không báo lỗi.

### 4.3 Sửa lỗi `_debug` / khoá GPU ở `ec03190d` và các hạn chế còn lại của `/clone` **[MỘT PHẦN]**

Trước `ec03190d`, `VRAMManager.release` (`liva-voice/src/vram_manager.py`) đọc `VRAMManager._debug` nhưng thuộc tính `_debug` chỉ được gán trên instance trong `__init__`, khiến mọi lần gọi `release()` ném `AttributeError` và làm `GPULockContext.__aexit__` thoát trước dòng `gpu_lock.release()` (rò khoá GPU vĩnh viễn cho mọi lượt `/clone` và `/inference` kế tiếp).

Từ `ec03190d`:
- `VRAMManager._debug = True` được khai báo ở cấp lớp, nên `VRAMManager.release()` không còn ném `AttributeError`.
- `GPULockContext.__aexit__` bọc `VRAMManager.release()` trong `try ... finally` để `VRAMManager.gpu_lock.release()` luôn chạy kể cả khi `release()` hoặc thân pipeline phát sinh ngoại lệ.
- `VoicePipeline` dùng `VRAMManager.cuda_available()` nên nhánh CPU truyền `device="cpu"` cho `WhisperModel`.
- `liva-voice/tests/test_api_vram.py` chạy `POST /clone` qua FastAPI `TestClient` (stub biên I/O & ML) chứng minh hai lượt `/clone` liên tiếp đạt `completed`, lượt lỗi giữ nguyên thông báo lỗi gốc, và `VRAMManager.gpu_lock` được nhả sạch sau mọi nhánh.

Vẫn còn hai hạn chế phía sau cần lưu ý khi chạy với bộ ML thật:

- `GPTSoVITSCore.train` trả về đường dẫn dù cả bốn bước thất bại, và `_step6_validate` trả về `sample.wav` dù không tạo file nào. Vì thế trạng thái `completed` không đảm bảo có model.
- `_step3_transcribe` đọc `segment_info.no_speech_prob` từ giá trị thứ hai mà `WhisperModel.transcribe` trả về. Chưa xác minh phiên bản `faster-whisper` nào có thuộc tính này vì gói chưa cài trong môi trường kiểm tự động. Nếu không có, mọi đoạn rơi vào nhánh `except` của vòng lặp, và bước 3 kết thúc với lỗi `"No valid transcriptions"`.

## 5. Model và phụ thuộc

| Thành phần | Weights lấy từ đâu | Lưu ở đâu | Thiếu thì sao |
|---|---|---|---|
| `torch`, `torchaudio` | gói pip | — | Dịch vụ không khởi động được (import ở đầu các file `src/`) |
| Silero VAD | `load_silero_vad()` không nhận đường dẫn; weights do gói `silero-vad` tự quản (chưa xác minh trên máy này vì gói chưa cài) | trong gói | Chuyển sang cắt đều mỗi đoạn 10 s |
| faster-whisper | Code chỉ truyền tên model (`large-v3-turbo` hoặc `small`), không có đường dẫn cục bộ. Thư viện tự tải về khi chưa có; đó là hành vi của faster-whisper, không phải của code LIVA | bộ đệm của thư viện | Bước 3 ném lỗi, lượt nhân bản `failed` |
| SpeechBrain ECAPA-TDNN | `source="speechbrain/spkrec-ecapa-voxceleb"` (`SpeakerVerifier.load_model`) | `pretrained_models/spkrec-ecapa-voxceleb`, tính theo thư mục làm việc | Bỏ qua bước 2 |
| GPT-SoVITS | Bản checkout bên ngoài (mục 4.2) | Một trong bốn vị trí dò | Train và inference bị bỏ qua; `/inference` trả 500 "GPT-SoVITS not installed" |
| `num2words` | gói pip | — | Tự `pip install` lúc chạy (`VietnameseNormalizer._init_num2words`) |
| `edge-tts` | Dịch vụ trực tuyến của Microsoft, không có weights cục bộ | — | Thiếu gói: `/tts` trả 500, `/ws` đóng kết nối (lệnh `import edge_tts` nằm ngoài khối `try` bên trong). Có gói mà không có mạng: `/tts` trả 500, `/ws` không trả gì |
| `yt-dlp`, `ffmpeg` | Gọi `yt-dlp` trên PATH bằng tiến trình con; bản thân `yt-dlp` cần `ffmpeg` để tách âm thanh | — | Bước 1 ném lỗi |

`requirements.txt` có 18 dòng không phải chú thích. Đếm theo tên import trong 11 file `.py` của thư mục, 7 gói **không được import ở đâu**: `ffmpeg-python`, `deepfilternet`, `numpy`, `scipy`, `librosa`, `aiofiles`, `onnxruntime-gpu`. Có thể vài gói trong số đó được thư viện khác kéo theo; người viết không kiểm. `yt-dlp` cũng không được import, nhưng được dùng dưới dạng lệnh. File ghi chú phải chọn **một** trong hai: `onnxruntime-gpu` (dòng đang bật) hoặc `onnxruntime` (dòng CPU đang bị chú thích).

- **DeepFilterNet: [THIẾU].** Gói có trong `requirements.txt` và có khoá `deepfilternet` trong `VRAMManager.VRAM_REQUIREMENTS`, nhưng không có call-site nào.
- `VRAMManager.VRAM_REQUIREMENTS` có 10 mục. Đây là hằng số cấu hình, không phải số đo. Mục `xtts` không có code nào dùng. Đường ống chỉ dùng mục `whisper_large_v3_turbo`, qua `VRAMManager.can_allocate`.

## 6. Ai gọi dịch vụ **[THIẾU]**

Không có gì trong LIVA gọi hay khởi động dịch vụ này.

- Người viết tìm `8765`, `liva-voice`, `liva_voice`, `liva_api` trong `liva-native-core/src`, `liva-desktop/src-tauri/src`, `liva-ui/src`, `crates/`, `scripts/`, `.github/`, `package.json` gốc, `liva-ui/package.json` và `liva-desktop/src-tauri/tauri.conf.json`. Bỏ qua các chuỗi số trong dữ liệu test tình cờ chứa `8765` (số điện thoại, số tài khoản mẫu), chỉ có một kết quả: chú thích đầu file `liva-native-core/src/tts/normalizer.rs:6-12`. Chú thích này nói module Rust là bản chuyển ngữ của `vietnamese_normalizer.py` và cố ý sửa lỗi của nó, ví dụ bản Python đọc `1.000` như số thập phân. Đọc `VietnameseNormalizer._normalize_numbers` xác nhận điều đó: hàm con `replace_decimal` áp regex `(\d+)\.(\d+)`, nên `1.000` thành "một phẩy không không không".
- Lõi dùng bản Rust (`liva-native-core/src/tts/normalizer.rs#normalize`), được gọi từ `liva-native-core/src/tts/mod.rs#TtsManager::synthesis_plan`. Lõi không gọi Python.
- Màn hình giọng nói của dashboard gửi lệnh lõi qua IPC, không dùng HTTP: `voice:list_vieneu_voices` trong `liva-ui/src/components/dashboard/VoiceManagementView.vue#refreshVieneu`, cùng `voice:set_vieneu_voice` và `voice:tts_speak` trong cùng file.
- CSP của vỏ desktop chỉ cho `connect-src` tới `'self'`, `ipc:` và Vite dev server cổng 5173 (`liva-desktop/src-tauri/tauri.conf.json:51`). Kể cả khi giao diện có code gọi, webview cũng không kết nối được tới cổng 8765.
- Không script nào khởi động dịch vụ, và bộ cài không đóng gói nó.

Muốn nối dây thì cần đủ ba thứ: một client (trong lõi, hoặc trong giao diện kèm một mục `connect-src` mới), một cách khởi động dịch vụ, và sửa xong mục 4.3.

## 7. Kiểm thử

Có hai tệp unit/integration test tự động dưới `liva-voice/tests/` (tổng 33 test: 26 test trong `test_safety.py` và 7 test trong `test_api_vram.py`), chạy từ gốc repo:

```bash
python3 -m unittest discover -s liva-voice/tests -t liva-voice
```

`test_safety.py` phủ bốn hàm trong `safety.py` và lớp `YtDlpCommandTests` (chỉ cần thư viện chuẩn). `test_api_vram.py` (thêm ở `ec03190d`) kiểm `VRAMManager.release`, `is_cuda_available`/`cuda_available()`, `GPULockContext`, `GET /health` và `POST /clone` qua FastAPI `TestClient` với stub cho các gói ML nặng (`torchaudio`, `num2words`, `faster_whisper`). Không job CI nào nhắc tới `liva-voice` (tìm trong `.github/` không ra gì). Hai file `test_*.py` ở gốc `liva-voice/` vẫn là script chạy bằng `python`, không phải bộ test pytest. Các hàm `test_*` của chúng nhận tham số mà không có fixture tương ứng, và `pytest` không có trong `requirements.txt`.

| Script | Làm gì | Cách chạy | Ghi chú |
|---|---|---|---|
| `liva-voice/test_voices.py` | Gọi thẳng `edge-tts` cho 7 giọng trong `FEMALE_VOICES`, ghi `workspace/voice_samples/sample_<id>.mp3` | `cd liva-voice; python test_voices.py` | Không chạm dịch vụ. Cần Internet. 7 file `.mp3` đang được git theo dõi khớp với 7 mã giọng này |
| `liva-voice/test_integration.py` | 10 kiểm tra trên `/tts` và `/ws`; trả mã thoát 0 khi qua ít nhất 8 | Chạy dịch vụ với `--port 8002`, rồi `python test_integration.py` | Script gọi cứng `http://127.0.0.1:8002` và `ws://127.0.0.1:8002/ws`; docstring yêu cầu `voice_engine.py`, file không có trong repo. Chạy dịch vụ ở cổng mặc định 8765 thì cả 10 kiểm tra đều thất bại. Các kiểm tra `set_voice` chỉ xác nhận gửi được, không chờ phản hồi. Script cần `httpx` và `websockets`, nhưng hai gói này không được ghi trực tiếp trong `requirements.txt`. Kết quả ghi vào `workspace/integ_test_output/` (đã gitignore) |

Chưa có kiểm thử tự động đầu-cuối cho `/inference` hay `DELETE /voices` qua HTTP (chỉ các hàm kiểm đầu vào mà chúng gọi được test trong `test_safety.py`); `/health` và `/clone` (với stub ML) đã có test trong `test_api_vram.py` từ `ec03190d`.

## 8. Bảo mật và quyền riêng tư

- **Không xác thực.** Cả 10 route đều không có xác thực, kể cả `DELETE /voices/{voice_name}` và `/ws`. Mặc định bind `127.0.0.1` (mục 2), nên chỉ tiến trình trên cùng máy tới được, trừ khi ai đó truyền `--host 0.0.0.0`. [SECURITY.md](../../SECURITY.md) và `liva-voice/README.md` vẫn ghi mặc định cũ `0.0.0.0` (mục 9).
- **WebSocket không bị CORS chặn.** Vì không có `CORSMiddleware`, trình duyệt chặn trang web khác đọc phản hồi JSON của các route HTTP. WebSocket thì không chịu CORS, và `websocket_endpoint` không kiểm header `Origin`. Bind `127.0.0.1` không chặn được kịch bản này: một trang web mở trong trình duyệt ngay trên máy đó vẫn có thể mở `ws://127.0.0.1:8765/ws` và khiến dịch vụ gửi văn bản lên Microsoft. Suy ra từ code, chưa chạy thử.
- **`voice_name` đã được kiểm trước khi ghép đường dẫn.** `validate_voice_name` (`liva-voice/src/safety.py`) chỉ nhận 1–64 ký tự `A-Za-z0-9_-`, từ chối `.`, `..`, `/`, `\` và ký tự điều khiển. `safe_child` (cùng file) `resolve()` đường dẫn rồi từ chối kết quả nằm ngoài thư mục gốc. Hai hàm được dùng trong `delete_voice` và `run_inference` (`liva-voice/liva_api.py`) và `VoicePipeline._step5_train_tts`; `VoicePipeline.clone_voice` kiểm tên ngay từ đầu nên CLI cũng được che. Nhờ đó `DELETE /voices/%2E%2E` (xoá cả `workspace/` ở bản code trước) và `/` trong tên giọng ở `/inference` đều bị chặn bằng 400. Bằng chứng: đọc code cùng unit test của hai hàm (mục 7); chưa chạy dịch vụ đầu-cuối.
- **`reference_audio` đã bị giới hạn trong `workspace/`.** `resolve_reference_audio` (`liva-voice/src/safety.py`) ghép đường dẫn tương đối với `workspace/`, `resolve()`, rồi từ chối file nằm ngoài, không phải file, hoặc không tồn tại. `/clone` và `/inference` đều gọi nó, nên client không còn trỏ được tới file tuỳ ý trên máy chủ. Vẫn còn: API không có route tải file lên, nên file phải được đặt sẵn trong `workspace/` bằng cách khác.
- **`audio_url`: đã kiểm định dạng, chưa giới hạn đích.** `validate_audio_url` (`liva-voice/src/safety.py`) chỉ nhận `http://` hoặc `https://` có host và từ chối chuỗi bắt đầu bằng `-`. `AudioProcessor.download` gọi lại hàm này rồi chèn `--` trước URL khi chạy `yt-dlp`, nên giá trị không còn bị hiểu là tuỳ chọn. Nhưng host nào cũng qua, kể cả `127.0.0.1` hay địa chỉ mạng nội bộ (không có chống SSRF). Suy ra từ code, chưa thử khai thác.
- **Dữ liệu rời khỏi máy.** `/tts` và `/ws` gửi văn bản lên Microsoft qua `edge-tts`. `/clone` tải âm thanh từ URL bên ngoài. faster-whisper và SpeechBrain tự tải weights ở lần dùng đầu (hành vi của thư viện).
- **File ghi ra đĩa và không được dọn:**
  - `workspace/chunks/*.wav`: giọng của người trong audio nguồn, tích luỹ qua các lượt chạy;
  - `workspace/models/<voice>/raw/*.wav` và `metadata.csv` (bản chép lời);
  - `./models/active/`, `pretrained_models/`;
  - mỗi lần gọi `/inference` để lại một file WAV tạm (`tempfile.NamedTemporaryFile(..., delete=False)`).
- **Có thể vô tình commit dữ liệu.** `.gitignore` đã loại `*.wav` và `*.pth`. Nhưng `git check-ignore` cho thấy `workspace/models/<voice>/metadata.csv`, `pretrained_models/` và `models/active/*_config.json` **không** bị loại, nên bản chép lời và weights tải về có thể lọt vào commit.
- **Không có bước xác nhận đồng ý.** Code nhân bản giọng từ bất kỳ URL nào mà không hỏi sự đồng ý của người sở hữu giọng.
- **Cài gói lúc chạy và lộ văn bản ra log.** Gói `num2words` có thể được tự cài khi khởi động (mục 2). Pipeline in 40 ký tự đầu của mỗi bản chép lời ra stdout.

## 9. Hạn chế đã biết

- **[THIẾU]** nối dây vào LIVA: không có call-site và không có cách khởi động tự động (mục 6).
- **[THIẾU]** DeepFilterNet và mục `xtts` trong bảng VRAM: có khai báo nhưng không có code dùng (mục 5).
- Phía API không đặt được thư mục GPT-SoVITS. Tên script chưa được đối chiếu với GPT-SoVITS thượng nguồn (mục 4.2).
- `completed` không đồng nghĩa với có model; `sample_path` có thể trỏ tới file không tồn tại (mục 4.3).
- Các bước nặng (Silero VAD, Whisper, SpeechBrain) gọi hàm đồng bộ ngay trong coroutine. Khi một lượt nhân bản đang chạy, event loop bị chặn, và các route khác chờ theo.
- Khi không truyền `reference_audio`, `/inference` dùng file WAV đầu tiên trong `workspace/chunks`. File đó không gắn với `voice_name` được yêu cầu.
- Trạng thái tác vụ chỉ nằm trong bộ nhớ và không được dọn (mục 3).
- 7 trong 18 dòng của `requirements.txt` không được import (mục 5). `test_integration.py` nhắm vào cổng 8002 thay vì 8765 (mục 7).
- Rủi ro bảo mật và quyền riêng tư còn lại ở mục 8: không xác thực, `/ws` mở cho trang web trên cùng máy, không chống SSRF ở `audio_url`, không có bước xác nhận đồng ý.
- Đã sửa ở `e0cd2dc3`, không còn là hạn chế: bind mặc định `0.0.0.0`, `voice_name` thoát khỏi `workspace/models`, `reference_audio` tuỳ ý, `audio_url` bị `yt-dlp` hiểu là tuỳ chọn.
- Đã sửa ở `ec03190d`, không còn là hạn chế: lỗi `VRAMManager._debug` trong `VRAMManager.release`, rò `VRAMManager.gpu_lock` trong `GPULockContext.__aexit__`, và lỗi 500 JSON / truthy `@property` của `VRAMManager.is_cuda_available` ở `GET /health` và `VoicePipeline`.
- Tài liệu ngoài phạm vi việc này chưa theo kịp: `liva-voice/README.md` và `SECURITY.md` vẫn ghi mặc định `0.0.0.0`.

## Liên quan

- [../01-kien-truc/01-tong-quan-va-tam-nhin.md](../01-kien-truc/01-tong-quan-va-tam-nhin.md): bản đồ workspace và các bề mặt mạng của LIVA
- [01-liva-native-core.md](01-liva-native-core.md#6-đường-ống-thoại): đường ống thoại thật của lõi (STT, TTS, chuẩn hoá tiếng Việt bằng Rust)
- [07-liva-desktop-src-tauri.md](07-liva-desktop-src-tauri.md): CSP của vỏ desktop
- [../03-phat-trien-van-hanh/04-kiem-thu-va-ci.md](../03-phat-trien-van-hanh/04-kiem-thu-va-ci.md): các job CI (không job nào chạy `liva-voice`)
- [../../liva-voice/README.md](../../liva-voice/README.md): hướng dẫn chạy của chính dịch vụ
- [../../SECURITY.md](../../SECURITY.md): ghi chú bảo mật về `liva-voice`
