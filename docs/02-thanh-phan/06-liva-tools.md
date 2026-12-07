---
title: "Crate liva-tools: CLI chẩn đoán, benchmark và đánh giá"
updated: 2026-12-07
commit: 82db7cab
stale-ok: a1847b4a
status: living
covers:
  - crates/liva-tools/Cargo.toml
  - crates/liva-tools/src/main.rs
  - liva-native-core/Cargo.toml
---

# Crate liva-tools: CLI chẩn đoán, benchmark và đánh giá

`crates/liva-tools` build ra một binary `liva-tools` gom các lệnh thăm dò, đo hiệu năng, kiểm tra môi trường và đánh giá của lõi vào một CLI dùng `clap`. Tài liệu này liệt kê đúng các lệnh có trong `crates/liva-tools/src/main.rs` tại commit `2772cf35` và nói rõ mỗi lệnh thực sự kiểm cái gì. Lưu ý: `liva-tools` không thay thế hết các binary cũ trong `liva-native-core/src/bin/` (xem mục 4).

## 1. Cách chạy

```powershell
cargo run -p liva-tools -- <lệnh> [tham số]
cargo run -p liva-tools -- --help
```

Crate là thành viên workspace và phụ thuộc trực tiếp `liva-native-core`, `liva-storage`, `liva-llm`, `ort`, `clap 4.5` (`crates/liva-tools/Cargo.toml:8-21`). Log theo `RUST_LOG`, mặc định `info` (`crates/liva-tools/src/main.rs#main`).

## 2. Cây lệnh

Bốn nhóm lệnh cấp một (`crates/liva-tools/src/main.rs#Commands`):

```
liva-tools
├── probe                 thăm dò từng thành phần            (ProbeTarget)
│   ├── db                PRAGMA journal_mode + SELECT 1 + 1
│   ├── onnx --model      in tensor vào/ra của một file ONNX
│   ├── wakeword          chấm điểm wake-word trên WAV hoặc âm câm
│   ├── gtcrn             khử ồn GTCRN, so RMS trước/sau
│   ├── stt               Parakeet tiếng Việt trên một đoạn WAV
│   ├── tts               khởi tạo thiết bị phát TTS
│   ├── router            phân loại độ khó câu lệnh (heuristic)
│   ├── os                status | memory | uptime
│   └── vision            chụp khung giả lập + tự so sánh vùng
├── bench [đích]          đo độ trễ/thông lượng                (BenchTarget)
│   └── ttft | wer | rag | fact_trie | voice | wakeword | router
├── doctor                kiểm tra trước khi chạy (5 mục)       (DoctorArgs)
└── eval [đích]           đánh giá                              (EvalTarget)
    └── tool_calling | recall | retrieval | stress | vietnamese
```

## 3. Chi tiết từng nhóm

### 3.1. `probe`

Định nghĩa ở `crates/liva-tools/src/main.rs#ProbeTarget`, xử lý ở `crates/liva-tools/src/main.rs#run_probe`.

