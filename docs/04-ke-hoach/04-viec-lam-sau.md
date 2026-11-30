---
title: "Việc làm sau (ghi lại cuối ngày 30/11/2026)"
updated: 2026-11-30
commit: 750d3e1d
status: living
---

# Việc làm sau

Danh sách những việc đã bàn hoặc đã soạn trong phiên làm việc ngày 30/11/2026 nhưng **chưa làm**, để làm sau. Việc nào đã có hàng trong [lộ trình](./01-lo-trinh.md) thì chỉ ghi số hiệu, chi tiết và điều kiện nghiệm thu nằm ở đó; việc nào chưa có hàng thì ghi đủ ở đây. Làm xong một mục thì xoá nó khỏi file này (và chuyển hàng lộ trình tương ứng sang §4 như thường lệ).

Lúc ghi, việc tài liệu D3 đang chạy trong bộ điều phối: nó đối chiếu các tài liệu lỗi thời và thêm vào lộ trình N22 (sổ báo cáo của Lyra, mốc 2) và N23–N27 (các đề xuất của [đối chiếu harness bên ngoài](./03-doi-chieu-harness-ben-ngoai.md)). Nếu D3 chưa vào `liva-body` khi bạn đọc file này, xem `node scripts/orch/orch.mjs status`.

## 1. Cần chủ dự án làm hoặc quyết định

| # | Việc | Vì sao | Xong khi |
|---|---|---|---|
| 1.1 | Dựng worker Windows cho OxideSwarm theo mục "Cổng Windows qua OxideSwarm" trong `scripts/orch/README.md`, rồi thêm `ORCH_OXIDESWARM_BIN`, `ORCH_OXIDESWARM_MASTER`, `ORCH_WIN_GATE=1` vào `.orch/.env` | Code chỉ có trên Windows (`crates/liva-cua`, các nhánh `cfg(windows)`) hiện chỉ được kiểm ở CI. Nhóm cổng `rust-win` đã nối sẵn, chưa chạy thật lần nào | `oxideswarm workers --json` thấy worker `os:windows` + `feat:workspaces` + `tool:cargo`; một lần `orch gates <việc>` có nhóm `rust-win` không phải `unavailable`; ghi thời gian build nguội và ấm |
| 1.2 | Quyết định commit bộ điều phối `scripts/orch/` cùng hai thay đổi đi kèm ở `.gitignore` (dòng `/.orch/`) và `package.json` (script `orch`, `test:orch`) | Hiện cả thư mục chưa được theo dõi bởi git; mất máy là mất công cụ | Có commit, hoặc quyết định giữ ngoài repo |
| 1.3 | **Một phần đã xong (30/11/2026):** trên macOS, bản debug ở `05257689`, model gemma-4-E4B tải về SSD `/Volumes/KINGSTON/01_AI_Models/liva-llm/` (kiểm SHA-256 với manifest), `node scripts/e2e-gateway-ci.mjs --bin target/debug/liva-native-core` đạt **10/10**, trả lời thật "4", `prompt_tokens` 1 198, cả lượt chạy 21,4 giây. **Còn lại:** chạy trên Windows, bản release (đường duy nhất `vision:ask` chạy được), và ghi số đo `llm turn` (token dùng lại, `prefill_ms`) qua nhiều lượt | Đường chính thực tế là Windows; GitNexus báo rủi ro HIGH/CRITICAL cho các đợt merge | 10/10 trên Windows release, có số đo `llm turn` |
| 1.4 | Mở PR `liva-body` → `main` để chạy DAG CI | Đây là nghiệm thu của N1; fix-ci-red và bản sửa test Windows (T5) đã vào `liva-body` nhưng chưa có lần chạy CI nào trên chúng | Lần chạy `test.yml` có cả 4 job `success` (xem hàng N1) |
| 1.5 | Chốt chính sách đẩy tin của sổ báo cáo (N22): loại tin nào được đẩy qua Telegram, giờ yên lặng | N22a đang dùng mặc định do người điều phối đặt: chỉ `important`/`urgent`, 22:00–07:00 chỉ `urgent`, tối đa 6 tin mỗi giờ, chỉ đẩy tiêu đề | Ghi quyết định vào hàng N22 |
| 1.6 | N21: thử Cua Driver trên máy có giao diện thật | Cần cài script tải từ mạng; chủ dự án duyệt trước | Xem hàng N21 |

## 2. Việc giao được cho bộ điều phối (không cần chủ dự án)

