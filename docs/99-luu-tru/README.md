---
title: "Mục lục kho lưu trữ"
updated: 2026-11-30
commit: 445e30ca
status: index
---

# Kho lưu trữ (`docs/99-luu-tru/`)

> **Mọi file trong thư mục này là ảnh chụp lịch sử, không phải nguồn sự thật.** Chúng mô tả code ở thời điểm được viết, nhiều chỗ nói về những thứ đã bị xoá (gateway Node.js, Python FastAPI cũ, cổng WebSocket 8002 đã xoá ở `f041c08` ngày 21/09/2026). Muốn biết hệ thống đang chạy thế nào thì đọc code và [bộ tài liệu đang duy trì](../README.md); muốn biết việc gì còn mở thì đọc [lộ trình](../04-ke-hoach/01-lo-trinh.md).

Một số file ở đây vẫn ghi `status: living` trong front-matter. Đó là trạng thái lúc chúng còn được duy trì; nằm trong thư mục này nghĩa là đã đóng băng, bất kể front-matter nói gì. Hai gate tài liệu (`scripts/docs-check.mjs`, `scripts/docs-citations.mjs`) bỏ qua toàn bộ thư mục, nên toạ độ trích dẫn trong các file này được phép lệch so với code hiện tại.

## 1. Nội dung

| Thư mục / file | Nội dung | Lý do lưu trữ |
|---|---|---|
| `bao-cao-lich-su/` | Báo cáo khảo sát, kiểm toán, đối chiếu tuyên bố với thực tế, nợ kỹ thuật, benchmark giọng nói và LLM, giai đoạn 07–09/2026. Gồm cả backlog cũ `05-nang-cap-toan-dien.md` (U1–U33, cập nhật lần cuối 16/08/2026) và lộ trình sửa lỗi `03-lo-trinh-sua-loi-va-nang-cap.md` (G0–G4) | Chuyển vào đây ở `d3f9598` (29/09/2026). Từ 30/11/2026 hai file backlog chỉ còn là lịch sử: từng mục đã được phân loại sang [lộ trình](../04-ke-hoach/01-lo-trinh.md) |
| `ban-ve-va-khao-sat-2026-07/` | Bản vẽ hệ thống và tài liệu hệ thống con trước khi tách workspace nhiều crate | Mô tả kiến trúc cũ, có tham chiếu tới WebSocket 8002 |
| `ke-hoach-da-hoan-thanh/` | Các kế hoạch đã đóng: di trú lõi sang Rust (`LIVA_NATIVE_MIGRATION_PLAN.md`), avatar 3D, xử lý lỗi 18/08, tích hợp Parakeet tiếng Việt, roadmap 08/2026 | Kế hoạch đã đóng; trạng thái từng mục xem trong chính file, không suy ra là đã làm xong hết |
| `kien-truc-nodejs-v29/` | Tài liệu kiến trúc thời Node.js (`liva-gateway`) và Python (`liva-ai-engine`), kể cả `AI_CONTEXT.md` đã gộp vào `AGENTS.md` | Code tương ứng đã xoá; không chạy lại |
| `thiet-ke-goc/` | Thiết kế client-server và yêu cầu ban đầu của dự án | Tư liệu nền |
| `prompts-cu/` | Mẫu prompt từng dùng để sinh mã và rà tài liệu | Không còn dùng |
| `registries-2026-07/` | Kiểm kê tài liệu và ma trận năng lực giai đoạn 07/2026, kèm dữ liệu JSON | Thay bằng front-matter `covers` và hai gate tài liệu |
| `meta-cu/` | Bản đồ code ↔ tài liệu, sổ nguồn sự thật và hướng dẫn bảo trì metadata cũ | Thay bằng [`docs/README.md`](../README.md) |
| `ai-devkit-pointers/` | File con tương thích cũ của `ai-devkit@0.47.0` | Không còn dùng |
| `quy-hoach-tai-lieu-2026-07.md` | Quy hoạch tài liệu v2 (08/2026) | Bố cục hiện hành là của [`docs/README.md`](../README.md) |
| `khao-sat-kiem-thu-va-ci-2026-07-22.md` | Khảo sát hạ tầng kiểm thử và CI đầu giai đoạn di trú | Thay bằng [Kiểm thử và CI](../03-phat-trien-van-hanh/04-kiem-thu-va-ci.md) |
| `nhiem-vu-agent-cu/` | `PROJECT.md` (danh mục tính năng F01–… theo mốc M1–M4, thêm ở `7fdd97b` ngày 20/09/2026) và `ORIGINAL_REQUEST.md` (các yêu cầu giao cho một phiên agent, bắt đầu 14/08/2026) | Chuyển khỏi gốc repo ngày 30/11/2026: sản phẩm của phiên agent, không ai duy trì, một số mục không khớp code. Vài comment trong `liva-native-core` còn trích `PROJECT.md` làm "spec" và đã được trỏ sang đường dẫn mới |
| `trinh-dien-innostart-2026-09/` | Hồ sơ trình diễn Demo Day InnoStart 16/09/2026 (tóm tắt, slide, kịch bản 5 phút, hỏi đáp 7 phút), trước đây ở `LIVA_extracted/` | Chuyển khỏi gốc repo ngày 30/11/2026: tài liệu trình diễn, không mô tả code |

## 2. Quy tắc

- **Không sửa nội dung file nào trong thư mục này**, kể cả khi thấy sai. Sửa ở tài liệu đang duy trì, hoặc ghi việc vào [lộ trình](../04-ke-hoach/01-lo-trinh.md). Ngoại lệ duy nhất là trang mục lục này.
- **Lưu trữ một tài liệu**: chuyển bằng `git mv` để giữ lịch sử, thêm một dòng vào bảng trên với ngày và lý do, sửa mọi liên kết tới nó từ tài liệu đang duy trì, rồi chạy hai gate với đúng cờ CI (xem [`docs/README.md`](../README.md) mục 5).
- Dẫn một con số từ đây sang tài liệu đang duy trì thì phải ghi ngày đo, commit, và đo lại nếu dùng làm hiện trạng.