| Lệnh | Thực sự làm gì |
|---|---|
| `probe db [--path]` | Mở pool SQLite (không có `--path` thì dùng pool **in-memory**), in `journal_mode`, chạy `SELECT 1 + 1`. Không đếm bảng, không đo WAL, không kiểm `sqlite-vec`. |
| `probe onnx --model <file>` | Nạp file bằng `ort` và in tên + kiểu của từng input/output. |
| `probe wakeword [--model] [--clip]` | Mặc định tìm `models/hey_liva_v3.onnx`; thiếu file thì in "simulation mode" và thoát. |
| `probe gtcrn [--clip] [--out]` | Chạy `GtcrnDenoiser` trên WAV hoặc sóng sin tổng hợp, in RMS vào/ra và thời gian. |
| `probe stt [--model] [--vocab] [--clip]` | Nạp `models/parakeet_vi.onnx` + `parakeet_vi_vocab.json` và gọi `transcribe` trên cả đoạn âm thanh (không streaming). Thiếu model thì chỉ khởi tạo `SttManager` giả. |
| `probe tts [--text] [--out]` | Chỉ khởi tạo `TtsAudioPlayer`; **không** tổng hợp giọng và không ghi file. |
| `probe router [--prompt]` | Gọi `phan_loai_do_kho` không kèm embedder, nên chỉ chạy tầng cắt ngắn và tầng heuristic (`liva-native-core/src/agent/graph/complexity.rs#phan_loai_do_kho_with_embedder`). |
| `probe os [--action]` | `status` (uptime, RAM tổng/trống), `memory` (working set, commit), `uptime` (`crates/liva-tools/src/main.rs#OsProbeAction`). Không đọc âm lượng. |
| `probe vision [-w] [--height]` | Chụp từ `MockScreenCapturer` rồi so một vùng với chính nó; không chụp màn hình thật. |

### 3.2. `bench`

`bench` không kèm đích chạy lần lượt `ttft`, `rag`, `fact_trie`, `voice`, `wakeword`, `router` (`crates/liva-tools/src/main.rs#run_bench`); `wer` chỉ chạy khi gọi riêng. Xử lý ở `crates/liva-tools/src/main.rs#execute_bench_target`.

| Đích | Ghi chú |
|---|---|
| `ttft [--live] [--iterations] [--out-jsonl]` | Không có `--live`, hoặc không tìm thấy router GGUF đã cấu hình, thì chạy chế độ dry-run qua hàng đợi actor, **không** đo model thật. Có `--live` thì đọc `LIVA_LLM_N_CTX` (mặc định 4096) và `LIVA_LLM_N_GPU_LAYERS` (mặc định 0 trong lệnh này). |
| `wer [--corpus-dir]` | Word Error Rate trên thư mục dữ liệu nhận dạng giọng nói. |
| `rag` | Độ trễ truy xuất trên đồ thị CSR tổng hợp 500 nút dựng trong bộ nhớ, không phải DB thật. |
| `fact_trie` | Độ trễ tra tiền tố của `liva_storage::FactTrie`. |
| `voice [--rounds]` | Dựng AEC3, khử ồn, VAD và turn gate từ `models/nemotron-asr` + biến môi trường, đẩy âm thanh tổng hợp qua. |
| `wakeword`, `router` | Thông lượng/độ trễ của wake detector và cổng phân loại độ khó (heuristic, không embedder). |

Không có benchmark ghi SQLite qua `DbActor`.

### 3.3. `doctor`

`crates/liva-tools/src/main.rs#run_doctor` chạy đúng năm mục:

1. RAM trống ≥ `--min-ram-gb` (mặc định 4.0); đây là mục duy nhất làm lệnh thoát lỗi.
2. Tạo pool SQLite in-memory và chạy `SELECT 1`.
3. Mã hoá rồi giải mã một chuỗi bằng `EncryptionEngine` (AES-256-GCM) với khoá thử cố định.
4. Router GGUF theo `data/liva-config.json` có tồn tại không, cộng ba file phụ `parakeet_vi.onnx`, `silero_vad_v6.onnx`, `smart_turn_v3.2_cpu.onnx` trong `models/` hoặc thư mục model dự phòng. Chỉ kiểm sự tồn tại, không băm SHA-256.
5. Tìm `llama-server` trong thư mục hiện tại và `PATH`.

Không kiểm CUDA/VRAM. Cờ `--check-models` được khai báo nhưng không được đọc ở đâu (`crates/liva-tools/src/main.rs#DoctorArgs`). Để kiểm model theo manifest, dùng `npm run doctor` (xem [tài liệu mô hình AI](../03-phat-trien-van-hanh/02-mo-hinh-ai-va-tai-nguyen.md)).

### 3.4. `eval`

