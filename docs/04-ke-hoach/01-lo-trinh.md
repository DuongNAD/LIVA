---
title: "Lộ trình và việc còn mở"
updated: 2026-11-30
commit: 3e4a3ba1
status: living
covers:
  - .github/workflows/test.yml
  - liva-native-core/src/llm/trust_cache.rs
  - liva-native-core/src/llm/expert_governor.rs
  - liva-native-core/src/governor.rs
  - liva-native-core/src/boot.rs
  - liva-native-core/src/evolution/mod.rs
  - liva-native-core/tests/llm_code_agent_tests.rs
  - liva-native-core/src/memory_consolidation.rs
  - liva-native-core/src/agent/graph/memory_scope.rs
  - liva-native-core/src/llm/tool_calling.rs
  - liva-native-core/src/webrtc/pipeline.rs
  - liva-native-core/src/consent.rs
  - liva-native-core/src/commands/skill_store.rs
  - liva-native-core/src/tts/vieneu/mod.rs
  - liva-desktop/src-tauri/tauri.conf.json
  - liva-ui/src/composables/useGateway.ts
  - liva-ui/src/composables/useWidgetTransport.ts
  - liva-ui/src/composables/useVoicePipeline.ts
  - liva-ui/src/App.vue
  - liva-ui/src/components/dashboard/VoiceManagementView.vue
  - liva-ui/src/composables/footPlantIK.ts
  - liva-ui/src/composables/useAvatarAnimation.ts
  - liva-ui/src/composables/mixamoRetarget.ts
  - packages/liva-common/src/types/websocket.ts
  - scripts/e2e-memory.mjs
  - scripts/voice-turn-latency.mjs
  - scripts/stage-cuda-redist.mjs
  - liva-voice/liva_api.py
  - liva-voice/src/vram_manager.py
---

# Lộ trình và việc còn mở

Tài liệu này là **danh sách việc còn mở duy nhất** của LIVA. Nó thay thế backlog cũ đang nằm trong kho lưu trữ: [05-nang-cap-toan-dien.md](../99-luu-tru/bao-cao-lich-su/05-nang-cap-toan-dien.md) (mục U1–U33, đường cơ sở ở §1, danh sách "cái KHÔNG nên làm" ở §9) và [03-lo-trinh-sua-loi-va-nang-cap.md](../99-luu-tru/bao-cao-lich-su/03-lo-trinh-sua-loi-va-nang-cap.md) (các giai đoạn sửa lỗi GĐ0–GĐ4 và hướng dẫn F1–F7). Hai file đó giữ nguyên làm lịch sử và không được sửa. Mọi mục trong hai file đã được đối chiếu với code ở HEAD `445e30ca` ngày 30/11/2026 và xếp vào một trong ba nhóm: **còn mở** (§3), **đã xong** hoặc **hết hiệu lực** (§4). Nhãn ✅/◐/🔴 trong bản lưu trữ không được tin nguyên: chỗ nào bản lưu trữ ghi "xong" mà nghiệm thu gốc chưa chạy hoặc code đã đổi, mục đó nằm ở §3.

Giữa ngày cập nhật nội dung cuối của backlog cũ (16/08/2026) và HEAD, kiến trúc đã đổi nhiều: cổng WebSocket 8002 bị xoá ở `f041c087` (21/09/2026), lõi chạy trong cùng tiến trình với vỏ Tauri và binary độc lập nói JSON theo dòng qua stdin/stdout; tài liệu được dựng lại ở `d3f95987`; workspace có 7 crate. Mục nào chỉ tồn tại vì cổng 8002 hay vì thư mục `docs/03-danh-gia/` thì nay hết hiệu lực.

Hạn chế của hệ thống đã xây nằm ở mục "Hạn chế đã biết" của từng tài liệu as-built, không chép sang đây; hàng nào ở §3 dựa trên một hạn chế như vậy thì liên kết tới nó. Đề xuất và thiết kế cho harness LLM và system prompt nằm ở [02-de-xuat-harness-va-prompt.md](./02-de-xuat-harness-va-prompt.md). `covers` liệt kê các file mã nguồn mà việc còn mở nhắm trực tiếp, nên tài liệu nhận cảnh báo lỗi thời (không chặn CI) khi chúng đổi; các file trung tâm đổi thường xuyên như `lib.rs` và `engine.rs` của `liva-native-core` được trích theo ký hiệu nhưng không đưa vào `covers` để cảnh báo không thành nhiễu.

## 1. Cách dùng

