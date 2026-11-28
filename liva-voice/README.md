# liva-voice — Voice Cloning Pipeline

> Clone giọng nói từ URL audio bằng GPT-SoVITS

Dịch vụ Python riêng, chạy tay. Không thuộc Cargo workspace, không nằm trong bộ cài
desktop, và lõi `liva-native-core` lẫn `liva-ui` đều không gọi tới nó. Đây cũng không
phải backend Python cũ (`liva-ai-engine`/`liva-gateway`) đã bị xoá.

## Features

- **Nạp model tuần tự** để giới hạn VRAM: `src/vram_manager.py` giữ một bảng ngân sách
  VRAM cho từng model (ví dụ GPT-SoVITS 1500 MB). Đây là hằng số cấu hình, không phải số
  đo.
- **Tiếng Việt**: chuẩn hoá số và ký hiệu bằng `num2words` (`src/vietnamese_normalizer.py`).
- **Lọc ảo giác Whisper**: `src/hallucination_filter.py`.
- **Speaker Verification**: lọc đoạn không đúng giọng bằng SpeechBrain ECAPA-TDNN
  (`src/speaker_verifier.py`), chỉ chạy khi có audio tham chiếu và không truyền
  `--no-verify`.

## Architecture

Các bước trong `src/voice_pipeline.py` (`VoicePipeline.clone_voice`):

```
┌─────────────────────────────────────────────────────────────┐
│                    liva-voice pipeline                       │
├─────────────────────────────────────────────────────────────┤
│  1. Audio Prep    → yt-dlp + resample 16 kHz + Silero VAD   │
│  2. Verify        → SpeechBrain ECAPA-TDNN (tuỳ chọn)       │
│  3. STT           → Faster-Whisper (anti-hallucination)     │
│  4. Normalize     → VietnameseNormalizer (num2words)        │
│  5. Train         → GPT-SoVITS (checkout bên ngoài)         │
│  6. Validate      → Generate sample                         │
└─────────────────────────────────────────────────────────────┘
```

`deepfilternet` có trong `requirements.txt` và trong bảng VRAM, nhưng hiện không có
bước nào trong pipeline gọi DeepFilterNet.

**GPT-SoVITS không có trong `requirements.txt`.** `src/gpt_sovits_core.py` chạy các
script training của một bản checkout GPT-SoVITS riêng; truyền thư mục đó bằng
`--gpt-dir`, nếu không script sẽ tự dò ở các vị trí mặc định.

## Quick Start

```bash
# Install dependencies (chọn onnxruntime-gpu hoặc onnxruntime trong requirements.txt)
pip install -r requirements.txt

# Clone a voice
python liva_voice.py --url "https://youtube.com/..." --name "my_voice"

# With reference audio (bật speaker verification)
python liva_voice.py --url "..." --name "my_voice" --reference "ref.wav"

# Chỉ định thư mục GPT-SoVITS, bỏ speaker verification
python liva_voice.py --url "..." --name "my_voice" --gpt-dir "D:/GPT-SoVITS" --no-verify
```

Các tuỳ chọn khác: `--workspace` (mặc định `./workspace`), `--debug`.

## HTTP API (`liva_api.py`)

```bash
python liva_api.py                     # mặc định --host 0.0.0.0 --port 8765
python liva_api.py --host 127.0.0.1    # chỉ nhận kết nối từ máy này
```

- Mặc định server lắng nghe trên **mọi network interface** (`0.0.0.0`) và **không có xác
  thực**, kể cả endpoint xoá giọng. Nên chạy với `--host 127.0.0.1` nếu không cần truy cập
  từ máy khác. Xem [SECURITY.md](../SECURITY.md).
- Endpoint: `GET /`, `GET /health`, `POST /clone`, `GET /status/{task_id}`,
  `GET /result/{task_id}`, `GET /voices`, `DELETE /voices/{voice_name}`,
  `POST /inference`, `POST /tts`, WebSocket `/ws`.
- `POST /tts` dùng `edge-tts`, tức **gửi văn bản lên dịch vụ đọc trực tuyến của
  Microsoft** — endpoint này cần Internet và không chạy cục bộ.

## API Usage

```python
from src.voice_pipeline import VoicePipeline

pipeline = VoicePipeline()
result = await pipeline.clone_voice(
    audio_url="https://youtube.com/...",
    voice_name="my_voice",
    reference_audio="reference.wav"  # Optional
)

print(result.status, result.model_path, result.sample_path)
# result là CloneResult: status ("success" | "error"), model_path, sample_path, stats, error
```

## Requirements

- Python 3.10+
- Khuyến nghị GPU NVIDIA có CUDA. Faster-Whisper tự chuyển sang CPU khi không có CUDA
  (`src/voice_pipeline.py`); `requirements.txt` mặc định cài `onnxruntime-gpu`, máy không có
  GPU NVIDIA thì đổi sang dòng `onnxruntime`.
- ffmpeg
- Một bản checkout GPT-SoVITS (bước train)

## License

MIT