`eval` không kèm đích chạy `recall`, `retrieval`, `stress`, `tool_calling`, `vietnamese` (`crates/liva-tools/src/main.rs#run_eval`). Các đích nhận tham số riêng: `tool_calling --dataset`, `recall --suite` (alias `liva`), `retrieval --queries`, `stress --rounds`, `vietnamese --out-markdown` (alias `vi`) (`crates/liva-tools/src/main.rs#EvalTarget`). Lưu ý: đích `vietnamese` gọi `liva-native-core/src/eval/vietnamese_suite.rs#run_vietnamese_evaluation_suite`, chỉ chấm bộ định tuyến mẫu `DeterministicToolRouter` trên các ca sinh theo khuôn (không chấm đường xử lý thật của lõi hay model GGUF cục bộ); riêng `eval retrieval` được đánh dấu rõ là kiểm khói đồ chơi dùng bảng tạm `knowledge_items` + `LIKE` trên 5 câu tiếng Anh, **không** đo `vec_idx` thật (để đo mốc truy hồi bộ nhớ tiếng Việt thật của K50, dùng `cargo test -p liva-native-core --test harness memory_eval -- --nocapture`, mã ở `liva-native-core/tests/memory_eval.rs`).

## 4. Quan hệ với `liva-native-core/src/bin/`

Thư mục `liva-native-core/src/bin/` vẫn còn 29 file (`verify_round2.rs`, `voice_stress.rs`, `wakeword_benchmark.rs`, `onnx_probe.rs`…). Vì `liva-native-core` đặt `autobins = false` (`liva-native-core/Cargo.toml:8`) và chỉ khai báo sáu `[[bin]]` — `liva-native-core`, `ttft_bench`, `kv_snapshot_probe` (thêm ở N27a, `5a02bc40`: công cụ đo chụp KV so với warm-up lại persona), `wer_bench`, `token_count` (thêm ở N32, `4d8324cc`: công cụ đo token/từ trên từ vựng GGUF) và `smart_turn_eval` (thêm ở N34, `99b1d44e`: công cụ đo Smart Turn v3 trên tập kiểm tiếng Việt) (`liva-native-core/Cargo.toml:126-148`) — 24 file còn lại **không được build** (29 file trong thư mục, trừ năm file có khai báo). **[THIẾU]**: các lệnh dạng `.\target\debug\verify_round2.exe` không còn tạo ra được; phần lớn chức năng thăm dò tương ứng nay nằm trong `liva-tools`.

## 5. Hạn chế đã biết

- `npm run wake:benchmark` gọi `cargo run -p liva-native-core --bin wakeword_benchmark` (`package.json:48`) nhưng bin này không được khai báo, nên lệnh không chạy được.
- `probe wakeword` mặc định tìm `models/hey_liva_v3.onnx`, file không có trong `data/models-manifest.json` (manifest dùng `models/wake_liva_en_v3.onnx`), nên mặc định lệnh rơi vào "simulation mode".
- `probe tts` và `probe vision` chỉ kiểm khởi tạo/đường mã, không kiểm đầu ra thật.
- `bench ttft` mặc định là dry-run; kết quả không phản ánh tốc độ model nếu thiếu `--live`.
- Crate không có test riêng trong CI; các test parse CLI và `test_doctor_execution` nằm trong `crates/liva-tools/src/main.rs` và chỉ chạy khi gọi `cargo test -p liva-tools`.

## Liên quan

- [01-liva-native-core.md](01-liva-native-core.md) — các module lõi mà CLI gọi vào
- [../03-phat-trien-van-hanh/02-mo-hinh-ai-va-tai-nguyen.md](../03-phat-trien-van-hanh/02-mo-hinh-ai-va-tai-nguyen.md) — `npm run doctor` và manifest model
- [../03-phat-trien-van-hanh/04-kiem-thu-va-ci.md](../03-phat-trien-van-hanh/04-kiem-thu-va-ci.md) — các bộ test và job CI