| # | Việc | Ghi chú |
|---|---|---|
| 2.1 | **N22b — màn hình sổ báo cáo trong `liva-ui`** | Đọc `reports:list`, đánh dấu đã đọc bằng `reports:mark_read` (lệnh của N22a, chỉ cửa sổ dashboard được gọi); có test vitest. Đặt cạnh các màn trong `liva-ui/src/components/dashboard/` |
| 2.2 | **Thêm hàng lộ trình: Lyra đọc Sirius và Vega** | Hai MCP server của hệ Constellation ở `~/.smart-drive/mcp/` (TypeScript, MIT). Dùng công cụ chỉ đọc: `sirius_deadlines` (hạn chót quá hạn hoặc dưới 24 giờ thành tin `urgent` của N22), `sirius_today` và `vega_due` (số thẻ cần ôn) cho tóm tắt buổi sáng. Ghi (`sirius_start`/`sirius_stop`, `vega_review`) phải qua xác nhận hai pha. Ba điểm vướng: thư mục hub mặc định là đường dẫn Windows `D:/02_Learning_Knowledge` nên phải đặt `SIRIUS_HUB`/`VEGA_HUB`; kết quả có thể rất dài (`vega_due` mặc định 100 dòng) so với `n_ctx` 4096, nên gọi bản `--json` và để lõi rút số đếm cùng 3 mục đầu; hợp đồng `vega-card-inbox.v1` chưa có `lyra` trong danh sách nguồn ghi thẻ. Dữ liệu `.vega/`, `.sirius/` là dữ liệu cá nhân (hợp đồng `personal-data`) |
| 2.3 | **Thêm hàng lộ trình: Lyra tìm và dọn file qua SmartDrive-OS** | `~/Documents/tool/smart-drive-os` (Python, MIT, bản 1.5.0 Beta), nối qua MCP client sẵn có của lõi (`liva-native-core/src/mcp/client.rs`). Mặc định chỉ mở công cụ chỉ đọc (`ssd_search`, `ssd_status`, `ssd_audit`, `ssd_find_duplicates`); `ssd_clean` và `ssd_auto_organize` chạy thử trước, Lyra đọc kế hoạch, chủ dự án đồng ý mới chạy thật. Tìm kiếm chỉ trong thư mục gốc đã đánh chỉ mục |
| 2.4 | **Gia cố bộ điều phối** | (a) Luật chống nới test, mượn từ Hardening Kit (`~/Documents/project/Hardening`, `kit/rust/scripts/verify.sh`): phát hiện trong diff việc thêm `#[ignore]`/`#[should_panic]`, sửa khẳng định có sẵn, rồi đưa danh sách đó cho bước phản biện. (b) Khối REPORT chuẩn ở cuối câu trả lời của worker (STATUS/SUMMARY/CHANGED/CHECKS/BLOCKERS, mượn thiết kế của mcp-agy) để phản biện so lời khai với diff. (c) Thêm vào `scripts/orch/worker-rules.md`: nhãn [VERIFIED]/[INFERRED], cấm báo kết quả test chưa tự quan sát (mượn ý của ai-deep-reasoning-toolkit) |
| 2.5 | **Dọn worktree cũ trong `../LIVA-orch/`** | Hơn 14 worktree đã merge, mỗi cái có `target/` riêng, cộng các worktree `_base-<sha>`. Có thể đo bằng `smart-drive bloat --kind rust-target`. **Không dùng `smart-drive shield`**: nó đặt `CARGO_TARGET_DIR` toàn cục, phá cách mỗi worktree một `target/` |
| 2.6 | Các hàng lộ trình còn mở của mốc 1 | N10 (phần còn lại của thiết kế A), N16, N13 (đuôi: cặp sự kiện hỏi/quyết định), N23–N27 sau khi D3 thêm. N20 (vệ sinh `liva-cua`) thuộc mốc 2 |

## 3. Ghi nhận kỹ thuật cần nhớ

- **Mức tiết kiệm của N19 đã đo (30/11/2026):** cùng câu hỏi của bộ kiểm e2e, `prompt_tokens` từ 2 829 (commit `76321872`) xuống 1 198 (`05257689`), bớt khoảng 58 %. Số token của riêng persona vẫn chưa tách đo. Muốn chạy lại: config `data/liva-config.json` đang trỏ `ai.localModelsDir` vào `E:\AI_Models` (máy Windows), nên trên Mac phải tạm đổi sang thư mục trên SSD rồi trả lại; lõi không có biến môi trường ghi đè đường dẫn này.
- macOS ghi file `._<tên>` (metadata AppleDouble) cạnh model trên SSD exFAT; vô hại, xoá được bằng `dot_clean`.
- **Bước "chạy lại trên gốc" của bộ điều phối có thể sai với test chập chờn.** Ví dụ `storage::m3_sqlite_pragmas_concurrency_challenge` từng được ghi "gốc qua" trong khi chạy riêng thì hỏng mọi lần (nguyên nhân thật là `writer_actor` giữ một trong hai kết nối ghi). Lỗi worktree gốc dùng chung đã sửa (mỗi sha một `_base-<sha>`); chạy lại nhiều lần thay vì một lần thì chưa làm.
- **Test vòng đời `trust_cache` ghi một dòng vào `data/db.sqlite` thật nếu máy có file đó** (phản biện của T5 nêu, đã chấp nhận là không đổi kết quả test).
- **Làn worker Claude không dùng `--bare`.** Chế độ đó chỉ bật Bash/Read/Edit và bỏ qua `--tools`; bộ điều phối thay bằng thư mục cấu hình riêng `.orch/claude-home`, `--setting-sources ""`, `--strict-mcp-config`. Các việc chạy trước khi sửa (cho tới N12, T1–T4) đã làm với ba công cụ đó.
- **OxideSwarm khi dựng:** master trên Mac nghe `0.0.0.0:8088` trong LAN và phát beacon UDP 8089; worker phải chạy với `--no-portal` (nếu không sẽ mở trang chờ không xác thực ở cổng 8080) và trong phiên đăng nhập (test `liva-cua` cần màn hình). Ai có bí mật của cụm chạy được lệnh trên mọi worker.
