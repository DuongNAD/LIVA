# `liva-cup-bridge`

Tiến trình cầu nối chạy trên Raspberry Pi (cốc Lyra), tách ranh giới mạng theo `QD-CUP-CLIENT`:

1. **Chiều ra mạng (Pi -> LIVA `:9443`):** kết nối TLS 1.3 mTLS ghim vân tay SHA-256 (`ServerCertPolicy::Pinned`), ghép đôi SPAKE2 hai vòng với mã 6 số, tự nối lại theo backoff mũ.
2. **Chiều nội bộ (`127.0.0.1:9444`):**
   - Phục vụ bundle web cốc (`--web-dir`), chặn path traversal / symlink thoát gốc / dotfile (`403`), từ chối khởi động nếu `--state-dir` hay `--session-token-file` nằm trong `--web-dir`, streaming tệp tĩnh giới hạn đọc đồng thời (`64 KiB` chunk, `cup.html` trần `1 MiB`), và chèn `<meta name="liva-cup-token" content="<hex>">` vào `cup.html`.
   - Mở WebSocket `/ws` chỉ trên loopback với xác thực `Sec-WebSocket-Protocol: liva-cup-v1, liva-token.<hex>` (server chỉ trả lại `liva-cup-v1`) hoặc `Authorization: Bearer <hex>` (cho CLI/test). Chỉ nhận `Origin` từ `http://127.0.0.1:<port>` hoặc `http://localhost:<port>`.
3. **Lưu trữ khoá trên Pi (`0600`):** Vì Raspberry Pi OS Lite chưa có TPM / OS keystore phần cứng mặc định, `cup_identity.json`, `paired_server.json`, và `--session-token-file` được ghi nguyên tử vào tệp quyền `0600` (không đổi quyền thư mục cha có sẵn). Có thể bọc sau trait `liva_body_link::KeyStore` khi thiết bị có keystore phần cứng.
4. **Systemd mẫu:** `deploy/cup/liva-cup-bridge.service` (từ gốc repo, tương đương `../../deploy/cup/liva-cup-bridge.service`).

## Giới hạn bảo mật bản 1

- **Tiến trình cục bộ cùng máy Pi:** Bất kỳ tiến trình cục bộ nào chạy cùng máy có quyền truy cập `http://127.0.0.1:9444/cup.html` đều có thể đọc `<meta name="liva-cup-token">` và mở WebSocket `/ws` để ghép đôi hoặc điều khiển cầu nối. Bản 1 chấp nhận giới hạn này vì cốc Raspberry Pi là thiết bị đơn người dùng; các bản sau có thể tách sang Unix domain socket kèm kiểm tra UID (`SO_PEERCRED`).
