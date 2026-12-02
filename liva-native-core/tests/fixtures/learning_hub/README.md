# Fixture của `learning_hub` (N28)

Các file `.txt` là kết quả mẫu của hai tool MCP chỉ đọc, **dựng tay** theo đúng
dạng đọc được từ mã nguồn hai server (không phải đầu ra thật; số liệu và nội
dung là bịa để test). Qua MCP cả hai tool chỉ trả văn bản (`text(...)`), không có JSON.

- `sirius_deadlines.txt`, `sirius_deadlines_clear.txt`: dạng của
  `renderDeadlines` và `renderRow` trong `~/.smart-drive/mcp/sirius-mcp/src/deadlines.ts`
  (tiêu đề `## Quá hạn: N mục…`, `## Khẩn cấp, dưới 24 giờ: N mục`, dòng mục
  `- [P?] nhãn (file:dòng), …`). Dạng "overdue" có thêm các dòng đếm theo bảng `- file: n`.
- `vega_due.txt`: dạng của tool `vega_due` trong
  `~/.smart-drive/mcp/vega-mcp/src/index.ts` (các dòng `Queue items` và `{id}. [id] [Trạng thái] mặt trước (Hook: …)`)
  và dòng tóm tắt `- Total in queue: N (A overdue, B due today, C new)` của
  `getDueQueue` trong `scheduler.ts`. Dòng `7-day forecast` là phần
  tóm tắt phụ, bộ phân tích bỏ qua; nội dung dòng đó trong fixture là phỏng đoán.

- `sirius_today.txt`, `sirius_today_empty.txt`: dạng của `runToday` trong
  `~/.smart-drive/mcp/sirius-mcp/src/today.ts` (dòng `# Hôm nay (…)`, mục
  `## Lịch theo tuần mẫu` với dòng `- Chính:`/`- Phụ:`, mục `## Hôm nay đã học`).
  Dựng tay từ mã nguồn, không phải đầu ra thật. Dòng đầu là chú thích, bộ phân
  tích bỏ qua mọi dòng trước `# Hôm nay`.

Server đổi định dạng thì cập nhật fixture cùng bộ phân tích.
