---
title: "Mục lục bộ tài liệu LIVA"
updated: 2026-12-05
commit: ef3607db
status: index
covers:
  - Cargo.toml
---

# Tài liệu LIVA

LIVA là trợ lý AI chạy cục bộ trên máy người dùng. Lõi Rust `liva-native-core` (LLM, STT, TTS, agent, bộ nhớ) được vỏ Tauri v2 `liva-desktop` nhúng **trong cùng tiến trình**; giao diện là ứng dụng Vue 3 `liva-ui`. Từ commit `f041c08` (21/09/2026) lõi không còn mở cổng WebSocket 8002: vỏ Tauri gọi lõi trực tiếp, binary độc lập nói JSON theo dòng qua stdin/stdout, và bề mặt mạng duy nhất còn lại là HTTP tương thích OpenAI — tắt mặc định, bật bằng `LIVA_OPENAI_PORT`, bind `127.0.0.1`.

Bộ tài liệu trong `docs/01-kien-truc/`, `docs/02-thanh-phan/` và `docs/03-phat-trien-van-hanh/` mô tả **hiện trạng đã xây (as-built)**, không mô tả đích đến; việc còn mở và thiết kế chưa có code chỉ nằm trong `docs/04-ke-hoach/`. Khi tài liệu và code nói khác nhau, **code thắng**: sửa tài liệu theo [mục 5](#5-cách-cập-nhật-khi-code-đổi).

---

## 1. Sơ đồ thư mục

```
docs/
├── README.md                              # Mục lục và quy ước (bạn đang xem)
├── 01-kien-truc/                          # Kiến trúc tổng thể — lỗi thời là LỖI chặn CI
│   ├── 01-tong-quan-va-tam-nhin.md        # LIVA là gì, ranh giới local-first, bản đồ workspace
│   ├── 02-nguyen-ly-cognitive-actor.md    # Mô hình actor của lõi và vòng một lượt hội thoại
│   ├── 03-kien-truc-bo-nho-da-tang.md     # Bộ nhớ L0–L3 và truy xuất kết hợp FTS + vector
│   ├── 04-giao-thuc-ipc-tauri-v2.md       # IPC nội trình Tauri, giao thức stdin/stdout của binary
│   └── 05-harness-va-system-prompt.md     # Vòng một lượt quanh model, lát prompt, persona Lyra, gọi công cụ
├── 02-thanh-phan/                         # Từng thành phần: các crate Rust và giao diện — lỗi thời là LỖI chặn CI
│   ├── 01-liva-native-core.md
│   ├── 02-liva-storage.md
│   ├── 03-liva-llm.md
│   ├── 04-liva-core-types.md
│   ├── 05-liva-cua.md
│   ├── 06-liva-tools.md
│   ├── 07-liva-desktop-src-tauri.md
│   ├── 08-liva-ui.md                      # Giao diện Vue 3: trang widget/dashboard/setup, lớp nền tảng, test
│   ├── 09-liva-body-link.md               # Giao thức Body Link v1 (17 opcode, TLS 1.3 mTLS, SPAKE2) và liva-body-sim
│   └── 10-liva-cup-bridge.md              # Cầu nối Cốc Lyra trên Pi (local_ws, MCP, WLED, GPIO mute, --health)
├── 03-phat-trien-van-hanh/                # Cấu hình, model, build, kiểm thử, vận hành
│   ├── 01-cau-hinh-va-bien-moi-truong.md  # Danh mục biến môi trường LIVA_* và giá trị mặc định
│   ├── 02-mo-hinh-ai-va-tai-nguyen.md     # Weights GGUF/ONNX: lấy ở đâu, đặt ở đâu, thiếu thì sao
│   ├── 03-huong-dan-phat-trien-va-debug.md # Chuẩn bị máy, build, chạy dev, đọc log
│   ├── 04-kiem-thu-va-ci.md               # Bộ test, e2e qua stdin, các job CI
│   ├── 05-sao-luu-va-xu-ly-su-co.md       # Sao lưu/khôi phục SQLite và sổ tay sự cố
│   └── 06-huong-dan-nguoi-dung-coc-lyra.md # Ghép đôi Cốc Lyra, ý nghĩa màn hình/LED, tắt & xoá U20
├── 04-ke-hoach/                           # Việc còn mở và đề xuất chưa có code — lỗi thời chỉ cảnh báo
│   ├── 01-lo-trinh.md                     # Đường cơ sở cần đo lại, việc còn mở, việc đã đóng, danh sách "không làm"
│   ├── 02-de-xuat-harness-va-prompt.md    # Vấn đề đã đối chiếu và thiết kế cho harness LLM, system prompt
│   ├── 03-doi-chieu-harness-ben-ngoai.md  # Cơ chế đáng mượn từ llama.cpp server, Pipecat, LiveKit, Codex, OpenCode, Aider, tài liệu Claude Code; đề xuất R1-1…R1-5
│   ├── 05-nghien-cuu-prefill-cpu-windows.md   # Nghiên cứu: giảm độ trễ prefill của llama.cpp trên CPU Windows; đề xuất R2-1…R2-7
│   ├── 06-nghien-cuu-asr-tts-tieng-viet.md    # Nghiên cứu: ASR và TTS tiếng Việt chạy cục bộ; đề xuất R3-1…R3-7
│   ├── 07-nghien-cuu-llm-nho-tieng-viet.md    # Nghiên cứu: LLM nhỏ cho tiếng Việt trên CPU; đề xuất R4-1…R4-6
│   ├── 08-nghien-cuu-luot-noi-tieng-viet.md   # Nghiên cứu: nhận biết hết lượt và ngắt lời cho tiếng Việt; đề xuất R5-1…R5-6
│   ├── 09-nghien-cuu-phat-hanh-beta-windows.md # Nghiên cứu: phát hành bản Beta trên Windows; đề xuất R6-1…R6-10
│   ├── 10-body-link-spec.md                   # Đặc tả giao thức Body Link v1 giữa cốc phần cứng và LIVA
│   ├── 11-doi-chieu-nghien-cuu-nguon-thu-hai.md # Đối chiếu ba báo cáo nghiên cứu ngoài với 05, 06, 09; đề xuất R7-1…R7-8, prompt cho câu hỏi còn mở
│   ├── 12-so-sanh-liva-cua-va-cua-driver.md   # So sánh N21: giữ liva-cua hay thay driver cấp thấp bằng Cua Driver
│   ├── 13-de-xuat-avatar-trang-phuc-va-loi-hoat-anh.md # Đề xuất avatar thay trang phục; lỗi mô hình và hoạt ảnh đã biết, prompt nghiên cứu
│   ├── 14-de-xuat-backlog-lyra.md             # Đề xuất backlog Lyra (06/12/2026): Mốc 4–6, bằng chứng BL-01..BL-61, ánh xạ N37–N81
│   └── 17-kho-khan-tung-phan-lyra.md          # Khó khăn từng phần của Lyra (12/12/2026): 145–215 ngày công, công thức 18 bước, 20 quyết định; kiểm chứng và đính chính A1–A15
└── 99-luu-tru/                            # Kho lưu trữ ĐÓNG BĂNG — không sửa, không dùng làm sự thật
```

---

## 2. Đọc theo vai trò

| Vai trò | Đọc theo thứ tự |
|---|---|
| **Người mới tìm hiểu LIVA** | [Tổng quan](01-kien-truc/01-tong-quan-va-tam-nhin.md) → [Mô hình actor](01-kien-truc/02-nguyen-ly-cognitive-actor.md) → [Harness và system prompt](01-kien-truc/05-harness-va-system-prompt.md) → [Hướng dẫn phát triển](03-phat-trien-van-hanh/03-huong-dan-phat-trien-va-debug.md) |
| **Lập trình viên Rust** | [liva-native-core](02-thanh-phan/01-liva-native-core.md) → [liva-storage](02-thanh-phan/02-liva-storage.md) → [liva-llm](02-thanh-phan/03-liva-llm.md) → [liva-core-types](02-thanh-phan/04-liva-core-types.md) → [Bộ nhớ đa tầng](01-kien-truc/03-kien-truc-bo-nho-da-tang.md) |
| **Desktop / tự động hoá máy tính** | [liva-desktop (src-tauri)](02-thanh-phan/07-liva-desktop-src-tauri.md) → [IPC Tauri](01-kien-truc/04-giao-thuc-ipc-tauri-v2.md) → [liva-cua](02-thanh-phan/05-liva-cua.md) |
| **Giao diện (Vue / TypeScript)** | [liva-ui](02-thanh-phan/08-liva-ui.md) → [IPC Tauri](01-kien-truc/04-giao-thuc-ipc-tauri-v2.md) → [liva-desktop (src-tauri)](02-thanh-phan/07-liva-desktop-src-tauri.md) |
| **Giọng nói** | [liva-native-core §6](02-thanh-phan/01-liva-native-core.md#6-đường-ống-thoại) → [Mô hình actor](01-kien-truc/02-nguyen-ly-cognitive-actor.md) |
| **Kiểm thử / CI** | [Kiểm thử và CI](03-phat-trien-van-hanh/04-kiem-thu-va-ci.md) → [liva-tools](02-thanh-phan/06-liva-tools.md) |
| **Chọn việc để làm** | [Lộ trình](04-ke-hoach/01-lo-trinh.md) → [Đề xuất harness và prompt](04-ke-hoach/02-de-xuat-harness-va-prompt.md) → [Đối chiếu harness bên ngoài](04-ke-hoach/03-doi-chieu-harness-ben-ngoai.md) → các tài liệu nghiên cứu [prefill CPU](04-ke-hoach/05-nghien-cuu-prefill-cpu-windows.md), [ASR/TTS](04-ke-hoach/06-nghien-cuu-asr-tts-tieng-viet.md), [LLM nhỏ](04-ke-hoach/07-nghien-cuu-llm-nho-tieng-viet.md), [lượt nói](04-ke-hoach/08-nghien-cuu-luot-noi-tieng-viet.md), [phát hành Beta](04-ke-hoach/09-nghien-cuu-phat-hanh-beta-windows.md), [đối chiếu nguồn thứ hai](04-ke-hoach/11-doi-chieu-nghien-cuu-nguon-thu-hai.md), [avatar: trang phục và lỗi hoạt ảnh](04-ke-hoach/13-de-xuat-avatar-trang-phuc-va-loi-hoat-anh.md), [đề xuất backlog Lyra](04-ke-hoach/14-de-xuat-backlog-lyra.md), [khó khăn từng phần của Lyra](04-ke-hoach/17-kho-khan-tung-phan-lyra.md) (mỗi tài liệu giữ đề xuất `R<n>-<m>` của nó; chỉ hai đề xuất đầu bảng mới được lấy lên lộ trình) |
| **Vận hành trên máy thật** | [Biến môi trường](03-phat-trien-van-hanh/01-cau-hinh-va-bien-moi-truong.md) → [Mô hình AI](03-phat-trien-van-hanh/02-mo-hinh-ai-va-tai-nguyen.md) → [Sao lưu và sự cố](03-phat-trien-van-hanh/05-sao-luu-va-xu-ly-su-co.md) |
| **Người dùng Cốc Lyra** | [Hướng dẫn người dùng Cốc Lyra](03-phat-trien-van-hanh/06-huong-dan-nguoi-dung-coc-lyra.md) → [Đóng gói & cài trên Pi](../deploy/cup/README.md) → [Sổ tay bringup Pi 5](../deploy/cup/RUNBOOK.md) |
| **Phát triển Cốc Lyra (Body Link / Pi)** | [liva-body-link & liva-body-sim](02-thanh-phan/09-liva-body-link.md) → [liva-cup-bridge](02-thanh-phan/10-liva-cup-bridge.md) → [Đặc tả Body Link v1](04-ke-hoach/10-body-link-spec.md) |

---

## 3. Tài liệu nằm ngoài `docs/`

| Ở đâu | Dùng để làm gì |
|---|---|
| [`README.md`](../README.md) gốc | Giới thiệu, cài đặt và chạy nhanh |
| [`AGENTS.md`](../AGENTS.md), [`CLAUDE.md`](../CLAUDE.md) | Quy tắc cho agent lập trình: build, test, CI, git |
| [`CONTRIBUTING.md`](../CONTRIBUTING.md), [`SECURITY.md`](../SECURITY.md) | Quy trình đóng góp, cách báo lỗ hổng |
| [`99-luu-tru/bao-cao-lich-su/05-nang-cap-toan-dien.md`](99-luu-tru/bao-cao-lich-su/05-nang-cap-toan-dien.md) | Backlog cũ U1–U33 (cập nhật lần cuối 16/08/2026). **Chỉ còn là lịch sử**: từ 30/11/2026 mọi mục đã được phân loại sang [lộ trình](04-ke-hoach/01-lo-trinh.md) |
| [`99-luu-tru/README.md`](99-luu-tru/README.md) | Mục lục kho lưu trữ |
| `teamwork_projects/obsidian_llm_wiki/vault` | Kho tri thức Obsidian dùng chung với agent |

---

## 4. Quy ước tài liệu

### 4.1 Front-matter

Mọi tài liệu trong `docs/` (trừ `99-luu-tru/`) mở đầu bằng một khối YAML. `scripts/docs-check.mjs` kiểm khối này.

| Trường | Bắt buộc | Ý nghĩa |
|---|---|---|
| `title` | có | Tiêu đề tài liệu |
| `updated` | có | Ngày nội dung kỹ thuật được sửa gần nhất (`YYYY-MM-DD`). Sửa chính tả hay metadata thì không đổi |
| `commit` | có | Commit mà **nội dung** đã được đối chiếu tới |
| `status` | có | `living` (đang duy trì), `index` (trang mục lục) hoặc `frozen` (ảnh chụp lịch sử) |
| `covers` | không | Danh sách file/thư mục mã nguồn tài liệu mô tả. Một file trong đó đổi sau `commit` thì tài liệu bị báo **lỗi thời** |
| `stale-ok` | không | Commit mà người sửa đã **đọc diff** và xác nhận không cần sửa nội dung |
| `owns` | không | Khoá sự thật mà tài liệu này sở hữu; hai tài liệu không được cùng nhận một khoá |

`commit:` và `stale-ok:` là hai lời khẳng định khác nhau. Có sửa nội dung thì đổi `updated:` + `commit:`; chỉ đọc diff và thấy không cần sửa thì đặt `stale-ok:`. Đổi `commit:` khi không sửa gì là khẳng định một việc đối chiếu chưa từng xảy ra.

### 4.2 Nhãn trạng thái

Ba nhãn dùng thống nhất trong toàn bộ tài liệu. Chúng nói về **mức độ nối dây**, không nói về chất lượng code.

| Nhãn | Ý nghĩa | Cách kiểm chứng |
|---|---|---|
| **[OK]** | Chạy thật trên đường chạy mặc định, nối dây đầu-cuối | Có call-site trên đường đi mặc định, không cần bật biến môi trường hay Cargo feature |
| **[MỘT PHẦN]** | Có code chạy được nhưng tắt mặc định, chỉ bật bằng biến môi trường hoặc Cargo feature, hoặc mới nối dây một nửa | Đọc điều kiện bật trong code: một `std::env::var(...)`, một `#[cfg(feature = ...)]` hay một nhánh `if` |
| **[THIẾU]** | Chưa có, là stub trả giá trị cố định, hoặc là code mồ côi (0 call-site ngoài chính nó và test của nó) | Tìm tên ký hiệu trong `src/`: không có nơi nào gọi |

Mục mang nhãn **[MỘT PHẦN]** hoặc **[THIẾU]** phải nói rõ **thiếu chính xác cái gì**, để người sửa biết nối dây ở đâu.

### 4.3 Trích dẫn mã nguồn

Mọi khẳng định về hành vi hệ thống nên kèm trích dẫn, để ai cũng mở đúng chỗ và tự kiểm lại được. `scripts/docs-citations.mjs` kiểm mọi trích dẫn trong tài liệu `living`; neo hỏng làm CI đỏ.

- **Ưu tiên neo ký hiệu** — `` `liva-native-core/src/lib.rs#handle_command` ``. Neo này vẫn đúng khi code dịch dòng và báo lỗi thật khi ký hiệu bị xoá hay đổi tên. Phương thức trong `impl` viết `` `path/to/file.rs#Kieu::phuong_thuc` ``.
- Toạ độ `` `path/to/file.rs:123` `` hoặc `` `path/to/file.rs:120-140` `` vẫn hợp lệ nhưng lệch ngay khi code đổi; chỉ dùng khi cần chỉ một đoạn không có tên.
- Luôn ghi **đường dẫn đầy đủ từ gốc repo**. Tên file trần như `file.rs:12` trùng nhau giữa các crate (repo có 9 file `lib.rs`) nên không kiểm được. Riêng `package.json` cũng có nhiều bản, nên trích dòng của `package.json` gốc dễ bị báo "không kiểm được".

### 4.4 Không bịa số liệu

- **Số nào không có nguồn thì không viết.** LOC, số bảng SQLite, số lệnh, timing, ngưỡng đều phải đếm lại được từ code hoặc đọc được từ hằng số trong code.
- **Tách bạch "đã đo" và "ước tính".** Benchmark chưa chạy thì ghi rõ là ước tính, kèm cách tính. Không quy đổi ý định thành thành tựu.
- **Không suy diễn từ tài liệu cũ.** `99-luu-tru/` nói một đằng, code nói một nẻo thì code thắng.
- **Ghi rõ chỗ nghi ngờ** thay vì làm tròn cho đẹp: "chưa xác minh", "không tìm thấy call-site", "cần đo lại" đều là câu trả lời hợp lệ.

### 4.5 Văn phong

- Tiếng Việt kỹ thuật có dấu đầy đủ. Tên định danh trong code (crate, struct, hàm, biến môi trường) giữ nguyên, đặt trong backtick.
- Không dùng từ quảng cáo ("100%", "đột phá", "tối thượng", "SOTA") trong tài liệu as-built.
- Mỗi tài liệu kết thúc bằng mục `## Liên quan`, liên kết bằng **đường dẫn tương đối** tính từ chính file đó.

---

## 5. Cách cập nhật khi code đổi

1. **Xác định phạm vi.** Chạy GitNexus `impact` / `detect_changes` để biết thay đổi chạm module nào, rồi tìm tài liệu có `covers` chứa các file đó.
2. **Sửa nội dung, rồi sửa front-matter đúng nghĩa** theo [mục 4.1](#41-front-matter).
3. **Lỗi thời trong `docs/01-kien-truc/` và `docs/02-thanh-phan/` là LỖI chặn CI**; ở các thư mục khác (kể cả `docs/04-ke-hoach/`) chỉ là cảnh báo. Thông báo lỗi của `docs-check` in sẵn cả hai cách sửa kèm sha.
4. **Đổi nhãn khi trạng thái nối dây đổi.** Bật một tính năng opt-in thành mặc định thì nâng **[MỘT PHẦN]** → **[OK]**; xoá code mồ côi thì gỡ hẳn mục **[THIẾU]** tương ứng.
5. **Kiểm lại trích dẫn** nằm trong các file vừa sửa.
6. **Thêm, xoá hay đổi tên tài liệu** thì sửa [mục 1](#1-sơ-đồ-thư-mục) và [mục 2](#2-đọc-theo-vai-trò) của trang này.
7. **Đề xuất và kế hoạch không viết vào tài liệu as-built.** Phát hiện một vấn đề khi đối chiếu thì ghi hiện trạng vào mục "Hạn chế đã biết" của tài liệu tương ứng; cách sửa, thiết kế, so sánh phương án thì viết trong `docs/04-ke-hoach/` và liên kết qua lại. Làm xong một việc thì chuyển nó sang mục "đã đóng" của [lộ trình](04-ke-hoach/01-lo-trinh.md) kèm commit.
8. **Không sửa file trong `99-luu-tru/`.** Tài liệu hết hiệu lực thì chuyển vào lưu trữ, đặt `status: frozen` và ghi lý do trong [99-luu-tru/README.md](99-luu-tru/README.md).
9. **Chạy hai gate với đúng cờ CI**, nếu không sẽ không tái hiện được kết quả của CI:

   ```bash
   node scripts/docs-check.mjs --strict-stale=docs/01-kien-truc,docs/02-thanh-phan
   ```

   ```bash
   node scripts/docs-citations.mjs --max-unchecked=207
   ```

10. **Trên Windows, đừng sửa tài liệu bằng PowerShell `Get-Content -Raw` / `Set-Content -Encoding utf8`.** Cặp lệnh đó đọc UTF-8 thành codepage 1252 và ghi thêm BOM, làm hỏng toàn bộ chữ có dấu. Dùng editor, hoặc `[System.IO.File]::ReadAllText/WriteAllText` với `UTF8Encoding($false)`.
11. **Không tự commit.** Chỉ chạy `git commit` / `git push` khi người dùng yêu cầu rõ ràng (xem [`AGENTS.md`](../AGENTS.md)).

---

## Liên quan

- [01-kien-truc/01-tong-quan-va-tam-nhin.md](01-kien-truc/01-tong-quan-va-tam-nhin.md) — cửa vào nội dung kỹ thuật
- [03-phat-trien-van-hanh/04-kiem-thu-va-ci.md](03-phat-trien-van-hanh/04-kiem-thu-va-ci.md) — các gate CI, trong đó có hai gate tài liệu
- [04-ke-hoach/01-lo-trinh.md](04-ke-hoach/01-lo-trinh.md) — việc còn mở
- [99-luu-tru/README.md](99-luu-tru/README.md) — mục lục kho lưu trữ
