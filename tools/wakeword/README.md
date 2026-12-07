# Wake-word research tools

Thư mục này chứa toolchain production đã pin và hai probe tái lập để đánh giá ứng viên OSS.

- `hey_liva_prod.yaml`: cấu hình LiveKit WakeWord đang dùng để train.
- `sherpa-kws-probe/`: sidecar thử sherpa-onnx 1.13.4. Không liên kết vào native core vì
  khác ONNX Runtime ABI (API 27 so với API 17).
- `rustpotter-probe/`: probe personalized rustpotter 3.0.2; pin `half` 2.3.1 để khớp
  candle 0.2.2 của upstream.
- `work/`: model tải về, corpus, build target và report cục bộ; bị Git bỏ qua.

Personalization production cần tối thiểu 20 file trong cả hai thư mục:

- `data/wake-enrollment/positive/`: nói đúng “Hey Liva” ở nhiều tốc độ/khoảng cách;
- `data/wake-enrollment/negative/`: giọng chủ máy nói câu thường và near-miss nhưng không nói
  đúng câu gọi.

Trang `liva-ui/public/wake-word-test.html` thu cả hai lớp theo yêu cầu bấm nút. Chạy
`scripts/train-wakeword.ps1 -Action Personalize`; script fail-closed nếu thiếu một lớp.

## Ma trận corpus công khai

`public-datasets.json` ghim revision và giấy phép CC BY 4.0 của FLEURS tiếng Việt,
Speech Commands v2 và MUSAN noise. Corpus chỉ bổ sung negative speech/keyword/noise;
không thay positive hoặc hard-negative của chính chủ máy. Downloader chuẩn hóa PCM16 mono
16 kHz, loại đúng cụm `hey liva`, chống trùng SHA-256, giữ group split và ghi provenance
vào `work/public-corpus/metadata.jsonl`.

```powershell
powershell -ExecutionPolicy Bypass -File scripts/train-wakeword-matrix.ps1 -Action Doctor
powershell -ExecutionPolicy Bypass -File scripts/train-wakeword-matrix.ps1 -Action Fetch
powershell -ExecutionPolicy Bypass -File scripts/train-wakeword-matrix.ps1 -Action Prepare
powershell -ExecutionPolicy Bypass -File scripts/train-wakeword-matrix.ps1 -Action Train
powershell -ExecutionPolicy Bypass -File scripts/train-wakeword-matrix.ps1 -Action Benchmark
powershell -ExecutionPolicy Bypass -File scripts/train-wakeword-matrix.ps1 -Action Select
```

Ma trận gồm control medium, FLEURS medium, Commands medium, hybrid medium và hybrid large.
Selector chỉ ghi ứng viên thử nghiệm; nó không chép model vào `models/` và chặn promotion
khi thiếu owner hard-negative, negative môi trường dưới một giờ, recall dưới 90% hoặc
FPPH trên 1.

Hai probe là công cụ benchmark, không phải dependency runtime và không chứng minh đạt production.

Kết quả benchmark cũ nằm trong kho lưu trữ, không còn được cập nhật:
`docs/99-luu-tru/bao-cao-lich-su/wake-benchmark.md`. Gate promotion hiện hành là mã trong
`scripts/select-wake-candidate.mjs` (recall chủ máy ≥ 0,9, FPPH ≤ 1, negative môi trường
≥ 1 giờ, có owner hard-negative).

## Artifact đang dùng

- Core nạp mặc định `models/wake_liva_en_v3.onnx` với ngưỡng 0,58 khi
  `LIVA_WAKE_MODE=trained_model` hoặc `hybrid` và `LIVA_WAKE_MODEL_PATHS` để trống
  (`liva-native-core/src/wake.rs`, hằng `DEFAULT_PROBE_MODEL` và `DEFAULT_WAKE_THRESHOLD`).
  `LIVA_WAKE_MODE` mặc định là `off`.
- Trước khi nạp, core so SHA-256 của file với `data/models-manifest.json`. Manifest được
  nhúng vào binary lúc build (`liva-native-core/src/artifact_trust.rs`, `include_str!`),
  nên muốn đổi artifact mặc định phải: chép file vào `models/`, cập nhật hash trong
  manifest, sửa `DEFAULT_PROBE_MODEL` nếu đổi tên, rồi build lại. File lệch hash bị từ chối.
- Artifact tự train không có URL tải trong manifest; xem [models/README.md](../../models/README.md).

## Lệnh npm liên quan

```powershell
npm run wake:train:check       # node scripts/wake-training-check.mjs
npm run wake:train             # scripts/train-wakeword.ps1 -Action Train
npm run test:wake-training     # test của script train
npm run test:wake-enrollment   # test của bước chuẩn bị enrollment
```

`npm run wake:benchmark` chạy `cargo run -p liva-native-core --bin wakeword_benchmark`
(bin khai báo trong `liva-native-core/Cargo.toml`). Truyền tham số sau `--`, ví dụ:

```powershell
npm run wake:benchmark -- --model models/wake_lyra_best_medium.onnx --threshold 0.85 --positive <thư mục positive> --negative <thư mục negative> --report report.json
```

Mặc định gate là recall ≥ 0,90, FPPH ≤ 1 và negative ≥ 1 giờ; chạy `-- --help` để xem đủ tham số.
