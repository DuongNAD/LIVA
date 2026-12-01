# Bộ khung mẫu cố định Body Link v1 (`testdata`)

Thư mục này chứa **26 cặp tệp mẫu** (`<tên>.bin` + `<tên>.json`) dùng chung để kiểm chứng nhất quán giữa codec Rust (`crates/liva-body-link`) và các client/test TypeScript sau này:

- **17 mẫu hợp lệ (`valid_*.json` / `valid_*.bin`):** bao phủ đủ toàn bộ 17 loại gói trong đặc tả Body Link v1 (`MIC_IN`, `SPEAKER_OUT`, `FLUSH`, `ACK_PLAYING`, `VISEME`, `HELLO`, `HELLO_ACK`, `PING`, `PONG`, `ERROR`, `PAIR_START`, `PAIR_CHALLENGE`, `PAIR_CONFIRM`, `PAIR_RESULT`, `STATE`, `PRESENCE`, `MCP_MESSAGE`).
- **9 mẫu lỗi (`invalid_*.json` / `invalid_*.bin`):** bao phủ các ca bắt buộc từ chối (`invalid_truncated_header`, `invalid_truncated_payload`, `invalid_version`, `invalid_flags`, `invalid_opcode`, `invalid_reserved_opcode_0x05`, `invalid_length_over_max`, `invalid_flush_length`, `invalid_odd_pcm_length`).

## Quy ước tệp `.json`

- `valid == true`: gồm `name`, `valid`, `seq_id`, `frame_type`, và `message` (khớp `BodyLinkMessage`). Bên kiểm tra phải mã hoá lại đúng từng byte bằng tệp `.bin` và giải mã `.bin` ra đúng cấu trúc JSON.
- `valid == false`: gồm `name`, `valid`, `expected_error`, `preserve_buffer`, và `hex`. Bên kiểm tra nạp `.bin` vào bộ giải mã và khẳng định trả đúng mã/nhánh lỗi (hoặc `Ok(None)` với `preserve_buffer == true` nếu khung cụt).
