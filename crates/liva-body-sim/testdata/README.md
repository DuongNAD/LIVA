# Dữ liệu mẫu cho `liva-sim` (`M15-B3`)

- `sample_reply.wav`: đoạn âm thanh tổng hợp thuần bằng hàm `synthesize_demo_reply_wav()` trong `src/wav.rs` (`24 kHz`, mono, PCM `i16 LE`, `1.2 s` = `28 800` mẫu, gồm 3 âm tiết sóng sin hoà âm, hoàn toàn tự tạo, không bản quyền).
- `sample_reply.visemes.json`: timeline khẩu hình (`nil`, `aa`, `oh`, `ee`) đồng bộ mốc thời gian với 3 âm tiết của `sample_reply.wav`.
