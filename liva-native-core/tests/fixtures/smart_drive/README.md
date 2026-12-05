# Fixture của `smart_drive` (N29)

Các file `.json` là kết quả mẫu của tool MCP chỉ đọc `ssd_search`, **dựng tay**
theo đúng dạng đọc được trong `~/Documents/tool/smart-drive-os/smart_drive/mcp/server.py`
(hàm `handle_ssd_search`; MCP gói JSON gọn đó vào một khối `text`). Không phải
đầu ra thật: đường dẫn, kích thước và số đếm là bịa để test.

- `ssd_search.json`: chế độ `compact` (mặc định), mỗi mục `{"path","size","cat"}`,
  các khoá `total_count`, `returned`, `has_more`, `next_offset`, `elapsed_ms`,
  `truncated_to_token_limit`. Có 7 mục (nhiều hơn `limit` 5 để test cắt), một mục
  kích thước 0, một mục thiếu `size` và `cat`.
- `ssd_search_empty.json`: không khớp (`matches` rỗng).
- `ssd_search_error.json`: dạng khi chưa có cơ sở dữ liệu tìm kiếm (thêm khoá
  `error`, có đường dẫn trong thông báo; test kiểm đường dẫn đó không lọt ra).

Các file thêm sau (cũng dựng tay theo `handle_ssd_*` trong `server.py`, số liệu
bịa): `ssd_status.json`, `ssd_audit.json`, `ssd_find_duplicates.json` (tool đọc);
`ssd_clean_dry_run.json` / `ssd_clean_applied.json` (`dry_run` true/false);
`ssd_organize_dry_run.json` / `ssd_organize_applied.json` (`status` `dry_run` /
`applied`). Đường dẫn `/bia/gia` không có thật.

Server đổi định dạng thì cập nhật fixture cùng bộ phân tích.