1. **Đo lại §2 trước.** Một con số tụt so với mốc ghi ở đó là hồi quy và đứng trước mọi hàng ở §3. Mốc cũ chỉ để so, không phải hiện trạng.
2. **Chọn hàng cao nhất ở §3 không bị chặn.** Thứ tự hàng là thứ tự ưu tiên, xếp theo: (1) CI và phép đo tái lập được, vì mọi kết luận khác dựa vào chúng → (2) thứ hỏng hoặc làm chậm khi người dùng chạy thật → (3) thứ khai thác được → (4) thứ làm tài liệu, hồ sơ nói sai → (5) năng lực mới. Cột "Ghi chú" nói khi nào một hàng bị chặn, cần máy Windows/GPU, hay cần chủ dự án quyết.
3. **Nghiệm thu là hợp đồng.** Chưa chạy được lệnh hay phép thử ở cột nghiệm thu thì hàng chưa xong. Viết "đã xong" mà không kèm output đã đo là vi phạm quy tắc [không bịa số liệu](../README.md#44-không-bịa-số-liệu).
4. **Đóng một hàng:** xoá nó khỏi §3, thêm một dòng vào §4 với commit đóng và output thật đã đo, rồi sửa mục "Hạn chế đã biết" của tài liệu as-built liên quan. Đổi `updated:` + `commit:` của tài liệu này khi sửa nội dung; chỉ đọc diff mà không cần sửa thì dùng `stale-ok:` (xem [quy ước front-matter](../README.md#41-front-matter)).
5. **Thêm một hàng mới:** dùng ID `N<số>` tiếp theo (N1–N18 đã dùng). Hàng phải có bằng chứng `đường/dẫn#ký_hiệu` cho hiện trạng và một điều kiện nghiệm thu kiểm chứng được.
6. **Sau mỗi nhóm sửa trên đường thoại hay router,** chạy binary đo tương ứng trong `liva-native-core/src/bin/` (`verify_duplex`, `verify_round2`, `router_stress`, `voice_stress`) thay vì chỉ `cargo test`. `verify_integrations` mà `CLAUDE.md` còn liệt kê không có trong thư mục đó (kiểm 30/11/2026).

## 2. Đường cơ sở cần đo lại

Chưa số nào trong bảng dưới được đo lại ở HEAD. Cột "Mốc cũ" chỉ chép số của bản lưu trữ kèm ngày và commit đo; dòng nào bản lưu trữ không ghi commit thì không chép số. Lệnh chạy từ gốc repo trừ khi ghi khác; lệnh CI tương ứng nằm trong `.github/workflows/test.yml`. Các cổng nặng phải chạy **tuần tự** (xem §5).

| Cổng | Lệnh | Mốc cũ | Ghi chú |
|---|---|---|---|
| Định dạng Rust | `cargo fmt --all -- --check` | 0 hunk — đo 02/08/2026 tại `260c643` — cần đo lại | Job `lint-and-docs` xanh trên `b320032f` (nhánh `fix-ci-red`, run 46103133306, 28/11/2026) |
| Clippy | `cargo clippy --all-targets -- -D warnings` (trong `liva-native-core/`, như CI) | 0 warning — đo 02/08/2026 tại `260c643` — cần đo lại | Trên macOS hỏng ở `crates/liva-cua`, xem [Kiểm thử và CI §6](../03-phat-trien-van-hanh/04-kiem-thu-va-ci.md#6-hạn-chế-đã-biết) |
| Test Rust lõi | `cargo test -p liva-native-core` | 744 pass · 0 fail · 5 ignored toàn workspace — đo 16/08/2026 tại `68fd514` (nhánh chưa merge) — cần đo lại | CI 28/11/2026 tại `b320032f`: test đơn vị 834 pass · 1 fail · 3 ignored (xem N1) |
| Test vỏ Tauri | `cargo test -p liva-desktop` | 13 pass · 0 fail — đo 16/08/2026 tại `68fd514` — cần đo lại | |
| Kiểm biên dịch | `cargo check -p liva-desktop`; `cargo check --all-targets --features experimental` (trong `liva-native-core/`) | exit 0 cả hai — đo 02/08/2026 tại `260c643` — cần đo lại | Bước thứ hai chỉ biên dịch, không chạy test sau `experimental` (xem U15) |
| Phụ thuộc Rust | `cargo deny check -W unmaintained -W unsound advisories licenses sources` | exit 0, 13 warning — đo 16/08/2026 tại `68fd514` — cần đo lại | Số warning trôi theo cơ sở dữ liệu advisory, đổi không tự động là hồi quy |
| Phụ thuộc npm | `npm audit --audit-level=high` | 0 lỗ hổng — đo 05/08/2026 tại `2dc8e2e` — cần đo lại | Cũng trôi theo advisory; kiểm trên HEAD sạch trước khi gọi là hồi quy |
| Typecheck UI | `npx vue-tsc --noEmit -p tsconfig.app.json` (trong `liva-ui/`) | 0 lỗi — đo 02/08/2026 tại `260c643` — cần đo lại | `tsc` trần kiểm 0 file, đừng dùng |
| ESLint | `npx eslint . --max-warnings 0 --no-warn-ignored` | 0 warning — đo 02/08/2026 tại `260c643` — cần đo lại | |
| Test + độ phủ UI | `npm run test:coverage -w liva-ui` | 404 pass / 38 file; 78,79 % câu lệnh · 62,20 % nhánh · 70,60 % hàm · 81,14 % dòng — đo 16/08/2026 tại `68fd514` — cần đo lại | [Kiểm thử và CI §5](../03-phat-trien-van-hanh/04-kiem-thu-va-ci.md#5-hiện-trạng-đo-được) ghi 72,49 % câu lệnh · 60,01 % nhánh (đo 28/11/2026, macOS) — **thấp hơn mốc 16/08**; chưa xác định là hồi quy hay do phạm vi đo khác, phải kiểm trước mọi hàng ở §3 |
| E2E binary thật qua stdin | `cargo build --bin liva-native-core` rồi `node scripts/e2e-gateway-ci.mjs` (`--release` cho bản release) | không có mốc: số 8/8 của bản lưu trữ đo bộ WebSocket cũ, hết hiệu lực | Không có model: 8 phép kiểm; có model: 10 |
| E2E bộ nhớ | `node scripts/e2e-memory.mjs` với `LIVA_DB_PATH` trên đĩa | 6/6 qua gateway WebSocket — đo 16/08/2026 (bản lưu trữ không ghi commit) | Đã chuyển sang stdin ở N3 (`483af8fc`); chưa chạy lại với model thật nên chưa có mốc mới. Cần model LLM và model embedding |
| TTFT | `cargo build --release --bin ttft_bench` rồi `target/release/ttft_bench 20` (thêm `--features cuda` khi có GPU) | không chép: số 29/07/2026 đo trên router cũ Qwen3-VL-2B, số 17/08/2026 không ghi commit | n < 20 thì p95 chính là max; muốn p95 có nghĩa cần n ≥ 50 |
| Vision | `node scripts/e2e-vision-ipc.mjs --release` | không chép: các số CUDA của bản lưu trữ không ghi commit | Chỉ chạy được trên build release, Windows |
| Độ trễ lượt thoại | `cargo run --bin liva-native-core 2> core.log` rồi `node scripts/voice-turn-latency.mjs core.log` | chưa từng đo (VC-4b) | `npm run test:voice-turn` chỉ kiểm bộ gom, không đo lượt thật |
| Release | `gh run list --workflow release.yml --limit 5` | — | 30/11/2026: run 46103228947 trên `fix-ci-red` (28/11) `success`; chạy định kỳ trên `main` 16/11 và 23/11 `failure` |

Ba dòng của bảng cũ bị bỏ, có lý do: "E2E WebSocket" (cổng đã xoá), `cargo audit` (CI nay dùng `cargo deny`), và mật độ `.unwrap()` (U7 đã chứng minh đây là chỉ số tệ cho độ bền).

**Đo hôm nay (30/11/2026, cây làm việc ở HEAD `3e4a3ba1` kèm các sửa tài liệu của đợt D2 chưa commit, macOS), hai cổng tài liệu với đúng cờ CI:**

| Lệnh | Kết quả |
|---|---|
| `node scripts/docs-check.mjs --strict-stale=docs/01-kien-truc,docs/02-thanh-phan` | xanh — 22 tài liệu, 20 neo `#anchor`, "✅ Tài liệu sạch." (trước đợt này: 6 tài liệu strict lỗi thời, đo cũng ngày 30/11/2026) |
| `node scripts/docs-citations.mjs --max-unchecked=207` | xanh — 22 tài liệu, 972 trích dẫn (794 neo ký hiệu, 178 toạ độ), 0 neo hỏng; 3 047 trích dẫn trong 121 tài liệu đông lạnh nằm ngoài phạm vi kiểm (trước đợt này: 1 neo hỏng ở hàng N3, trỏ tới hằng `PORT` đã bị xoá khỏi `scripts/e2e-memory.mjs`) |

Câu "`docs-citations` hiện kiểm **0** trích dẫn" trong `CLAUDE.md` không còn đúng: từ khi tài liệu sống có lại trích dẫn, cổng kiểm hàng trăm trích dẫn như bảng trên.

## 3. Việc còn mở

Xếp theo ưu tiên, cao nhất ở trên. ID giữ số hiệu U/G cũ để truy được về bản lưu trữ; "(đuôi)" là phần còn lại của một mục đã đóng; `N…` là việc mới tìm ra khi đối chiếu ngày 30/11/2026; `VC-4b` là tên do commit `2772cf35` đặt.

### 3.0 Mốc

Mỗi việc còn mở thuộc đúng một mốc. Tỉ lệ = số việc của mốc đã chuyển sang §4 chia cho tổng số việc của mốc; không tính nửa việc. Đóng một việc thì cập nhật dòng của mốc đó. Đếm theo số việc, không theo công sức: mốc 3 toàn việc lớn.

| Mốc | Mục tiêu | Việc | Đã đóng | Tỉ lệ (30/11/2026) |
|---|---|---|---|---|
| 1. Harness lõi | Thiết kế A–E và các kỹ thuật lõi ở [đề xuất harness](./02-de-xuat-harness-va-prompt.md) mục 3 | N2, N10, N11, N12, N13, N14, N15, N16, N17, N18 | N14, N15, N17 (N13 đã xong phần CSDL và đường thoại, còn đường chat/Telegram/OpenAI) | 3/10 = 30% |
| 2. Beta dùng được | Người khác cài và chạy được trên máy sạch | N1, U2, N8, N4, N9, N5, G3.7 (đuôi), U1 (đuôi), U7 (đuôi), N20 | N8 | 1/10 = 10% |
| 3. Tính năng mở rộng | Năng lực mới sau Beta | U12, U13, U14, U15, U16, U17b, U20, U23 (đuôi), U29, U30, U32, U33, VC-4b, N21 | — | 0/14 = 0% |

Toàn lộ trình (không tính việc hết hiệu lực): 73 đã xong / 103 ≈ 71%.

| ID | Việc | Điều kiện nghiệm thu kiểm chứng được | Bằng chứng còn mở | Ghi chú |
|---|---|---|---|---|
| N1 | DAG 4 job của `.github/workflows/test.yml` xanh trên một PR thật | Một lần chạy `test.yml` trên PR vào `main` có cả 4 job `success` (`gh run view <id> --json jobs`); ghi run id và sha vào §4 | `gh run list --workflow test.yml --limit 5` ngày 30/11/2026: 5/5 `failure`. Lần gần nhất (run 46103133306, PR #3 nhánh `fix-ci-red`, sha `b320032f`, 28/11/2026): ba job ubuntu `success`, job Windows đỏ ở bước "Run Native Core Tests" do `liva-native-core/src/llm/trust_cache.rs#test_check_or_verify_artifact_file_lifecycle` panic (834 pass · 1 fail · 3 ignored). Các lần `success` trong lịch sử là workflow cũ 1–2 job (`test-gateway`, `test-macos`; gần nhất 27/08/2026 trên `mac-v2`), không phải DAG này | Các bản vá CI nằm ở `fix-ci-red`, chưa có trong nhánh `liva-body` (HEAD); `cargo test` trên macOS và clippy ở `crates/liva-cua` ngoài Windows cũng đỏ vì lý do sẵn có (xem phát hiện cuối §3). `main` không có branch protection (API trả 404 "Branch not protected", 30/11/2026). Hạn chế liên quan: [Kiểm thử và CI §6](../03-phat-trien-van-hanh/04-kiem-thu-va-ci.md#6-hạn-chế-đã-biết) |
| U14 | Đo, hoặc tắt, việc tự chuyển router ↔ expert đang bật mặc định | Trên máy có cả router và expert: (a) tỷ lệ lượt vào expert đọc từ `telemetry:summary` theo `model_id`; (b) độ trễ thêm của lượt có swap, n ≥ 20; (c) một câu cụ thể router trả lời sai còn expert trả lời đúng. Chưa đo được thì đổi mặc định sang tắt, có test khoá mặc định | `liva-native-core/src/llm/expert_governor.rs#ExpertSwapGovernor::default` bật `auto_swap_enabled` trừ khi `LIVA_DISABLE_EXPERT_AUTOSWAP=1`. `liva-native-core/src/lib.rs#handle_chat_completion_scoped` gọi `maybe_auto_swap_blocking` trong `spawn_blocking` khi đang giữ khoá engine, nên việc nạp model expert nằm trong thời gian của lượt; swap chỉ xảy ra khi file expert tồn tại (`liva-native-core/src/llm/engine.rs#maybe_auto_swap_blocking`) | Bản lưu trữ ghi "XONG 06/09/2026" chỉ dựa trên 8 test đơn vị; ba số đo của nghiệm thu gốc chưa có. Code vào ở `4ca6e8dd` |
| N5 | Quyết định giữ hay bỏ dịch vụ `liva-voice/` | Một quyết định viết ra (ở [tài liệu liva-voice](../02-thanh-phan/09-liva-voice.md) và ở §4). Nếu giữ: sửa `VRAMManager.release` và `/health`, kèm test chạy được chứng minh `/clone` chạy tới cuối và khoá GPU được nhả. Nếu bỏ: chuyển thư mục ra khỏi repo hoặc vào lưu trữ và gỡ tham chiếu trong `CLAUDE.md` cùng tài liệu | `liva-voice/src/vram_manager.py`: `VRAMManager.release` là `@staticmethod` đọc `VRAMManager._debug`, nhưng `_debug` chỉ được gán trên instance trong `__init__`, nên mỗi lời gọi ném `AttributeError`; trong `GPULockContext.__aexit__` lời gọi đó đứng trước `gpu_lock.release()`, nên khoá GPU không được nhả và `/clone`, `/inference` sau đó chờ mãi. `GET /health` trong `liva-voice/liva_api.py` đọc `VRAMManager.is_cuda_available` trên lớp, mà đó là `@property`, nên nhận về chính đối tượng property: không tuần tự hoá được thành JSON và luôn truthy (`voice_pipeline.py` vì vậy chọn `device="cuda"` cả khi không có CUDA). Không code nào của LIVA gọi dịch vụ này (grep `8765`, `liva_api` trong `liva-native-core/src`, `liva-ui/src`, `liva-desktop/src-tauri/src`: không có) | Đối chiếu bằng đọc code, chưa chạy dịch vụ; mã 500 của `/health` là suy từ code. Chi tiết: [liva-voice §9](../02-thanh-phan/09-liva-voice.md#9-hạn-chế-đã-biết). Cần chủ dự án quyết |
| U2 | Chạy bộ cài trên máy hoặc VM sạch thật | Cài bộ cài `npm run installer:windows:cuda` trên Windows chưa từng có LIVA, chưa có VC++ Redistributable và WebView2; ghi từng bước người dùng thấy gì vào một checklist "máy sạch" trong tài liệu vận hành. Checklist phải do chạy thử sinh ra, không suy từ code | Bản lưu trữ (U2, 05/08/2026) chỉ mô phỏng máy sạch bằng `PATH` rút gọn trên máy dev đã có sẵn VC++ và WebView2; không tài liệu sống nào ghi kết quả chạy trên máy sạch (grep "máy sạch", "WebView2" trong `docs/` ngoài lưu trữ: chỉ có mô tả cấu hình đóng gói ở [liva-desktop](../02-thanh-phan/07-liva-desktop-src-tauri.md)). Đường đóng gói còn ở `scripts/stage-cuda-redist.mjs` và `liva-desktop/src-tauri/tauri.conf.json` (`bundle.resources`, `webviewInstallMode`) | Cần máy Windows thật. Bản lưu trữ chốt gói CUDA khoảng 830 MB trước model vì cuBLAS là phụ thuộc cứng (U1c) |
| U15 | Nối `CodeAgent` vào LLM thật và đưa `evolution/` ra khỏi `experimental` | `liva-native-core/src/lib.rs#evolution` không còn sau `#[cfg(feature = "experimental")]`, hoặc có quyết định giữ gate ghi tại §4; một bug gieo sẵn được `LlmCodeAgent` vá khi chạy với backend `LocalRouter` và model thật, rồi `cargo test` xanh lại, chạy lại được bằng một lệnh | `pub mod evolution` lại nằm sau `experimental` từ `40e2e003` (25/09/2026; `5d75b13e` từng gỡ gate ngày 17/09). Test nghiệm thu `liva-native-core/tests/llm_code_agent_tests.rs#test_end_to_end_self_correction_fixes_real_compiler_error` dựng agent bằng `liva-native-core/src/evolution/mod.rs#LlmCodeAgent::new_custom` với câu trả lời viết sẵn, và cả file nằm sau `#![cfg(feature = "experimental")]` trong khi CI chỉ `cargo check` với feature đó (`.github/workflows/test.yml:134`) | Bản lưu trữ ghi "XONG 06/09/2026"; code ở HEAD không còn khớp lời ghi đó |
| U13 | Nghiệm thu đầu-cuối cho tầng L3 (trích bộ ba + PPR) | Qua binary thật (`node scripts/e2e-memory.mjs`, đã chuyển sang stdin ở N3): ba sự thật nói ở ba phiên khác nhau, câu trả lời ở lượt thứ tư nối được chúng; kiểm bằng nội dung câu trả lời, không bằng số dòng trong `l3_edges` | Ghi L3 có ở `liva-native-core/src/memory_consolidation.rs#process_pending_batch` (gọi `extract_triples`), truy hồi PPR có ở `liva-native-core/src/agent/graph/memory_scope.rs#recall_context_scoped`. Chưa có phép thử nào kiểm câu trả lời: `liva-native-core/tests/semantic_consolidation_tests.rs` chỉ kiểm bảng được ghi và đồ thị hội tụ | Bản lưu trữ ghi "XONG 06/09/2026" (`94bc221a`) nhưng chính nó viết "chưa chứng minh được điều đó thì L3 chỉ là schema". Hạn chế liên quan: [Bộ nhớ đa tầng §8](../01-kien-truc/03-kien-truc-bo-nho-da-tang.md#8-hạn-chế-đã-biết) |
| N4 | Dọn tàn dư WebSocket 8002 ở UI, `packages/liva-common` và lõi | `grep -rnE "ws://\|new WebSocket\|8002" liva-ui/src` không còn đường nối nào tới lõi, hoặc nhánh còn lại có ghi chú và test chứng minh nó không chạy trong Tauri; `origin_allowed` và `DEFAULT_WS_ALLOWED_ORIGINS` bị gỡ cùng test của chúng hoặc có call-site production; `vue-tsc` và `npm run test:coverage -w liva-ui` không tụt | `liva-ui/src/composables/useGateway.ts#connect` mở `ws://…:8002/ws`; `liva-ui/src/App.vue:164-165` (trong `onMounted`, mở WebSocket khi `platform.onGatewayReady` báo cổng > 0); `liva-ui/src/composables/useWidgetTransport.ts#useWidgetTransport` mở `ws://127.0.0.1:0/ws`; nhánh `wsRef` ở `liva-ui/src/composables/useVoicePipeline.ts:311`; kiểu `packages/liva-common/src/types/websocket.ts#WSClientEvent`; `liva-native-core/src/lib.rs#origin_allowed` chỉ được gọi trong `liva-native-core/src/lib_tests.rs`. `examples/gateway-quickstart.mjs` và các script e2e WebSocket mà `CLAUDE.md` liệt kê cũng gọi cổng đã xoá | Cần chủ dự án quyết chế độ trình duyệt (chạy `liva-ui` không có Tauri) còn cần không: bỏ WebSocket thì chế độ đó không có backend |
| N20 | Vệ sinh `crates/liva-cua`: test vào CI, allowlist mặc định không lẫn tên tiến trình dùng cho test | (a) Job Windows của `.github/workflows/test.yml` chạy `cargo test -p liva-cua` và xanh trên một PR thật (ghi run id vào §4); (b) `crates/liva-cua/src/types.rs#CuaConfig::default` không còn tên tiến trình chỉ dùng cho test, test nào cần thì tự dựng cấu hình riêng; có test khoá danh sách mặc định | Job Windows chỉ chạy `cargo test -p liva-native-core` và `cargo test -p liva-desktop` (`.github/workflows/test.yml`). Allowlist mặc định có `test.exe`, `test2.exe`, `app.exe`, `app2.exe`, `bank.exe`, `low.exe`, `med.exe`, `high.exe`, `sys.exe`, `storm.exe` bên cạnh `notepad.exe`, `calc.exe`, `msedge.exe`, `chrome.exe`, và lõi dùng nguyên mặc định qua `..Default::default()` | Hạn chế liên quan: [liva-cua §5](../02-thanh-phan/05-liva-cua.md#5-hạn-chế-đã-biết). Phần (a) phụ thuộc N1. Bỏ tên giả khỏi mặc định có thể làm đỏ test đang dựa vào nó: sửa test, không giữ tên giả trong mặc định |
| N2 | Các vấn đề của harness LLM và system prompt | Theo từng mục của [đề xuất harness và prompt](./02-de-xuat-harness-va-prompt.md); mục nào được nhận làm thì thêm một hàng `N…` riêng ở đây | Xem tài liệu đề xuất (đối chiếu ở `445e30ca`), không chép lại ở đây | Bao gồm phần ngân sách prompt mà bản lưu trữ ghi ở §1 (prompt nền đo 16/08/2026) |
| N10 | Prompt giữ tiền tố KV: ký ức vào lượt người dùng mới nhất, bỏ lược đồ công cụ ở đường chat, log số token dùng lại | Theo [thiết kế A](./02-de-xuat-harness-va-prompt.md): test dựng prompt hai lượt liên tiếp có ký ức khác nhau, lượt sau bắt đầu bằng trọn persona + lịch sử của lượt trước; ký ức chứa thẻ đóng hoặc dấu lượt không thoát khối; log có số token prompt, số token dùng lại, `dropped_slice_ids` | `liva-native-core/src/agent/graph/pipeline.rs:429-437` chèn ký ức ngay sau persona; `liva-native-core/src/lib.rs#handle_chat_completion_scoped` đặt `p3_recalled_facts` trước lịch sử và luôn thêm `p1_active_tool_schemas` | Làm số đo (A.5) trước để có số trước/sau. Hạn chế 8 của [tài liệu harness](../01-kien-truc/05-harness-va-system-prompt.md) |
| N11 | Huỷ theo lượt và lý do kết thúc lượt | Theo [thiết kế B](./02-de-xuat-harness-va-prompt.md): huỷ lúc lượt còn chờ khoá thì lượt kết thúc `aborted`; huỷ lúc rảnh không ảnh hưởng lượt sau; telemetry phân biệt `completed`/`aborted`/`error`/`max_tokens`/`interrupted` | `liva-native-core/src/llm/engine.rs#GeneratingGuard::enter` gọi `reset_cancel()`; lượt bị huỷ trả `Err` và bị ghi `err` trong `turn_telemetry`. Riêng đường thoại, từ `b27d1198`, `turn_ledger` đã phân biệt `aborted` với `error` | Hạn chế 5 và 11 của tài liệu harness. Phần ghi sổ cho đường chat thuộc N13 |
| N13 (phần còn lại) | Nối sổ `turn_ledger` vào đường chat gõ chữ, Telegram và API OpenAI; cặp sự kiện hỏi/quyết định | Phần còn lại của [thiết kế D](./02-de-xuat-harness-va-prompt.md): mỗi lượt qua `liva-native-core/src/lib.rs#handle_chat_completion_scoped` (chat, Telegram, OpenAI) mở và đóng một dòng `turn_ledger` với `entry_path` của đường đó, kèm test; `StopReason::MaxTokens` ánh xạ sang `outcome = 'max_tokens'`; cặp sự kiện hỏi/quyết định cho mỗi lần `ExecPolicy` trả `ask` | **Đã xong:** N13a `4f914ff8` (bảng `turn_ledger` ở migration 13, `liva-native-core/src/db/turn_ledger.rs#repair_open_turns` đóng lượt dở thành `interrupted` lúc khởi động, giả định một tiến trình chủ trên một file DB) và N13b `b27d1198` (đường thoại ghi sổ, `liva-native-core/src/agent/graph/turn_record.rs`). **Còn mở:** `turn_record` chỉ được dùng trong `liva-native-core/src/agent/graph/pipeline.rs` và `entry_path` cố định `voice` (`liva-native-core/src/agent/graph/turn_record.rs#VOICE_ENTRY_PATH`); `liva-native-core/src/lib.rs#handle_chat_completion_scoped` không ghi sổ; `reused_prefix_tokens`, `dropped_slices`, `partial_reply` luôn trống (`partial_reply` còn phải mã hoá hoặc cắt độ dài trước khi ghi); chưa có cặp sự kiện hỏi/quyết định | Cần cờ huỷ và lý do kết thúc lượt của N11 cho phần `aborted` của đường chat. Hạn chế 11 của tài liệu harness |
| N12 | Chọn công cụ bằng grammar, dùng chung tiền tố persona | Theo [thiết kế C](./02-de-xuat-harness-va-prompt.md): test dựng grammar cho 1, 3, 11 công cụ; `liva-native-core/src/bin/tool_calling_probe.rs` trên máy có model cho tỷ lệ `Unreadable` thấp hơn trên cùng bộ câu | `liva-native-core/src/llm/tool_calling.rs#select_tool` sinh không grammar với prompt không có persona; `liva-native-core/src/llm/sampler.rs#create_sampler` không có bước grammar | Chỉ ảnh hưởng `LIVA_TOOL_CALLING=1`. Hạn chế 9 của tài liệu harness |
| N16 | Lưu KV persona ra đĩa, nạp lại lúc khởi động và sau khi tráo | Theo [mục 3.8 kỹ thuật 2](./02-de-xuat-harness-va-prompt.md): file khoá theo model, mã token persona, kiểu KV và phiên bản crate; dãy token nạp lại khác tiền tố vừa token hoá thì bỏ file và warm-up như thường (có test); đo thời gian tới token đầu ở lần khởi động thứ hai | `liva-native-core/src/lib.rs` chỉ có `warm_up_router_prefix`, không có `state_seq_save_file`/`state_seq_load_file` nào trong `liva-native-core/src` | Sau N15 |
| N18 | Prefill theo khúc, huỷ được giữa chừng; lời gọi phụ không đè KV | Theo [mục 3.8 kỹ thuật 5 và 6](./02-de-xuat-harness-va-prompt.md): huỷ giữa một lượt nguội dừng trong khoảng một khúc `n_ubatch`; sau bộ chọn công cụ, tiến hoá hay thị giác, lượt chat kế tiếp vẫn dùng lại tiền tố persona | `liva-native-core/src/llm/engine.rs#LlamaRouterManager::generate_completion` prefill bằng một lần `decode`; bộ chọn công cụ, `liva-native-core/src/evolution/mod.rs` và đường thị giác sinh trên cùng chuỗi KV với prompt không có persona | Hạn chế 13 của tài liệu harness. Cần cờ huỷ theo lượt của N11 |
| U12 | Bật tool-calling do LLM dẫn theo mặc định, hoặc chốt giữ tắt | Một cổng rẻ đứng trước LLM (hướng của bản lưu trữ: tầng 0 `route_intent`, hoặc ngưỡng tương đối) được đo trên corpus của `tool_calling_probe` với router hiện tại: p50 độ trễ của câu trò chuyện không tăng đo được, câu cần tool vẫn chọn đúng; hoặc một quyết định "giữ tắt" ghi tại §4 kèm lý do | `liva-native-core/src/llm/tool_calling.rs#enabled` là `env_flag("LIVA_TOOL_CALLING", false)`. Lần đo cuối của bản lưu trữ (02/08/2026 tại `548dc06`) kết luận ngưỡng tuyệt đối không tách được câu trò chuyện khỏi câu cần tool | Chồng một phần với mục 2 của đề xuất harness (lược đồ công cụ luôn được chèn vào chat gõ chữ dù cờ tắt); làm mục đó trước |
| VC-4b | Đo lượt thoại thật bằng bốn mốc VC-4a | Lõi chạy với model STT, LLM, TTS thật, ít nhất 20 lượt; `node scripts/voice-turn-latency.mjs core.log` in p50/p95 cho `vad_end`, `stt_done`, `first_token`, `first_speaker_frame`, không lượt nào bị loại vì thiếu mốc; ghi số kèm máy, build và commit vào §2 | Mốc phát ở `liva-native-core/src/webrtc/pipeline.rs#TurnMilestone::fire`, bộ gom ở `scripts/voice-turn-latency.mjs#REQUIRED_MILESTONES`. Commit `2772cf35` ghi "Chưa đo lượt thoại thật (VC-4b): máy không có model" | Đo trên build release |
| U30 | A/B bằng mắt cho foot-plant của avatar | Chạy `npm run dev -w liva-ui`, mở `widget.html`, quay hai đoạn `idle → walk → run → stop` với `LIVA_FOOT_PLANT = true` và `false`; ghi kết luận còn hay hết khựng | Bản vá bỏ bù ngang đã có (`liva-ui/src/composables/footPlantIK.ts#FootPlantIK` trả `x: 0`, `z: 0`), công tắc ở `liva-ui/src/composables/useAvatarAnimation.ts#footPlantEnabled`; chưa có ghi nhận nào của người nhìn | Không tự động hoá được vì `requestAnimationFrame` dừng khi khung nhìn ẩn (bản lưu trữ, 07/08/2026). Chặn U33 |
| U32 | Retarget giữ đủ chuyển động thân trên | Danh sách xương điều khiển gồm cả chuỗi spine, shoulder, hand; một đoạn quay đặt cạnh bản cũ cho thấy thân trên chuyển động; `npm run test:coverage -w liva-ui` không tụt ngưỡng | `liva-ui/src/composables/mixamoRetarget.ts#CONTROLLED_BONES` có 11 xương (hai chân, hai tay, hips), không có spine, shoulder, hand và không lấy vị trí hips | Bản lưu trữ ước 2–4 ngày |
| U33 | Locomotion: nhịp cố định, blendspace, phase theo quãng đường | Lộ trình 20 giây `idle → walk → run → stop`: p95 khoảng khung < 20 ms, p99 < 33 ms; chân trụ trượt < 2 px/khung; không nhảy pelvis khi đổi chân; vị trí kết thúc tương đương ở lịch 30/60/120 Hz | Nhịp bước vẫn theo thời gian: `liva-ui/src/composables/useAvatarAnimation.ts#STRIDE_HZ` | Nhiều tuần; chỉ làm sau khi U30 xác nhận hết khựng |
| N21 | Quyết định giữ hay thay phần driver cấp thấp của `liva-cua` bằng Cua Driver (`trycua/cua`, giấy phép MIT) | Một quyết định viết ra (ở [tài liệu liva-cua](../02-thanh-phan/05-liva-cua.md) và ở §4), dựa trên phép thử: chạy Cua Driver như một MCP server qua `liva-native-core/src/mcp/client.rs#McpStdioClient::connect` trên Windows và macOS có giao diện thật, ba thao tác (liệt kê cửa sổ, click một nút, gõ chữ vào ô nhập) trên cùng một ứng dụng thử, so với `liva-cua` trên Windows: thành công hay không, có cướp focus không, độ trễ mỗi thao tác. Nếu thay: lớp an ninh của `liva-cua` (governor, dừng khẩn cấp, sổ kiểm toán) vẫn đứng trước mọi lệnh gửi sang driver, có test chứng minh | `liva-cua` chỉ chạy trên Windows; ngoài Windows nhiều phương thức của `Win32CuaDriver` là no-op trả `Ok(())` (`crates/liva-cua/src/lib.rs`), trong khi kế hoạch có bản macOS. Crate có 16.067 dòng trong `src/` và 17.302 dòng trong `tests/` (`wc -l`, 30/11/2026). Theo README `libs/cua-driver` của `trycua/cua` (đọc 30/11/2026): điều khiển ứng dụng native ở chế độ nền, giao tiếp MCP qua stdio, có e2e cho macOS, Linux và Windows | Cần máy có giao diện thật. Cài Cua Driver bằng script tải từ mạng: hỏi chủ dự án trước. Không cài tiện ích `cua-perception` (giấy phép AGPL-3.0-only). Cần chủ dự án quyết |
| N9 | Gỡ hoặc nối dây các màn dashboard chỉ giả lập | Mỗi nút sau hoặc gọi một lệnh lõi có handler (kèm test), hoặc bị gỡ khỏi giao diện: chạy truy vấn BI, đồng bộ Obsidian, kiểm skill, `start_voice_training`/`stop_voice_training` | `liva-ui/src/components/dashboard/BiAnalyticsView.vue#kpiData` và `liva-ui/src/components/dashboard/ObsidianVaultView.vue#notes` là dữ liệu cứng; `liva-ui/src/components/dashboard/SkillsView.vue#checkSkill` chỉ `setTimeout`; hai lệnh huấn luyện giọng không có trong `DASHBOARD_COMMANDS` (`liva-native-core/src/authorization/mod.rs`) | Danh sách đầy đủ ở [liva-ui](../02-thanh-phan/08-liva-ui.md) mục 5 và 8 |
| U16 | Video demo "không alt-tab", có hiện chi phí | Một lần quay liền mạch ≤ 90 giây, không cắt, ứng dụng nặng và dải `ResourceMeter` cùng khung hình, có ít nhất một lần cướp lời thành công; số đọc từ `get_system_status` | Dụng cụ có (`liva-ui/src/components/ResourceMeter.vue`); video chưa có | Chỉ chủ dự án quay được. Mục đích gốc là hồ sơ dự thi; tài liệu trình diễn 09/2026 đã vào `docs/99-luu-tru/trinh-dien-innostart-2026-09/`, nên cần chủ dự án xác nhận mục này còn cần không |
| U17b | Clone giọng từ file wav trong lõi (VieNeu) | Trước hết trả lời hai câu: upstream MOSS audio tokenizer có nhánh encode không, và VieNeu được train với speaker encoder nào. Sau đó: người chưa từng thấy LIVA, từ lúc mở app tới lúc nghe giọng mình, dưới 2 phút, không sửa cấu hình | `liva-native-core/src/tts/vieneu/mod.rs:16-17` ghi clone từ wav là việc sau. Nút `liva-ui/src/components/dashboard/VoiceManagementView.vue#startTraining` gửi `start_voice_training` mà lõi không có handler (grep trong `liva-native-core/src`: không có) | Bị chặn: thiếu model encode MOSS và speaker encoder 192 chiều. Gồm trụ "Giọng của bạn" của GĐ4. `liva-voice/` (Python) là một đường clone khác không nối vào lõi, xem N5 |
| U20 | Bộ nhớ thị giác offline, bước thu thập | Theo thứ tự: collector qua UIAutomation (không dùng `passive/hook.rs`); hỏi `is_capture_allowed` trước mỗi lần ghi; `is_capture_active` trả `true` thật khi đang ghi; xoá dữ liệu khi thu hồi; chỉ báo "đang ghi" thường trực trên widget | `liva-native-core/src/consent.rs#is_capture_active` luôn trả `false`: cổng đồng ý có, collector chưa có | Tuỳ chọn và đắt; xem §5 về `passive/` |
| U29 | Vòng lặp chủ động có ngân sách tick | LIVA tự mở lời đúng một lần trong một tình huống định trước mà không ai gõ gì, và governor cắt được vòng lặp khi tải GPU vượt ngưỡng — chứng minh bằng log | Không có vòng lặp chủ động trong `liva-native-core/src`: grep `proactive` chỉ thấy giá trị mặc định `proactiveEnabled: true` trong `liva-native-core/src/commands/config.rs#get_config`, không nơi nào đọc nó | Nhiều tuần. Gồm trụ "Chủ động" của GĐ4 |
| U23 (đuôi) | Kho skill SQLite chưa có màn hình và chưa có nội dung | Một quyết định: nối `skills:list` vào màn Kỹ năng kèm test vitest, hoặc gỡ 7 lệnh `skills:*` khỏi bề mặt lệnh | grep `'skills:` trong `liva-ui/src`: 0 kết quả; `liva-native-core/src/commands/skill_store.rs#skills_root` trỏ `skills/` (đổi bằng `LIVA_SKILLS_DIR`), thư mục này không có trong repo | Cần chủ dự án quyết |
| U7 (đuôi) | Mặc định `LIVA_TTS_VOICE_PATH` trỏ vào `node_modules` | Mặc định trỏ vào `models/` (cùng chỗ `LIVA_TTS_MODEL_PATH`) hoặc được `scripts/models.mjs` tải về; log khởi động của bản cài (không có `node_modules`) cho thấy Kokoro có voice embedding | `liva-native-core/src/boot.rs#build_app_state` dùng mặc định `node_modules/kokoro-js/voices/af_heart.bin` | Thiếu file không còn làm câm TTS (G3.9), chỉ mất backend Kokoro |
| G3.7 (đuôi) | Kiểm tự động các lệnh cần model sống | Có một job (bấm tay hoặc theo lịch) chạy qua binary thật với model các lệnh vision, TTS và `llm:embed`, kiểm nội dung trả về | `scripts/e2e-gateway-ci.mjs` chỉ gọi `chat:completion`, `llm:health_check` và `vision:ask` (trên debug trả lỗi có chủ đích) | Thấp; cần máy có model |
| 7.1 (đuôi) | Đổi số luồng LLM lúc chạy | Governor hạ được số luồng khi máy bận mà không nạp lại model, hoặc quyết định "không làm" ghi tại §4 | `liva-native-core/src/governor.rs:7-8` ghi số luồng nướng cứng lúc nạp model; `liva-native-core/src/llm/engine.rs#llm_thread_count` đọc `LIVA_LLM_THREADS` một lần | Thấp |
| U1 (đuôi) | Vision trên build debug | Thử `CFLAGS=/MD` và `CXXFLAGS=/MD` cho phần C++; nếu `vision:ask` chạy ở debug mà không sinh xung đột khác thì gỡ chặn, nếu không thì ghi "giả thuyết sai" vào §4 | `liva-native-core/src/llm/engine.rs#answer_with_image` trả "Vision requires a release build" khi `cfg!(all(windows, debug_assertions))` | Thấp; cần Windows |

Phát hiện ngày 30/11/2026 (chưa có hàng riêng):

- **`cargo test` trên macOS có nhiều lỗi sẵn có**, đa phần là test viết cho Windows; chưa đếm, nên không ghi số. Clippy cũng đỏ ở `crates/liva-cua` khi biên dịch ngoài Windows (xem hàng Clippy ở §2). Bản sửa CI nằm ở nhánh `fix-ci-red`, chưa vào `liva-body`; việc đưa nó vào thuộc N1. Hệ quả: cột cổng `rust/clippy` và `rust/cargo test` của các commit gần đây ghi `pre_existing`, tức chưa phân biệt được hồi quy với lỗi nền.
- **Bộ điều phối `scripts/orch/`** (chạy các worker và cổng kiểm tra) hiện chưa được commit. Đây là công cụ làm việc, không phải việc của sản phẩm nên không có hàng ở đây.

## 4. Đã đóng hoặc hết hiệu lực

"Đã xong" nghĩa là code ở HEAD khớp nghiệm thu và có commit hoặc phép kiểm ngày 30/11/2026 làm bằng chứng; "hết hiệu lực" nghĩa là thứ mục đó nhắm tới không còn tồn tại.

### 4.1 Từ backlog U1–U33

| ID | Kết luận | Bằng chứng |
|---|---|---|
| U1 | đã xong | `110587a4` (26/07/2026): `vision:ask` trả mô tả thật trên release. Phần debug còn lại ở U1 (đuôi) |
| U1a | đã xong | Phép đo CUDA 26/07/2026, không có code; kết luận dùng cho U1b |
| U1b | đã xong | Đo 26/07/2026; quyết định "một bản CUDA" thi hành 05/08/2026 qua `npm run installer:windows:cuda` và `scripts/stage-cuda-redist.mjs`, cả hai còn ở HEAD |
| U1c | đã xong | Kết quả âm tính: cuBLAS là phụ thuộc cứng; quy tắc rút ra ở §5 |
| U3 | đã xong | CLI `liva-native-core/src/preflight.rs`; màn hình UI `dce30da3` (`get_preflight_status` trong `liva-ui/src/composables/useGateway.ts`) |
| U4 | hết hiệu lực | Đã làm 26/07/2026; thư mục `docs/03-danh-gia/` mà mục này nhắm tới đã vào lưu trữ ở `d3f95987` |
| U5 | đã xong | `--strict-stale` và `stale-ok` trong `scripts/docs-check.mjs` (`e2ecdf1c`); CI dùng `--strict-stale=docs/01-kien-truc,docs/02-thanh-phan` (`.github/workflows/test.yml:33`) |
| U6 | đã xong | `AGENTS.md` trỏ đúng `docs/99-luu-tru/ke-hoach-da-hoan-thanh/LIVA_NATIVE_MIGRATION_PLAN.md` (kiểm 30/11/2026) |
| U7 | đã xong | `42f778e3`: vá nhiễm độc khoá trong g2p, test đầu vào rác; phần còn lại ở U7 (đuôi) |
| U8 | đã xong | `e2ecdf1c`: `liva-native-core/src/boot.rs#build_app_state` và `liva-native-core/src/boot.rs#spawn_background_services` dùng chung cho hai vỏ |
| U9 | đã xong | `42f778e3`: `liva-native-core/src/bin/ttft_bench.rs` |
| U10 | đã xong | `liva-native-core/src/lib.rs#handle_command` còn 11 dòng (đếm 30/11/2026); các miền lệnh ở `liva-native-core/src/commands/` |
| U11 | đã xong | `dce30da3`; chốt per-file cho `src/WidgetApp.vue` (lines 81) và chốt bù cho `useWidgetWindow.ts` trong `liva-ui/vitest.config.ts` |
| U17a | đã xong | `e2ecdf1c`; lệnh `voice:list_vieneu_voices` có trong `liva-native-core/src/authorization/mod.rs` |
| U18 | đã xong | `6cefd713`; nghiệm thu do người dùng chạy trên vỏ Tauri (26/07/2026), chưa có e2e máy đọc được |
| U19 | đã xong | `6b5b87b4`, `87bf2da6`: tool `control_volume`, `control_media`; độ sáng cố ý không làm |
| U21 | đã xong | `94bc221a`: bảng `turn_telemetry` ghi qua writer actor ở `liva-native-core/src/lib.rs#handle_chat_completion_scoped` (entry `chat`) và `liva-native-core/src/agent/graph/pipeline.rs` (entry `graph`); lệnh `telemetry:summary` ở `liva-native-core/src/commands/llm.rs`. Phép đo trên DB thật của bản lưu trữ dùng bộ WebSocket nên chưa chạy lại; số thật cần cho U14 |
| U22 | đã xong | `94bc221a`: `liva-native-core/src/active_recall.rs#try_intercept_turn` chặn trước LLM, mặc định tắt (`LIVA_ENABLE_ACTIVE_RECALL`) |
| U23 | đã xong | `dec1c142`: `liva-native-core/src/mcp/server.rs#list_skills` dùng chung cho `get_skills_list` và trạng thái hệ thống; phần còn lại ở U23 (đuôi) |
| U24 | đã xong | `95d641ab`: analyser nằm trong chuỗi của `useSpeakerPlayback` (`enableAnalyser`) |
| U25 | đã xong | `95d641ab`: `useVRM.ts` đã xoá, hàm thuần ở `liva-ui/src/utils/avatarMath.ts` |
| U26 | đã xong | `95d641ab`: `liva-native-core/src/tts/avatar_control.rs#is_viable_tag_prefix` |
| U27 | hết hiệu lực | Cổng WebSocket 8002 bị xoá ở `f041c087`; `examples/gateway-quickstart.mjs` còn nhưng gọi cổng đã xoá (thuộc N4) |
| U28 | đã xong | `95d641ab`: `liva-native-core/src/openai_api.rs`, bật bằng `LIVA_OPENAI_PORT`; `/v1/audio/transcriptions` cố ý chưa có (ghi trong doc-comment đầu file) |
| U31 | đã xong | `95d641ab`: `combineSkeletons` trong `liva-ui/src/composables/use3DModel.ts`, `ECO_FRAME_INTERVAL_MS = 33` |

### 4.2 Phát hiện phụ ở §1 của backlog cũ (không có số hiệu riêng)

| ID | Kết luận | Bằng chứng |
|---|---|---|
| S1 — lõi `abort()` vì `n_batch` mặc định 2048 | đã xong | `6138f57e`: `with_n_batch(target_n_ctx)` trong `liva-native-core/src/llm/engine.rs` |
| S2 — token ảnh không có trần, vision không qua `check_prompt_fits` | đã xong | `4ca6e8dd`: `liva-native-core/src/llm/engine.rs#answer_with_image` đặt `image_max_tokens: 2048` và gọi `check_prompt_fits` trên tổng token sau khi tokenize ảnh. Phép thử ảnh nhiều slice trên CUDA chưa chạy |
| S3 — `DynamicPromptAssembler` chưa nối | đã xong | `4ca6e8dd`: đường chat, thoại và `commands/llm.rs` đi qua `liva-native-core/src/llm/engine.rs#generate_budgeted_completion` và các biến thể; kích thước prompt nền thuộc N2 |
| S4 — bộ kiểm `e2e-memory` tìm plaintext trong cột đã mã hoá | đã xong | `406874c9`; script đã chuyển sang stdin ở N3 (`483af8fc`, xem §4.4) |
| S5 — 10 nhánh dispatch WebSocket nuốt `Err` | hết hiệu lực | `websocket.rs` đã xoá ở `f041c087` |
| S6 — hợp đồng `WSClientEvent` và các event "ma" | hết hiệu lực | Giao thức WebSocket đã xoá. `toggle_skill` đã nối (`liva-native-core/src/commands/config.rs`), `camera_frame`, `wake_word_triggered`, `test_all_skills` không còn được UI gửi; `start_voice_training` thuộc U17b; file kiểu còn sót thuộc N4 |
| S7 — `e2e-test-suite.mjs` xanh do cấu tạo | hết hiệu lực | Bộ viết lại thuật toán bằng JS đã được thay ở `63419b83`; bộ thay thế gọi gateway WebSocket đã xoá (`npm run test:e2e`, xem [Kiểm thử và CI §6](../03-phat-trien-van-hanh/04-kiem-thu-va-ci.md#6-hạn-chế-đã-biết)) |
| S8 — `.gitnexusrc` chưa commit | đã xong | `3688b5fb` |
| S9 — `docs-citations` hết heap vì `venv`; `liva-native-core/Cargo.lock` tồn dư | đã xong | `147f55c3`: `venv` có trong `IGNORE_DIRS` của `scripts/docs-citations.mjs`, file lock tồn dư đã xoá |
| S10 — `DEFAULT_ROUTER_MODEL` "lạc hậu" | hết hiệu lực | Lo ngại dựa trên router là Qwen3-VL; router đã đổi sang gemma-4-E4B ở `67231140`, nên `liva-native-core/src/paths.rs#DEFAULT_ROUTER_MODEL` khớp |
| S11 — `vec0_candidate_paths` ưu tiên đường dẫn cây mã nguồn | hết hiệu lực | sqlite-vec liên kết tĩnh từ `f5ef4b24` (`crates/liva-storage/src/sqlite_vec.rs#register_sqlite_vec`), không còn dò `vec0.dll` |
| S12 — ba test nhấp nháy | đã xong | Vá 29/07–01/08/2026, gồm `f5cbd269` cho `tu_choi_db_tu_tuong_lai`; quy tắc ở §5 |
| S13 — pre-commit không có cổng Rust | đã xong | `.husky/pre-commit` chạy `cargo fmt --all -- --check` khi có `.rs` được stage |
| S14 — khối máy sinh trong `AGENTS.md` gây cảnh báo lỗi thời | hết hiệu lực | Không tài liệu sống nào còn khai `AGENTS.md` trong `covers` (grep 30/11/2026) |
| S15 — tái lập `abort()` với model khác | hết hiệu lực | Nguyên nhân đã vá ở gốc (S1) |
| S16 — `DEFAULT_TOP_K` nhỏ hơn số tool | đã xong | `liva-native-core/src/llm/tool_calling.rs#DEFAULT_TOP_K` = 11 |
| S17 — ba lỗi ngoài WebSocket vá ngày 16/08/2026 | đã xong | `TempFileGuard` trong `liva-native-core/src/telegram.rs`; chunk stream không phải JSON được ghi `warn` ở `liva-desktop/src-tauri/src/lib.rs`; listener stream trong `liva-ui/src/composables/useGateway.ts` chỉ huỷ ở nhánh lỗi hoặc khi `done` |

### 4.3 Từ lộ trình sửa lỗi GĐ0–GĐ4 và hướng dẫn F1–F7

| ID | Kết luận | Bằng chứng |
|---|---|---|
| G0.1 (= F2) | đã xong | `ef7c344f`: `liva-native-core/src/llm/engine.rs#check_prompt_fits` và `liva-native-core/src/agent/state.rs#trim_history` |
| G0.2 | đã xong | `5fc8e2db`: `liva-native-core/src/db.rs#run_migrations`; `SCHEMA_VERSION` hiện là 12 |
| G0.3 (= F4 lớp 1 và lớp 2) | hết hiệu lực | Allow-list `Origin` và phương án token phiên đều dành cho cổng WebSocket 8002, xoá ở `f041c087`; hàm còn sót thuộc N4 |
| G0.4 | đã xong | `0b6560ad`: `liva-native-core/src/paths.rs#validate_model_path` |
| G0.5 (= F5) | đã xong | `bf173412`: `env_flag("LIVA_DB_IN_MEMORY", …)` |
| G0.6 | đã xong | `51e381cf` cho binary (`liva-native-core/src/lib.rs#db_error_hint`); hộp thoại lỗi boot ở vỏ Tauri `2f8026e9` |
| G0.7 | đã xong | `0b6560ad`: `/ls`, `/cat` của Telegram đi qua `liva-native-core/src/mcp/server.rs#resolve_path` |
| G1.1–G1.2 | đã xong | 21/07/2026; `README.md` không còn "TTFT < 100 ms" hay "decoupled contexts" (grep 30/11/2026: 0) |
| G1.3–G1.4 | đã xong | 21/07/2026; tài liệu thời Node.js ở `docs/99-luu-tru/kien-truc-nodejs-v29/` |
| G1.5 | đã xong | `data/models.config.json`, `data/skill_whitelist.json` không còn (kiểm 30/11/2026) |
| G1.6 | đã xong | `.env.example` không còn khoá `NATIVE_*` (grep 30/11/2026: 0); nguồn sự thật cho `LIVA_*` là `liva-native-core/src/main.rs` |
| G2.1 (= F1) | đã xong | 21/07/2026; khoá hội thoại nay là `conversation_id` truyền vào `liva-native-core/src/webrtc/voice_coordinator.rs#VoiceCoordinator::new` |
| G2.2 | đã xong | 22–23/07/2026; consumer projection `liva-native-core/src/memory_consolidation.rs#process_pending_batch` |
| G2.3 | đã xong | `3e1bab4b`: `liva-native-core/src/db.rs#MEMORY_VECTOR_DIM` = 384 và `liva-native-core/src/db.rs#check_vector_dim` |
| G2.4 (= F3) | đã xong | `d1a6a82b`: `liva-ui/src/utils/voiceFrame.ts#serializeVoiceFrame`; trong Tauri, mic đi qua `invoke('voice_mic_chunk')`, nhánh WebSocket thuộc N4 |
| G2.5 | đã xong | `e2ecdf1c`: `liva-native-core/src/boot.rs#build_app_state` |
| G2.6 | đã xong | 21/07/2026; `liva-native-core/src/telegram.rs#route_input_to_agent` gọi `handle_chat_completion_scoped` |
| G2.7 | đã xong | `21b6f282`: `mcp:list_tools`, `mcp:call_tool` trong `liva-native-core/src/commands/mcp.rs` |
| G2.8 | đã xong | `9d1fa7a0`, mở rộng ở `87bf2da6`: `liva-native-core/src/agent/graph/intent.rs#route_intent` |
| G2.9 | đã xong | `8e7511f1`: `VisibleOutputFilter` trong `liva-native-core/src/llm/output_filter.rs` |
| G3.1 | đã xong | `510c9e2c`: gỡ crate `webrtc`, `signaling.rs`, `prng.rs`, `feed_rtp_pcm` |
| G3.2 | đã xong | `4c08f18a`: feature `experimental`; `passive/` và `evolution/` vẫn sau feature đó (xem U15) |
| G3.3 | đã xong | `liva-computer-use/` và `tests/memory_stress_benchmark.ts` không còn (kiểm 30/11/2026) |
| G3.4 | đã xong | `2ce3a6bd`; không còn `#![allow(dead_code)]` trong `liva-native-core/src` (grep 30/11/2026) |
| G3.5 | đã xong | Các gate (fmt, clippy `-D warnings`, `vue-tsc`, độ phủ, `cargo deny`, e2e stdin) đều có trong `.github/workflows/test.yml`; việc làm cho chúng xanh thuộc N1 |
| G3.6 | đã xong | `bc215922`: không còn `#[path = "../…"]` trong `liva-native-core/src/bin` |
| G3.7 | đã xong | `2ce3a6bd`: bảng test `handle_command` không cần model và 8 test cho `VoiceFrame::decode`; phần cần model sống ở G3.7 (đuôi) |
| G3.8 | đã xong | 21/07/2026 (`.gitnexusignore`, index có PDG) |
| G3.9 | đã xong | `bc215922`: `TtsManager::from_bin` không còn đòi `af_heart.bin` |
| G3.10 | đã xong | `caf77b8f`: reset VAD/denoiser ở ranh giới phiên (nay trong `liva-native-core/src/webrtc/session.rs`). Mối lo M1 (mutex nhiễm độc) đóng bằng hàm lấy khoá phục hồi poison trong `liva-native-core/src/tts/audio.rs`, không cần `parking_lot` |
| G4 "Thấy màn hình" | đã xong | 7.3, mục "Canh chừng màn hình" và lỗi vision ở debug được báo rõ; phần debug ở U1 (đuôi). Hai trụ còn lại của GĐ4 nằm trong U29, U20 ("Chủ động") và U17b ("Giọng của bạn") ở §3 |
| 7.1 | đã xong | `733ea1b1` (CPU), `584fbfe9` (GPU); mặc định số layer GPU nay theo VRAM (`liva-native-core/src/boot.rs#gpu_layers_mac_dinh`); phần còn lại ở 7.1 (đuôi); heuristic GPU của governor đã xong ở N7 (§4.4) |
| 7.2 | đã xong | Đo 22/07/2026: VieNeu không phải nút thắt; bỏ `clone` KV cache ở `531713db` |
| 7.3 | đã xong | `91bbdfa8`: `vision:capture` trả PNG |
| F6 | hết hiệu lực | Vòng dispatch WebSocket nuốt `Err` đã bị xoá cùng cổng 8002 (`f041c087`) |
| F7 | đã xong | `b2980514`; nay qua `liva-native-core/src/agent/graph/memory_scope.rs#recall_context_scoped` và `liva-native-core/src/agent/graph/memory_scope.rs#persist_turn_scoped` ở cả ba cửa vào |

### 4.4 Từ các hàng N của đợt đối chiếu 30/11/2026

Cột "Bằng chứng" chỉ ghi điều đã kiểm được ở code và test; phép thử cần model thật, GPU hay máy Windows mà chưa chạy thì ghi rõ là chưa chạy.

| ID | Kết luận | Bằng chứng |
|---|---|---|
| N3 | đã xong (script); chưa chạy với model thật | `483af8fc`: `scripts/e2e-memory.mjs` tự spawn binary qua `scripts/lib/stdin-client.mjs`, không còn cổng mạng, `LIVA_DB_PATH` trên đĩa (file tạm), thiếu model thì thoát mã 2 kèm thông báo (đọc từ comment đầu script). Cổng của commit chỉ là `node --check`. Chưa chạy 6/6 với model LLM và embedding thật, nên mốc ở §2 vẫn trống |
| N6 | đã xong | `e0cd2dc3`: `liva-voice/liva_api.py` mặc định bind `127.0.0.1` (cả `run_server` lẫn `--host`); `voice_name` và đường dẫn được kiểm ở `liva-voice/src/safety.py`; `liva-voice/tests/test_safety.py` gồm các ca `..`, `%2E%2E` đã giải mã, dấu phân cách, symlink thoát gốc (`python/unittest liva-voice=ok` theo thân commit). Test kiểm hàm an toàn, không gửi `DELETE` HTTP thật; lượt phản biện của commit ghi "CẦN SỬA". Chi tiết: [liva-voice](../02-thanh-phan/09-liva-voice.md) |
| N7 | đã xong | `b7f6be83`: `liva-native-core/src/governor.rs#liva_dang_dung_gpu` lấy `n_gpu_layers` thật của model đã nạp, chỉ khi chưa nạp model mới rơi về `LIVA_LLM_N_GPU_LAYERS`; có hai unit test (`liva_dang_dung_gpu_khi_da_nap_model`, `liva_dang_dung_gpu_khi_chua_nap_model`). Còn một khoảng ngắn lúc nạp model lần đầu hàm có thể trả `false` (ghi ở [tổng quan](../01-kien-truc/01-tong-quan-va-tam-nhin.md)) |
| N14 | đã xong (code và test đơn vị); chưa thử trên Qwen3-VL | `3e4a3ba1`: `liva-native-core/src/llm/engine.rs#max_new_tokens` (trần = nhỏ nhất của `n_ctx − prompt − 1`, `LIVA_LLM_MAX_TOKENS`, `max_tokens` của request, tối thiểu 1), `liva-native-core/src/llm/engine.rs#StopReason`, cờ `can_shift_kv` từ `rope_type()`, `liva-native-core/src/llm/engine.rs#prune_keep_position` (không nhỏ hơn tiền tố warm-up), `liva-native-core/src/openai_api.rs#doc_tran_token` và `liva-native-core/src/openai_api.rs#finish_reason` (`"length"`). Chưa chạy một câu trả lời dài trên máy có Qwen3-VL để xác nhận lõi không còn chết; trần của request chưa áp cho chat gõ chữ ngoài API OpenAI và cho đường thị giác. Hạn chế 10 của [tài liệu harness](../01-kien-truc/05-harness-va-system-prompt.md) |
| N17 | đã xong một phần: `trim_messages` | `fd23ca0c`: `liva-native-core/src/agent/state.rs#trim_messages` cắt theo bậc xuống `cap / 2` và giữ ranh giới lượt; test 15 và 40 lượt chứng minh số lần đổi tin đầu ít hơn hành vi cũ và bị chặn trên. `cap / 2` chưa đo, chưa đo số token prefill tiết kiệm, test không dựng prompt thật để kiểm "tiền tố trọn". `liva-native-core/src/llm/prompt/dynamic_prompt.rs#DynamicPromptAssembler::compile_exact_budgeted_prompt` vẫn bỏ từng lát cũ khi vượt ngân sách token; phần đó chưa có hàng riêng, theo dõi ở N2. Hạn chế 14 của tài liệu harness |
| N13a | đã xong | `4f914ff8`: migration 13 tạo `turn_ledger`, `liva-native-core/src/db/turn_ledger.rs#repair_open_turns` đóng lượt dở thành `interrupted` lúc khởi động (`liva-native-core/src/boot.rs#build_app_state`); giả định một tiến trình chủ trên một file DB. Phần còn lại ở N13 (§3) |
| N13b | đã xong | `b27d1198`: nút `chat_completion` của đường thoại mở và đóng một dòng `turn_ledger` ở mọi lối ra (`liva-native-core/src/agent/graph/turn_record.rs`). Đường chat, Telegram, OpenAI chưa nối: còn ở N13 (§3) |
| N15 | đã xong; chưa chạy với model thật | `9d4ba960`: `liva-native-core/src/llm/engine.rs#LlamaRouterManager::swap_model_blocking` nạp lại model cũ khi nạp model đích lỗi, chỉ để engine trống khi cả hai cùng lỗi; hai chỗ gọi `maybe_auto_swap_blocking` (`liva-native-core/src/lib.rs#handle_chat_completion_scoped`, node `chat_completion` trong `liva-native-core/src/agent/graph/pipeline.rs`) ghi `tracing::warn!` thay vì `let _ =`; test với bộ nạp giả lập, không cần GGUF |
| N8 | đã xong; chưa thử trên bản build Tauri thật | `f2227448`: `liva-ui/src/composables/useWidgetTransport.ts#useWidgetTransport` gửi `chat:completion` qua luồng mảnh của Tauri và chuyển kết quả lệnh tới handler của widget; `liva-ui/tests/components/WidgetAppTauri.test.ts` đi qua đường Tauri (không dùng `MockWebSocket`). vue-tsc, ESLint, vitest 629/629 xanh ngày 30/11/2026 trên macOS |

## 5. Không làm

Các quy tắc dưới đây lấy từ §0, §1 và §9 của backlog cũ cùng §10 của lộ trình sửa lỗi, đã kiểm lại là còn áp dụng ở HEAD. Quy tắc cũ "đừng viết thêm tài liệu mới" hết hiệu lực sau khi tài liệu được dựng lại ở `d3f95987`; thay bằng quy tắc đầu tiên dưới đây.

### 5.1 Quy trình

- **Đừng mở backlog thứ hai.** Việc còn mở chỉ nằm ở đây; đề xuất harness ở [tài liệu đề xuất](./02-de-xuat-harness-va-prompt.md). Lý do: backlog cũ tự mâu thuẫn ở ba nơi (`CLAUDE.md`, `docs/README.md`, `docs/99-luu-tru/README.md`) chính vì có nhiều nơi ghi trạng thái.
- **Đừng sửa file trong `docs/99-luu-tru/`.** Snapshot có ngày mô tả code của quá khứ; sửa cho khớp HEAD là làm sai sử liệu.
- **Đừng tự chạy `git commit`, `push`, `pull`.** Đó là hành động của người dùng (`AGENTS.md`).
- **Đừng sửa một symbol khi chưa chạy `impact()`.** `CLAUDE.md` bắt buộc; nhiều symbol ở §3 (`handle_chat_completion_scoped`, `build_app_state`) có nhiều người gọi.
- **Đừng gộp mã nguồn và tài liệu vào một commit** khi file mã nằm trong `covers` của một tài liệu: sha trong front-matter không thể trỏ vào commit đang tạo, nên cổng đỏ ngay sau khi push. Commit mã trước, tài liệu sau.
- **Đừng đổi `commit:` khi không sửa nội dung.** Chỉ đọc diff thì dùng `stale-ok:`; đổi `commit:` là khẳng định một lần đối chiếu không có thật.
- **Đừng gộp nhiều hàng vào một lần sửa.** Mỗi hàng có nghiệm thu riêng; gộp lại thì cổng đỏ không chỉ ra hàng nào hỏng.
- **Đừng sửa `README.md` trước khi code đã đúng.** Viết cho một hành vi sắp đổi chỉ thêm một vòng lệch nữa.
- **Đừng quảng cáo năng lực [MỘT PHẦN] như đã có** — cụ thể "giọng của bạn" (U17b) và "chủ động" (U29). "Đang phát triển" thì được.

### 5.2 Đo lường

- **Đừng tin số cũ ở §2.** Chạy lại lệnh; mốc cũ chỉ để so.
- **Đừng hạ ngưỡng độ phủ** trong `liva-ui/vitest.config.ts` để cổng xanh. Re-base chốt per-file chỉ khi đặt chốt bù cho file nhận code, đúng quy tắc ghi tại chỗ trong file đó.
- **Đừng nới thời gian chờ cho test nhấp nháy.** Tách phép khẳng định khỏi phần không phải phép đo; retry có hạn và vẫn panic khi hết hạn (cách đã vá S12). Nới ngưỡng biến cổng thành vô dụng.
- **Đừng chạy các cổng nặng song song.** `cargo test` cùng `cargo clippy` giẫm fingerprint của nhau; MSVC cạn bộ nhớ khi chạy cạnh vitest; máy cạn khả năng spawn tiến trình — cả ba từng cho lỗi giả trông như build gãy ở HEAD.
- **Đừng đọc exit code sau pipe hay kết luận trên output đã cắt.** `cmd | tail; echo $?` trả exit của `tail`; `rustfmt --check` đọc stdin luôn trả 0; `| tail -50` từng cắt mất binary 586 test. Ghi đủ output ra file rồi mới tổng hợp.
- **Đừng coi grep một tên hàm trong một file là đã truy đường gọi.** Muốn biết một đường có được chắn không thì phải lần chuỗi gọi (bài học của S2).
- **Đừng tin thông báo lỗi của công cụ trước khi kiểm mã nguồn,** và kiểm `mtime` khi cây làm việc đang bị sửa song song: hai lần đo trùng khít cùng nằm trước một lần sửa không chứng minh gì.
- **Đừng tính một cổng luôn xanh là bằng chứng.** Phải hỏi "nó có bao giờ đỏ được không, và nó im lặng bỏ qua bao nhiêu" (ba lần "xanh giả" của dự án: `tsc` kiểm 0 file, vitest không áp ngưỡng, `docs-citations` bỏ qua 39 %).
- **Đừng dọn `unwrap()` trong `#[cfg(test)]`, và đừng đếm `unwrap()` trần làm chỉ số độ bền.** Trong test, panic là cơ chế báo lỗi; ở code thường, U7 đã cho thấy 30 điểm là `Regex::new(<hằng>)` không đầu vào nào kích hoạt được.
- **Đừng dựng bộ đo trước khi thử tắt nghi can có công tắc một dòng.** Bật/tắt rồi nhìn rẻ hơn và quyết định hơn (U30).

### 5.3 Kỹ thuật và sản phẩm

- **Đừng bỏ `liva-native-core/src/crypto.rs#DEFAULT_ENCRYPTION_KEY`.** `liva-native-core/src/lib.rs#resolve_and_rekey` dùng nó làm khoá cứu để giải dữ liệu cũ rồi mã lại dưới khoá thiết bị; bỏ đi thì dữ liệu trên máy chưa rekey không mở được.
- **Đừng bật lại `passive/hook.rs`** (keylogger toàn hệ thống, vẫn sau `experimental`: `liva-native-core/src/lib.rs#passive`). Hook bàn phím cấp OS có thể khiến anti-cheat khoá máy người chơi game; thu thập cho U20 phải qua UIAutomation và cổng đồng ý `liva-native-core/src/consent.rs`, không bao giờ bật im lặng.
- **Đừng thêm tool có hậu quả không đảo ngược** (xoá file, gửi tin, mua bán) vào `liva-native-core/src/llm/tool_calling.rs#NATIVE_AUTOEXEC`; ranh giới chọn/chạy tồn tại để chặn đúng chuyện đó.
- **Đừng dùng `/DELAYLOAD` cho cuBLAS.** Nó đổi lỗi khởi động rõ ràng (exit 127) thành tiến trình chết im lặng ở phép nhân ma trận đầu tiên của vision (U1c).
- **Đừng ghim `CUDAARCHS=120a-real` cho bản phát hành.** Ghim bỏ hết PTX nên card đời khác không nạp được kernel; mức tiết kiệm đo trên máy dev không nói gì về tương thích (U1b, 05/08/2026).
- **Đừng làm nhịp "va chạm" của giao thức học NEO.** Model 2–4B có thể tự tin bảo người dùng sai khi họ đúng — tệ hơn không dùng gì (U22).
- **Đừng làm Motion Matching hay PFNN cho locomotion.** Dự án có đúng sáu clip trong `liva-ui/public/animations/mixamo/` (đếm 30/11/2026); U33 giải cùng vấn đề với công sức nhỏ hơn.
- **Đừng tiết kiệm bằng cách hạ frame rate của avatar đang hiển thị.** Sàn hiện là `ECO_FRAME_INTERVAL_MS = 33`; muốn tiết kiệm thì hạ DPR, tắt antialias, giảm tần suất spring bone.
- **Bốn thứ không lấy từ proj-airi:** DuckDB-WASM/pglite làm bộ nhớ (LIVA đã có SQLite trong lõi Rust); Electron (đã có Tauri v2); TTS cloud nhiều nhà cung cấp (ngược luận điểm chạy offline); nuôi nhánh Live2D ngang VRM (thêm nợ, không thêm năng lực).

Một việc không thuộc phạm vi phiên làm việc nên không có hàng ở §3: xin đưa LIVA vào danh sách `awesome-ai-vtubers` là hành động phát ra ngoài repo, chủ dự án tự quyết.

## Liên quan

- [02-de-xuat-harness-va-prompt.md](./02-de-xuat-harness-va-prompt.md) — vấn đề và thiết kế cho harness LLM, system prompt (hàng N2)
- [../99-luu-tru/bao-cao-lich-su/05-nang-cap-toan-dien.md](../99-luu-tru/bao-cao-lich-su/05-nang-cap-toan-dien.md) — backlog U1–U33 cũ, đóng băng
- [../99-luu-tru/bao-cao-lich-su/03-lo-trinh-sua-loi-va-nang-cap.md](../99-luu-tru/bao-cao-lich-su/03-lo-trinh-sua-loi-va-nang-cap.md) — lộ trình GĐ0–GĐ4 và F1–F7 cũ, đóng băng
- [../03-phat-trien-van-hanh/04-kiem-thu-va-ci.md](../03-phat-trien-van-hanh/04-kiem-thu-va-ci.md) — các job CI và hiện trạng đo được (N1, §2)
- [../02-thanh-phan/09-liva-voice.md](../02-thanh-phan/09-liva-voice.md) — dịch vụ nhân bản giọng nói Python (N5, N6)
- [../01-kien-truc/03-kien-truc-bo-nho-da-tang.md](../01-kien-truc/03-kien-truc-bo-nho-da-tang.md) — bộ nhớ L0–L3 (U13)
- [../01-kien-truc/05-harness-va-system-prompt.md](../01-kien-truc/05-harness-va-system-prompt.md) — harness và persona as-built
- [../README.md](../README.md) — mục lục và quy ước tài liệu
