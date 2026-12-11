---
title: "Nghiên cứu toàn bộ Lyra (11/12/2026): thu hẹp phạm vi, đo thật, kịp cốc v1"
updated: 2026-12-11
commit: c5cc194f
status: living
covers:
  - crates/liva-cup-bridge/src/upstream.rs
  - liva-ui/src/composables/useWidgetTransport.ts
  - data/liva-config.json
---

# Nghiên cứu toàn bộ Lyra: thu hẹp phạm vi, đo thật, kịp cốc v1

Tài liệu này lưu báo cáo "Nghiên cứu toàn bộ dự án Lyra" mà chủ dự án gửi ngày 11/12/2026. Báo cáo rà cả dự án theo 8 phần: lõi AI, giọng nói, bộ nhớ và bảo mật, giao diện và avatar, cốc, vòng tay, kỹ thuật và phát hành, phạm vi đồ án kèm lộ trình tới 28/02/2027. Kết luận chính của báo cáo: chốt đồ án là **"Lyra Cốc v1"** (cốc Pi 5 + lõi trên PC), sửa sớm các chỗ mã chạy khác lời README và dashboard, và dồn thời gian còn lại cho việc đo trên Pi thật (nhiệt, nguồn, khử vọng, từ đánh thức).

**Nguồn và giới hạn.**

- Báo cáo là một tệp Markdown 421 dòng, do một đợt nghiên cứu tự động làm trên bản clone nông của `main` ở commit `c5cc194f` (08/12/2026). Đợt đó không chạy Lyra, Pi 5 hay model thật nào. Mọi số đo hiệu năng trong báo cáo là số repo tự ghi.
- Từ mục [Báo cáo gốc](#báo-cáo-gốc) trở đi là lời của báo cáo, giữ nguyên nội dung. Chỉ có năm chỗ đổi:
  1. 123 liên kết GitHub tới chính repo (82 tệp và thư mục khác nhau) đổi thành đường dẫn tương đối. Cả 82 đích đều có thật ở `c5cc194f`.
  2. Liên kết tới thư mục Mixamo đổi thành đường dẫn trong backtick, vì PR #269 (chưa merge) xoá cả thư mục đó.
  3. Bốn liên kết tới báo cáo nằm ngoài repo (hai báo cáo mô hình 3D, hai báo cáo vòng tay) đổi thành tên báo cáo.
  4. Tên trường đổi thành "trường", vì repo công khai. "Bạn" đổi thành "chủ dự án".
  5. Cột `#` của danh sách việc hợp nhất ở Phần 8 đổi thành mã `R8-1`…`R8-26`, theo cách đặt tên đề xuất của các tài liệu nghiên cứu trước.
- Ngày ghi tài liệu này, `origin/main` vẫn ở `c5cc194f`, nên mã báo cáo đọc chính là mã hiện tại trên `main`. 12 khẳng định mà các việc P0 dựa vào đã được kiểm lại trên mã ([Phần 0.1](#01-kiểm-lại-trên-mã-ở-c5cc194f)).
- **Chưa đề xuất nào vào [lộ trình](./01-lo-trinh.md).** Quyết định `QD-DO-AN` mà báo cáo đề nghị vẫn chưa chốt. Các câu hỏi chờ chủ dự án nằm ở [Phần 0.3](#03-câu-hỏi-chờ-chủ-dự-án).

## Phần 0. Đối chiếu sau ngày chụp (11/12/2026)

### 0.1 Kiểm lại trên mã ở `c5cc194f`

| # | Báo cáo nói | Kết quả kiểm | Neo |
|---|---|---|---|
| 1 | HELLO của cầu nối cốc không khai `hardware_aec` | Đúng. Danh sách capability có 5 mục: `mic_in`, `speaker_out`, `viseme`, capability MCP và capability trạng thái mic. Lõi chỉ tắt AEC3 phần mềm cho phiên cốc khi thấy chuỗi `hardware_aec` | `crates/liva-cup-bridge/src/upstream.rs#run_pinned_session`, `liva-native-core/src/cup/audio.rs#CupAudioSession::start`, hàm `VoiceSessionOptions::cup` trong `liva-native-core/src/webrtc/session.rs` |
| 2 | Lõi chạy temperature 0,7 và top_p 0,9 dù dashboard hiện 0,3 | Đúng về kết quả. Sửa một chi tiết: lõi đọc cả `temperature` lẫn `top_p` từ payload, không chỉ `temperature`, và không đọc `maxTokens`. Widget không gửi trường nào trong số đó, nên mọi lượt rơi về mặc định | `liva-native-core/src/lib.rs#handle_chat_completion_scoped`, `liva-native-core/src/llm/prompt/persona.rs#TEMP_DEFAULT`, `liva-native-core/src/llm/prompt/persona.rs#TOP_P_DEFAULT` |
| 3 | Chat gõ chữ chỉ gửi câu hiện tại | Đúng. Payload chỉ có một tin `role: 'user'` và `stream: true` | `liva-ui/src/composables/useWidgetTransport.ts#buildChatCompletionPayload` |
| 4 | RAG loại 5 lượt gần nhất, ngưỡng cosine 0,832 | Đúng, cả hai là hằng mặc định | `liva-native-core/src/agent/graph/memory_scope.rs#DEFAULT_RAG_EXCLUDE_RECENT_TURNS`, `liva-native-core/src/agent/graph/memory_scope.rs#DEFAULT_RAG_MIN_SIMILARITY` |
| 5 | Config mặc định bật geolocation và VieNeu | Đúng: `geolocationEnabled: true`, `vieneuEnabled: true` | `data/liva-config.json` |
| 6 | README quảng cáo hàng đợi LLM ưu tiên là "Default" và ghi workspace có "seven members" | Đúng, cả hai câu còn nguyên trong `README.md` | `README.md` |
| 7 | Smart Turn chỉ chốt sớm khi p > 0,92; VAD chốt hết lượt sau 448 ms | Đúng | `liva-native-core/src/webrtc/voice_coordinator.rs#VoiceCoordinator::ingest_mic_chunk`, `liva-native-core/src/webrtc/turn_taking.rs` |
| 8 | Không có `rust-toolchain.toml`, không có Dependabot | Đúng: không có `rust-toolchain*` ở gốc, không có `.github/dependabot.yml` | — |
| 9 | 6 file Mixamo FBX nằm trong repo công khai | Đúng: git theo dõi `idle`, `jump`, `run`, `thinking`, `walk`, `wave` `.fbx` trong `liva-ui/public/animations/mixamo/` | — |
| 10 | Hồ sơ `pi`: render scale 0,75, trần 30 FPS, tắt MSAA | Đúng trên `main` | `liva-ui/src/cup/cupRenderProfile.ts#CUP_PI_MAX_RENDER_SCALE`, `liva-ui/src/cup/cupRenderProfile.ts#CUP_PI_MAX_FPS`, `liva-ui/src/cup/cupRenderProfile.ts#PI_AVATAR_RENDER_PROFILE` |
| 11 | `liva-cup-bridge` không có mã từ đánh thức | Đúng: tìm `wake` (không phân biệt hoa thường) trong `crates/liva-cup-bridge/src/` không ra kết quả nào | — |
| 12 | Khoảng 282 nghìn dòng Rust | Đúng: `git ls-files '*.rs'` cộng lại 282.133 dòng | — |

### 0.2 Chỗ báo cáo đã cũ hoặc chưa biết

Báo cáo chụp `main` ngày 08/12. Một số việc diễn ra sau đó, hoặc nằm trên nhánh và PR chưa merge, nên báo cáo không thấy.

- **"Cốc chưa từng chạy trên Pi 5 thật" giờ chỉ còn đúng một nửa.** Pi 5 và đồ đợt 1 về ngày 08/12, không phải 10/12 như backlog ghi. Ngày 09/12 Pi chạy Raspberry Pi OS Trixie và dựng Lyra bằng GPU trên một màn HDMI thường, đặt ngoài vỏ. Số đo của lead trong báo cáo hub `lead_PI_K74_0912` (ngoài repo): 30 FPS ổn định, vẽ khoảng 1 ms mỗi khung, stress 4 nhân lên 51 °C, quạt quay từ khoảng 49 °C. Trên màn 50 Hz với trần 60, Lyra đạt p50 46 FPS ở 38–41 °C. Nhưng các phép đo mà báo cáo coi là rủi ro số một và số hai vẫn chưa làm: chưa đo trong vỏ, chưa có màn DFR1262 và mic XVF3800 (cả hai thuộc đợt 2), chưa đo nguồn hay khử vọng. Kết luận của [Phần 5](#phần-5-cốc-lyra-phần-mềm-gần-xong-phần-cứng-chưa-từng-bật) vì vậy vẫn đứng.
- **Hồ sơ vẽ trên Pi sắp đổi.** Sau phép đo K74, PR #264 (chưa merge) đổi hồ sơ `pi` sang render scale 1,0 có MSAA và bỏ nạp `idle.fbx`. PR #265 (chưa merge) nâng trần cốc lên 60 FPS và cho vẫy tay bằng `wave.vrma`. Như vậy một clip VRMA tự làm sẽ được dùng lúc chạy lần đầu, một phần của khuyến nghị ưu tiên 2 ở Phần 4.
- **Mixamo.** PR #269 (chưa merge) gỡ 6 clip Mixamo FBX khỏi repo. Mô hình `pio` và `live2d.min.js` thì chưa PR nào gỡ.
- **Mô hình 3D.** Bản tổng kết nhân vật 3D trong repo là tài liệu 15 (PR #270, chưa merge). Ngày 11/12, việc dựng thử Lyra bằng VRoid (thẻ K93) đã được giao cho máy case qua hub điều phối.
- **Mốc 4 có việc đang dở mà báo cáo không nhắc.** PR #260 (nháp, K89) là bước 1 của N44: bộ phân tích câu lệnh tiếng Việt ngoại tuyến bằng Rust, đặt trong `liva-cup-bridge`. PR #250 (K81) là bước 0 của N43: bộ lọc nhiễu góc nhìn người xem.
- **Vỏ cốc rev 6.2.1.** Báo cáo nói đúng là bản vẽ chưa vào repo. Bảng dự toán linh kiện (ngoài repo) đã theo rev 6.2.1 từ tối 10/12.
- **Vòng tay.** Repo riêng (private) đã được tạo ngày 11/12. Đã chốt vi điều khiển nRF52840 và IMU LSM6DSO, bỏ MPU6050. Hướng này khớp khuyến nghị của [Phần 6](#phần-6-vòng-tay-lyra-ý-nghiên-cứu-hay-nhưng-không-thuộc-cổng-cốc).
- **Tên repo.** Repo đổi thành `DuongNAD/Lyra` ngày 11/12, và PR #268 (chưa merge) đổi các liên kết theo tên mới. Tài liệu này dùng đường dẫn tương đối nên không bị ảnh hưởng.

### 0.3 Câu hỏi chờ chủ dự án

Các câu dưới đây chưa ai trả lời. Ghi lại để chủ dự án quyết khi muốn, không cần trả lời ngay.

1. Có chốt `QD-DO-AN` như báo cáo đề nghị không: đề tài "Lyra Cốc v1", phần trong và ngoài phạm vi chấm như [Phần 8](#phần-8-phạm-vi-đồ-án-và-lộ-trình-tới-28022027).
2. Hạn nộp và ngày bảo vệ thật của trường là ngày nào. Báo cáo lưu ý hạn có thể sớm hơn 28/02/2027.
3. Đồ án làm nhóm hay cá nhân.
4. Linh kiện còn thiếu: Pi 5 và đồ đợt 1 đã về ngày 08/12. Màn DFR1262, mic XVF3800 và loa thuộc đợt 2. Chưa ghi nhận ngày về của đợt 2 và của camera Module 3 Wide.
5. Lấy đề xuất `R8-*` nào lên lộ trình. Quy tắc hạn mức của lộ trình chỉ cho lấy hai đề xuất đầu bảng. Riêng các việc sửa chỗ giao diện hay tài liệu nói sai (`R8-2`, `R8-3`, `R8-4`) thuộc ngoại lệ mà `QD-BACKLOG-OWNER` đã duyệt ngày 06/12 (xem [tài liệu 14](./14-de-xuat-backlog-lyra.md)).

## Báo cáo gốc

**Tóm tắt.** Lyra (repo `DuongNAD/LIVA`, bản `main` commit `c5cc194` ngày 08/12/2026) là một trợ lý AI chạy cục bộ có phần lõi mạnh hơn hẳn mức đồ án sinh viên thường gặp: khoảng **282 nghìn dòng Rust**, khoảng **3.040 hàm test Rust** và **1.139 test giao diện với độ phủ 94%**, model Gemma 4 E4B chạy ngay trong tiến trình có tái dùng KV cache, đường thoại tiếng Việt đủ khâu (VAD, khử ồn, khử vọng, Parakeet, Piper/VieNeu, ngắt lời), bộ nhớ lai có mã hoá, và giao thức Body Link dùng mTLS + SPAKE2 cho cốc. Điểm yếu không nằm ở chỗ thiếu tính năng mà ở ba chỗ khác. Một là **tài liệu và giao diện nói nhiều hơn code làm**: README quảng cáo hàng đợi ưu tiên nhưng đường chat thật chỉ dùng một khoá chung, dashboard hiện temperature 0,3 nhưng lõi luôn chạy 0,7, chat gõ chữ chỉ gửi đúng câu hiện tại, và cầu nối cốc không khai `hardware_aec` nên tiếng có thể đi qua ba lớp khử vọng chồng nhau. Hai là **thiếu số đo đáng tin**: chưa có độ trễ đầu cuối bản release trên máy Windows chỉ có CPU, ngưỡng bộ nhớ được chọn trên chính tập dùng để báo cáo, kết quả đo không được commit vào repo, và mức chênh 87,0% với 77,8% của bộ 36 việc vẫn nằm trong khoảng tin cậy. Ba là **cốc chưa từng chạy trên Pi 5 thật**, trong khi 5/8 việc của Mốc 4 cần Pi và chỉ còn khoảng 11 tuần tới cổng 28/02/2027. Khuyến nghị chính: chốt đồ án là **"Lyra Cốc v1" = cốc Pi 5 + lõi trên PC**, đưa CUA, Android, Messenger, nhóm `experimental` và vòng tay ra ngoài phạm vi chấm; sửa các chỗ "nói khác làm" ngay trong tuần đầu; dồn cuối tháng 12 và tháng 1 cho đo nhiệt, nguồn, khử vọng và từ đánh thức trên Pi thật; và biến các bộ đánh giá sẵn có (36 việc, 60 kịch bản bộ nhớ, WER FLEURS) thành phần trình bày chính cho hồ sơ data science, có khoảng tin cậy và chạy lại được.

**Cách đọc nhãn.** Dữ kiện không gắn nhãn là **đã kiểm**: nhóm nghiên cứu đã đọc trực tiếp trong mã ở commit `c5cc194` hoặc đã mở trang nguồn được dẫn. **[chưa kiểm]** nghĩa là chỉ lấy từ tài liệu trong repo hoặc nguồn phụ, chưa đối chiếu với mã hay chạy thử. **[suy luận]** là nhận định của nhóm nghiên cứu. Trong đợt này không ai chạy được Lyra, Pi 5 hay model thật, nên mọi số đo hiệu năng đều là số do repo tự ghi. Liên kết repo trỏ tới nhánh `main` và có thể đã đổi sau 08/12/2026.

| Phần | Tình trạng trong một câu | Việc gấp nhất |
|---|---|---|
| 1. Lõi AI | Cache KV và ngân sách prompt làm rất kỹ; gọi công cụ tắt mặc định vì gọi nhầm 27% | Cho widget gửi lịch sử, đọc temperature từ config, sửa README |
| 2. Giọng nói | Đủ khâu, WER FLEURS 12% với Parakeet; wake word chưa dùng được, chưa đo đầu cuối trên Pi | Đo đầu cuối và WER trên giọng hội thoại thật, bật/tắt khử ồn |
| 3. Bộ nhớ, bảo mật, CUA | Truy xuất lai, fact hai mốc thời gian và mã hoá đều tốt; đo mới dừng ở truy hồi; CUA là bộ thực thi an toàn, chưa phải agent | Tách dev/test cho bộ K50 và commit kết quả; siết quyền sau khi đọc màn hình |
| 4. Giao diện, avatar, 3D | Bộ vẽ VRM mạnh; avatar không biểu cảm khi nói, 28 clip VRMA chưa dùng, asset chưa rõ quyền | Nối thẻ cảm xúc cho lượt thoại; chuyển sang VRMA, gỡ Mixamo |
| 5. Cốc Lyra | Phần mềm gần đủ, mới chạy trong container arm64; Mốc 4 xong 3/8 | Soak nhiệt, khoá cấu hình nguồn, giữ một lớp khử vọng trên Pi thật |
| 6. Vòng tay Lyra | Chưa có dòng mã nào trong repo; đã quyết tách repo riêng | Giữ ngoài đồ án, chỉ làm phần mềm ở repo riêng tới sau cổng |
| 7. Kỹ thuật, phát hành | CI 4 workflow chặt nhưng hay đỏ vì toolchain trôi; chưa từng có GitHub Release | Ghim toolchain, bật branch protection, phát hành `v0.9.0-coc` chưa ký |

## Phần 1. Lõi AI: cache làm giỏi, nhưng agent đang tắt và README nói quá

### Hiện trạng

Lyra chạy **gemma-4-E4B-it bản QAT `UD-Q4_K_XL`, khoảng 4,2 GB**, ngay trong tiến trình lõi Rust qua crate `llama-cpp-2` (Cargo.lock khoá bản 0.1.156), kèm projector ảnh `mmproj-F16.gguf`. Model "expert" 12B có trong cấu hình nhưng **không có trong manifest tải** ([data/liva-config.json](../../data/liva-config.json), [07-nghien-cuu-llm-nho-tieng-viet.md](./07-nghien-cuu-llm-nho-tieng-viet.md)). Ngữ cảnh mặc định 4.096 token, KV cache lượng tử Q8_0 cho cả K và V, số luồng bằng nửa số luồng logic và kẹp trong khoảng 4 đến 8. Offload GPU theo kiểu **tất cả hoặc không**: lõi chỉ đẩy 99 lớp lên GPU khi VRAM trống lớn hơn model + mmproj + 2 GiB (khoảng 7,2 GiB với E4B có thị giác), còn lại chạy CPU toàn phần ([boot.rs](../../liva-native-core/src/boot.rs)). Template chat được viết tay, không chạy Jinja trong GGUF; lõi chỉ đọc template để nhận ra họ ChatML hay Gemma 4, nên đổi sang Llama 3 hay Phi-4-mini bằng cách thay file sẽ không chạy đúng. Chế độ suy nghĩ không bật. Sampler gồm top_k 40, top_p 0,9, min_p 0,05, temperature 0,7, không có phạt lặp ([sampler.rs](../../liva-native-core/src/llm/sampler.rs)).

Một lượt chat đi theo **hai harness khác nhau**. Đường thoại đi qua `StateGraph`: bảng từ khoá `route_intent` (không tốn token) rẽ sang nhánh nhanh cho thị giác, thời tiết, âm lượng, nhà thông minh, soạn tin, hoặc vào nhánh chat có checkpoint theo hội thoại, cắt lịch sử 20 tin, RAG, sinh câu, đọc TTS theo mệnh đề và phục hồi khi bị ngắt lời. Chat gõ chữ, Telegram và API OpenAI lại đi qua `handle_chat_completion_scoped`: mã tuần tự, không định tuyến, không chạy công cụ, không checkpoint ([05-harness-va-system-prompt.md](../01-kien-truc/05-harness-va-system-prompt.md) §1-2) [chưa kiểm từng nhánh, đã đối chiếu tên hàm]. Prompt được dựng theo các "lát" ưu tiên P0 đến P4 trong ngân sách 3.583 token, đo bằng tokenizer thật. Persona `PERSONA_LIVA` chỉ khoảng **568 token**, và prompt đầu cuối đã giảm từ 2.829 xuống 564 token ([01-lo-trinh.md](./01-lo-trinh.md) hàng N2) [chưa kiểm]. Khối ký ức RAG được đặt **sau** câu người dùng để giữ nguyên tiền tố KV. Persona được làm nóng rồi lưu thành file `.kvseq`, nên lượt đầu của lần khởi động thứ hai giảm từ 4.974 ms xuống 413 ms (macOS M5, bản debug, một lần đo) [chưa kiểm]. Số prefill CPU x86 duy nhất trong repo là **khoảng 43 token/s** (i5-14600KF, 8 luồng) ([07-nghien-cuu-llm-nho-tieng-viet.md](./07-nghien-cuu-llm-nho-tieng-viet.md) §2.2) [chưa kiểm].

Phần "agent" thực chất là bảng từ khoá cộng **một lần chọn đúng một công cụ**. Khi bật `LIVA_TOOL_CALLING` (mặc định `false`), LLM chọn trong 11 công cụ native cộng công cụ MCP ngoài bằng một hợp đồng tự chế gồm hai dòng `TOOL:`/`ARGS:`, ép bằng grammar GBNF, không có vòng lặp nhiều bước ([tool_calling.rs](../../liva-native-core/src/llm/tool_calling.rs)). Quyết định giữ tắt `QD-U12-GIU-TAT` dựa trên số đo: bật lên làm câu chat thuần chậm thêm **1.015,7 ms p50** ngay cả trên RTX 5060 Ti, và **3/11 câu trò chuyện (27,3%) gọi nhầm công cụ tự chạy**, ví dụ "hôm nay thế nào" gọi `get_weather` ([01-lo-trinh.md](./01-lo-trinh.md) hàng U12) [chưa kiểm]. Client MCP chỉ có transport stdio, giao thức `2024-11-05`, chỉ dùng `tools/list` và `tools/call` ([mcp/client.rs](../../liva-native-core/src/mcp/client.rs)); "MCP server" native thực chất là danh sách công cụ trong tiến trình.

Quanh lõi có bốn mảnh phụ. Governor chế độ chơi game hạ priority khi có cửa sổ fullscreen hoặc CPU/GPU của tiến trình khác vượt ngưỡng, và nạp lại model với 0 lớp GPU khi vào game ([governor.rs](../../liva-native-core/src/governor.rs)). API tương thích OpenAI chỉ mở khi đặt cả cổng lẫn token từ 32 ký tự, kiểm `Host` loopback, chặn `Origin` trình duyệt, không hỗ trợ `tools` ([openai_api.rs](../../liva-native-core/src/openai_api.rs)). Bot Telegram là opt-in và từ chối tất cả khi allow-list rỗng. Messenger (lái Chrome qua CDP; chính mã tự ghi "Meta cấm tự động hoá" và chưa kiểm trên DOM thật) cùng nhóm `experimental` (tự sửa code, hook bàn phím/chuột, swarm; 1.544 dòng) đã nằm ngoài build mặc định ([messenger.rs](../../liva-native-core/src/integrations/messenger.rs)).

### Chỗ tài liệu lệch code

| Tài liệu hoặc giao diện nói | Code thực tế | Nguồn |
|---|---|---|
| README: "Prioritized LLM queue (High / Normal / Low, cancellable generation) - Default" | Mọi đường chat lấy thẳng `Arc<Mutex<LlamaRouterManager>>`; `LlmActor` có dựng nhưng không nằm trên đường chat; tài liệu crate tự thừa nhận | [boot.rs](../../liva-native-core/src/boot.rs), [03-liva-llm.md §6](../02-thanh-phan/03-liva-llm.md) |
| Dashboard hiện temperature 0,3, topP 0,9, maxTokens 2048 | Widget chỉ gửi `messages` + `stream`; lõi chỉ đọc `temperature` từ payload, nên mọi lượt chạy 0,7 / 0,9 | [useWidgetTransport.ts](../../liva-ui/src/composables/useWidgetTransport.ts), [lib.rs](../../liva-native-core/src/lib.rs) |
| README: API OpenAI bật bằng `LIVA_OPENAI_PORT` | Cần thêm `LIVA_OPENAI_TOKEN` từ 32 ký tự | [openai_api.rs](../../liva-native-core/src/openai_api.rs) |
| README: geolocation và VieNeu là opt-in | Config mặc định để `geolocationEnabled: true`, `vieneuEnabled: true`; digest/proactive qua Telegram/Zalo bật sẵn | [data/liva-config.json](../../data/liva-config.json) |
| Backlog BL-60: chưa công cụ nào chấm câu trả lời của model thật | Lộ trình N80 đã báo pass@1 87,0% trên 36 việc chấm bằng code [suy luận: BL-60 viết trước N80] | [14-de-xuat-backlog-lyra.md](./14-de-xuat-backlog-lyra.md), [01-lo-trinh.md](./01-lo-trinh.md) |
| "Hỗ trợ MCP" | Chỉ stdio, chỉ tools, bản `2024-11-05`, gọi công cụ tắt mặc định | [mcp/client.rs](../../liva-native-core/src/mcp/client.rs) |

### Điểm yếu và rủi ro

Rủi ro số một là **độ trễ trên CPU**. Với khoảng 43 token/s prefill, một lượt nguội vài nghìn token mất hàng chục giây; một chú thích cũ trong `engine.rs` ghi 101 đến 149 s cho persona 2.239 token ở 4 luồng trước khi rút gọn [chưa kiểm]. Các số đẹp sau tối ưu (lượt ấm khoảng 1,3 đến 2,5 s) đều đo trên macOS M5 bản debug, nên **chưa có số bản release trên máy Windows chỉ có CPU**, đúng loại máy mà người chấm có thể dùng [chưa kiểm]. Kiểu offload tất cả hoặc không làm một máy 6 đến 8 GB VRAM đang chạy game hay đang giữ STT/TTS trên GPU rơi thẳng xuống CPU [suy luận].

Rủi ro số hai là **trải nghiệm khác lời hứa**. Widget gửi đúng câu hiện tại, còn RAG lại loại 5 lượt gần nhất cùng hội thoại (`LIVA_RAG_EXCLUDE_RECENT_TURNS = 5`), nên chat gõ chữ gần như không nhớ câu vừa nói, và câu hỏi nối tiếp kiểu "thế còn cái kia?" sẽ mất ngữ cảnh [suy luận, chưa chạy thật]. Người chấm thường thử chat gõ chữ trước tiên, nên đây là lỗi dễ lộ nhất.

Thứ ba, bộ chọn công cụ dùng hợp đồng tự chế với một model đã được huấn luyện cho định dạng gọi công cụ gốc của nó, và lựa chọn từ LLM vẫn được tự chạy các công cụ có tác dụng phụ như `control_media` [suy luận]. Thứ tư, hai harness là nợ kiến trúc: tính năng thêm vào đường thoại thường không có ở đường chữ (định tuyến, công cụ, checkpoint). Thứ năm, chưa có bộ đánh giá chất lượng câu trả lời tiếng Việt đủ lớn để chứng minh bất kỳ thay đổi model hay prompt nào; nhiều số đo trong repo là "một lần chạy, một máy, bản debug", và tài liệu tự ghi rõ điều đó ([05-harness-va-system-prompt.md](../01-kien-truc/05-harness-va-system-prompt.md) §8). Giấy phép model thì không còn là rủi ro lớn, vì Gemma 4 là thế hệ Gemma đầu tiên phát hành theo **Apache 2.0** ([Google Open Source Blog](https://opensource.googleblog.com/2026/03/gemma-4-expanding-the-gemmaverse-with-apache-20.html)).

### So với bên ngoài

Gemma 4 ra ngày 02/04/2026 với bốn cỡ; E4B có khoảng 4,5B tham số hiệu dụng, ngữ cảnh 128K, function calling gốc, nhận ảnh và âm thanh tới 30 s ([model card gemma-4-E4B-it](https://huggingface.co/google/gemma-4-E4B-it), [Google blog](https://blog.google/innovation-and-ai/technology/developers-tools/gemma-4/)). Google khuyến nghị temperature 1,0, top_p 0,95, top_k 64, khác cả 0,7 của lõi lẫn 0,3 của dashboard. Ứng viên đáng thử trong cùng họ là Nemotron-SEA-LION-v5-E4B: theo bảng SEA-HELM mà repo trích, model này đạt 69,46 điểm tiếng Việt, cao nhất nhóm từ 12B trở xuống, đổi lại mất thị giác và không có bản QAT [chưa kiểm, số lấy từ tài liệu repo]. Qwen3.5-4B (Apache-2.0) có MMMLU 76,1, ngang Gemma 4 E4B, nhưng kiến trúc lai Gated DeltaNet không cắt lùi được trạng thái, nên **mất lợi ích tái dùng tiền tố KV** mà Lyra dựa vào, và chế độ suy nghĩ bật mặc định ([Qwen/Qwen3.5-4B](https://huggingface.co/Qwen/Qwen3.5-4B)).

Các dự án ngoài đi hướng ngược lại. llama.cpp đã đưa client MCP và vòng lặp agent vào WebUI từ 06/03/2026 ([aiproductivity.ai](https://aiproductivity.ai/news/llamacpp-merges-mcp-support-agentic-loop/), nguồn thứ cấp). Một thử nghiệm Goose + MCP với model cục bộ cho thấy **chính Gemma 4 E4B gọi được chuỗi công cụ đúng thứ tự** khi host dùng định dạng gốc, nhưng cảnh báo lỗi im lặng, tức trả lời tự tin mà không gọi công cụ ([AAIF](https://aaif.io/blog/can-mcp-help-a-small-local-model-shine-hands-on-with-goose)). OpenClaw khi dùng model cục bộ đòi ngữ cảnh từ 64K token ([Ollama docs](https://docs.ollama.com/integrations/openclaw%20)), gấp 16 lần `n_ctx` của Lyra. Spec MCP hiện hành là `2026-07-28` và có mục tương thích ngược với các bản dựa trên bắt tay ([MCP Versioning](https://modelcontextprotocol.io/docs/learn/versioning.md)), nên client `2024-11-05` vẫn nói chuyện được với đa số server stdio. Kết luận [suy luận]: hướng "luật trước, LLM sau" của Lyra là đúng cho CPU chậm và cho trợ lý thoại; chỗ cần sửa là chất lượng bộ chọn công cụ, không phải triết lý thiết kế.

### Khuyến nghị theo thứ tự ưu tiên

| Ưu tiên | Việc | Vì sao, xong khi nào |
|---|---|---|
| 1 | Dựng bộ đánh giá tiếng Việt trước mọi thay đổi model hay prompt: mở rộng 36 việc lên 100 đến 150, chạy k=5, báo pass@1, pass^k, p50/p95 độ trễ, khoảng tin cậy | Mọi khuyến nghị dưới đây cần số để chứng minh; đây cũng là phần data science mạnh nhất |
| 2 | Sửa "nói khác làm": widget gửi lịch sử (hoặc lõi dựng lịch sử từ `turn_ledger`); lõi đọc temperature/topP/maxTokens từ config và chọn mặc định bằng bộ ở mục 1 (so 0,3 / 0,7 / 1,0); sửa README về hàng đợi và token OpenAI; đưa geolocation, VieNeu về opt-in | Người chấm thấy ngay; công sức nhỏ |
| 3 | A/B trong họ Gemma 4: E4B QAT (giữ), SEA-LION-v5-E4B, E2B QAT; chưa đổi sang Qwen3.5; đọc giấy phép bản tinh chỉnh trước khi đưa vào manifest | Không phải đổi template, tokenizer hay cơ chế cache |
| 4 | Gọi công cụ: giữ tắt, nhưng A/B định dạng gốc của Gemma 4 với hợp đồng `TOOL:/ARGS:`; chỉ gọi bộ chọn khi `route_intent` thấy tín hiệu; bỏ tự chạy công cụ có tác dụng phụ khi LLM chọn | Đo lại đúng hai chỉ số của U12 (độ trễ, tỉ lệ gọi nhầm) |
| 5 | Đo bản release trên một máy Windows chỉ có CPU và một máy GPU tầm trung; log `llama_print_system_info`; thử offload một phần | Có số thật cho chương hiệu năng |
| 6 | Cắt Messenger, `experimental`, expert 12B, Zalo/email digest khỏi phạm vi; dần gộp hai harness quanh một engine lượt chung | Kiến trúc gọn, dễ trình bày |

## Phần 2. Giọng nói: đủ khâu, nhưng chờ hết lượt quá lâu và chưa đo đầu cuối

### Hiện trạng

Toàn bộ đường thoại chạy trong lõi Rust qua ONNX Runtime (crate `ort`) trên PC. Bảng dưới tóm tắt từng khâu như mã hiện tại.

| Khâu | Engine | Mặc định | Điểm đáng chú ý |
|---|---|---|---|
| VAD | Silero VAD v6 (2,3 MB) | Bật | Khung 32 ms; chốt hết lượt sau 448 ms im lặng ([vad.rs](../../liva-native-core/src/webrtc/vad.rs)) |
| Khử ồn | GTCRN (0,5 MB) | Bật nếu có file | Âm đã khử ồn đi vào cả VAD, bộ đệm lượt (tức STT) và wake ([voice_coordinator.rs](../../liva-native-core/src/webrtc/voice_coordinator.rs)) |
| Khử vọng | Sonora (WebRTC AEC3 thuần Rust) + WASAPI loopback | Bật trên Windows | Tắt riêng cho phiên cốc nếu cốc khai `hardware_aec` ([session.rs](../../liva-native-core/src/webrtc/session.rs)) |
| STT tiếng Việt | Parakeet-CTC 0.6B Vietnamese, ONNX FP32 2,48 GB | Bật khi có model | Chạy cả câu sau khi VAD chốt; dỡ khỏi RAM khi rảnh ([stt/mod.rs](../../liva-native-core/src/stt/mod.rs)) |
| STT streaming, tiếng Anh, wake | Nemotron 3.5 ASR 0.6B INT4 (0,79 GB) | Bắt buộc | Ngôn ngữ cố định theo `lang_id`, không tự nhận dạng |
| TTS | Piper `vi_VN-vais1000-medium` (63 MB); VieNeu-TTS v3 Turbo (opt-in, có nhân bản giọng); Kokoro dự phòng | Piper | Chuỗi dự phòng VieNeu, rồi Piper, rồi Kokoro |
| Hết lượt | Smart Turn v3.2 CPU (8,7 MB) | Bật (profile full) | Chỉ chốt sớm khi p > 0,92 ([turn_taking.rs](../../liva-native-core/src/webrtc/turn_taking.rs)) |
| Ngắt lời | Ngưỡng 300 ms + 30 lệnh dừng ngắn | Bật | Kiểm tiếng vọng để không tự ngắt chính mình |
| Wake word | `WakeGate`: off / asr_prefix / trained_model / hybrid | Tắt | File classifier không tải được ([wake.rs](../../liva-native-core/src/wake.rs)) |

Số đo có trong repo khá ít và phần lớn đã cũ. WER trên 100 câu đầu FLEURS tiếng Việt (04/08/2026): **Parakeet 12,00%, p50 667 ms; Nemotron 15,01%, p50 3.772 ms**; phép đo gọi thẳng STT, không đi qua khử ồn hay khử vọng ([wer-fleurs-vi.md](../99-luu-tru/bao-cao-lich-su/wer-fleurs-vi.md)). Smart Turn trên 1.004 mẫu tiếng Việt (toàn giọng tổng hợp) đạt accuracy 79,68%, nhưng ở ngưỡng 0,90 recall chỉ **33,5%**, tức chỉ khoảng một phần ba lượt đã xong được chốt sớm ([08-nghien-cuu-luot-noi-tieng-viet.md](./08-nghien-cuu-luot-noi-tieng-viet.md) §11). Chú thích trong `vad.rs` ghi ngắt lời qua loa ngoài + AEC ở ngưỡng 300 ms: 0/20 lần tự ngắt do vọng, p50 333 ms; đường cốc 12/12 lần xả loa, p50 347 ms [chưa thấy file số liệu thô]. Lộ trình ghi một phép đo toàn chuỗi cốc ngày 05/12 với n=23: thời gian tới âm thanh đầu (TTFA) **p50 1.727 ms, p95 2.255 ms**, ngắt lời tới xả loa p50 441,8 ms ([01-lo-trinh.md](./01-lo-trinh.md) §2) [chưa kiểm loại build và máy], trong khi tài liệu SLO giọng nói (30/07) vẫn ghi chưa có baseline trên bản Tauri release ([voice-slo.md](../99-luu-tru/bao-cao-lich-su/voice-slo.md)).

Với cốc, Pi 5 chỉ là "thân": mic PCM 16 kHz mono đi qua Body Link về PC, PC chạy toàn bộ VAD, STT, LLM, TTS rồi gửi tiếng và khẩu hình về. `VoiceSessionOptions::cup` chỉ ghi đè khử vọng, nên **GTCRN vẫn chạy cho phiên cốc** chồng lên khử ồn của XVF3800 ([session.rs](../../liva-native-core/src/webrtc/session.rs)). Loa phải cắm vào bo XVF3800 để khử vọng phần cứng có tín hiệu tham chiếu, và tài liệu triển khai ghi rõ "chưa chạy trên Pi 5 thật" ([RUNBOOK.md](../../deploy/cup/RUNBOOK.md)).

### Chỗ tài liệu lệch code

| Tài liệu nói | Code hoặc số đo thực tế | Nguồn |
|---|---|---|
| README: "Denoising before VAD" | Âm sau GTCRN đi vào cả VAD, STT và wake | [voice_coordinator.rs](../../liva-native-core/src/webrtc/voice_coordinator.rs) |
| Chú thích `stt/parakeet.rs`: "FLEURS-vi WER ~5.15%" | 5,15 là số LSVSC; FLEURS do repo đo là 12,00% | [parakeet.rs](../../liva-native-core/src/stt/parakeet.rs) |
| Manifest: nhóm `turn-shadow` tắt mặc định | Mã bật mặc định | [models-manifest.json](../../data/models-manifest.json), [session.rs](../../liva-native-core/src/webrtc/session.rs) |
| `teamwork_projects/liva_voice_enhancement`: E2E p50 372,4 ms, "Parakeet streaming first chunk 77,4 ms", WER 6,2% | Parakeet không chạy streaming trên đường thoại; VAD cần ít nhất 192 ms + Smart Turn hoặc 448 ms; WER đo thật là 12,00%; không có dữ liệu thô | [E2E_LATENCY_BENCHMARK_REPORT.md](../../teamwork_projects/liva_voice_enhancement/E2E_LATENCY_BENCHMARK_REPORT.md) |
| Spec Body Link: VieNeu xuất 24.000 Hz | Mã và tài liệu 06 ghi VieNeu 48 kHz | [10-body-link-spec.md](./10-body-link-spec.md) |
| Tài liệu 06 (30/11): nghi lỗi bộ đệm Parakeet R3-1 | Đã sửa ở commit hiện tại, có test riêng | [stt/mod.rs](../../liva-native-core/src/stt/mod.rs) |
| Thư mục `omnivoice_poc` | Không phải OmniVoice (k2-fsa) mà là POC style vector Kokoro-82M qua Python; 0% thành công khi chạy song song 5 | [omnivoice_poc](../../teamwork_projects/omnivoice_poc) |

Báo cáo trong `teamwork_projects` nguy hiểm nhất: nếu trích nhầm vào báo cáo đồ án, người chấm hỏi lại là lộ ngay. Văn phong và cách trình bày gợi ý đó là báo cáo do AI sinh [suy luận].

### Điểm yếu và rủi ro

Ước lượng từ mã [suy luận]: từ lúc người dùng ngừng nói tới lúc có văn bản mất khoảng **0,7 đến 1,2 s** (448 ms chờ im lặng cho phần lớn lượt, cộng 0,5 đến 0,7 s Parakeet chạy cả câu), chưa tính thời gian LLM ra token đầu và TTS. Chỗ chờ dài nhất là ngưỡng Smart Turn 0,92 quá bảo thủ cho tiếng Việt.

Khử ồn đứng trước STT là rủi ro chất lượng: khử ồn phi tuyến thường làm giảm độ chính xác ASR, và chính XMOS bỏ khử ồn khỏi kênh ASR của XVF3800 vì lý do này ([XMOS ASR guide](https://www.xmos.com/documentation/XM-014888-PC/html/modules/fwk_xvf/doc/user_guide/08_automatic_speech_recognition.html)). Mọi số WER đang có đều đo không qua GTCRN, nên có thể không đại diện cho đường thật [suy luận]. Parakeet tốt trên giọng đọc sạch nhưng kém rõ trên giọng nói tự nhiên (xem mục so sánh), mà trợ lý hội thoại cần đúng loại giọng thứ hai. Ngôn ngữ STT cố định là tiếng Việt, nên câu trộn Việt-Anh (tên ứng dụng, thuật ngữ) chưa có số đo nào.

Từ đánh thức gần như chưa dùng được. Chế độ mặc định là `off`; các file classifier `wake_liva_en*.onnx` và bản tốt nhất "Hey Lyra" C28c đều có `url: null` trong manifest, và C28c dùng đặc trưng âm tính từ ACAV100M (CC-BY-NC-SA) nên không được phát tán ([02-mo-hinh-ai-va-tai-nguyen.md](../03-phat-trien-van-hanh/02-mo-hinh-ai-va-tai-nguyen.md) §4). Chế độ dự phòng `asr_prefix` phải chép lại cả câu bằng Nemotron, và theo báo cáo lưu trữ Nemotron trả rỗng cho cụm "Hey Liva" ngắn dưới khoảng 1,3 s [chưa kiểm]. Hệ quả: giao diện cốc hiện vẫn là "bấm để nói" ([cupTalkButton.ts](../../liva-ui/src/cup/cupTalkButton.ts)), trái với hình ảnh trợ lý rảnh tay.

### So với bên ngoài

Theo bảng xếp hạng Vietnamese Open ASR Leaderboard, trên nhóm dữ liệu giọng tự nhiên, N-WER trung bình của **Parakeet-ctc-0.6b-Vietnamese là 12,81**, so với **PhoWhisper-medium 7,61** và **Zipformer-30M-RNNT-6000h 6,77** ([Vietnamese Open ASR Leaderboard](https://vietaudio-team-vietnamese-asr-leaderboard.hf.space/sitemap.xml)) [chưa kiểm ngày cập nhật và định nghĩa chỉ số; một số dòng nghi nhãn sai]. Zipformer-30M nhẹ hơn Parakeet khoảng 20 lần và dẫn đầu VLSP, nhưng card gốc ghi giấy phép **CC-BY-NC-ND-4.0** ([hynt/Zipformer-30M-RNNT-6000h](https://huggingface.co/hynt/Zipformer-30M-RNNT-6000h)), trong khi crate `phostt` dùng bản INT8 của sherpa-onnx lại ghi Apache 2.0 ([phostt README](https://docs.rs/crate/phostt/0.3.0/source/README.md)); mâu thuẫn này chưa giải được. PhoWhisper (BSD-3) là đường sạch giấy phép nhưng nặng (encoder-decoder, khung 30 s). Qwen3-ASR (Apache-2.0) có tiếng Việt và streaming nhưng chỉ có WER tiếng Việt trên MLC-SLM (0.6B 17,67, 1.7B 14,92) và kém PhoWhisper trên bảng xếp hạng ([arXiv 2601.21337](https://arxiv.org/html/2601.21337)).

Về TTS, gói `vieneu` 3.8.7 (06/12/2026) có VieNeu v3 Turbo **INT8 RTF 0,37** và **streaming theo khung, âm thanh đầu khoảng 300 ms**, cùng bản Nano cho CPU yếu; VieNeu v4 chỉ là API lưu trữ, không chạy cục bộ ([vieneu trên PyPI](https://pypi.org/project/vieneu/)). Lyra đang ghim một revision cũ của v3 Turbo, chưa có đường INT8 hay streaming theo khung. Smart Turn mới nhất vẫn là v3.2, và tiếng Việt nằm trong nhóm yếu nhất, khoảng 79 đến 82% so với khoảng 94% của tiếng Anh ([Smart Turn README](https://raw.githubusercontent.com/pipecat-ai/smart-turn/main/README.md)). Không engine wake word mở nào hỗ trợ tiếng Việt sẵn: openWakeWord chỉ tiếng Anh, model huấn luyện sẵn là CC BY-NC-SA và bản phát hành cuối từ 02/2024 ([openWakeWord](https://raw.githubusercontent.com/dscripka/openWakeWord/HEAD/README.md)); microWakeWord nhắm ESP32 ([ESPHome](https://esphome.io/components/micro_wake_word/)); Porcupine tự mâu thuẫn về tiếng Việt và là sản phẩm đóng cần khoá truy cập ([Picovoice/porcupine](https://github.com/Picovoice/porcupine)). Về phần cứng, XVF3800 có kênh ASR riêng (sau beamformer và AEC, bỏ qua khử ồn), tắt mặc định, bật bằng `AEC_ASROUTONOFF 1` ([XMOS ASR guide](https://www.xmos.com/documentation/XM-014888-PC/html/modules/fwk_xvf/doc/user_guide/08_automatic_speech_recognition.html)).

### Khuyến nghị theo thứ tự ưu tiên

| Ưu tiên | Việc | Vì sao, xong khi nào |
|---|---|---|
| 1 | Đo trước khi đổi: chạy `voice_turn_replay`/`ttft_bench` trên bản release để có p50/p95 từ lúc ngừng nói tới âm thanh đầu ra; thu 30 đến 60 phút giọng hội thoại tiếng Việt của chính chủ dự án để đo WER Parakeet khi GTCRN bật và tắt, có cả câu trộn Việt-Anh; sửa các số sai (chú thích Parakeet, manifest `turn-shadow`, báo cáo teamwork) | Có baseline thật; gỡ số giả khỏi repo |
| 2 | Cho GTCRN chỉ phục vụ VAD, giữ âm gốc cho STT (hoặc quyết bằng số ở mục 1); với phiên cốc: bật kênh ASR của XVF3800, đặt `AEC_ASROUTGAIN`, tắt GTCRN khi có `hardware_aec` | Nhanh, có thể giảm WER |
| 3 | Thử ngưỡng Smart Turn 0,80 đến 0,85 thay 0,92 (bảng quét cho recall 46 đến 53%, FPR 5,5 đến 8,1% trên giọng tổng hợp), chỉ đổi sau khi đo trên giọng thật | Có thể cắt khoảng 200 đến 250 ms cho khoảng một nửa số lượt [suy luận] |
| 4 | A/B STT: PhoWhisper-small/medium và Zipformer-30M (để dạng người dùng tự tải vì giấy phép chưa rõ) bằng `wer_bench` trên cùng bộ hội thoại; đo luôn Parakeet INT8 để giảm RAM | Chỉ đổi mặc định khi WER hội thoại giảm rõ và độ trễ không tăng quá khoảng 200 ms |
| 5 | Nâng VieNeu lên artifact ONNX mới có INT8 và streaming theo khung; giữ Piper làm giọng thường trực khi CPU bận; thử nghe mù trước khi đổi mặc định | Âm thanh đầu khoảng 300 ms |
| 6 | Huấn luyện lại "Lyra ơi / Hey Lyra" bằng công thức sạch CC-BY (FLEURS-vi + Speech Commands v2 + MUSAN + MIT RIR, không ACAV100M) + mẫu giọng thật; chạy classifier và VAD trên Pi; giữ `asr_prefix` làm tầng xác minh thứ hai | Mở khoá N40 và trải nghiệm rảnh tay |

## Phần 3. Bộ nhớ, bảo mật và CUA: nền an toàn chắc, phần đo và phần agent còn mỏng

### Hiện trạng

**Bộ nhớ** là một RAG cục bộ chỉn chu. Lớp dữ liệu là SQLite WAL với một luồng ghi duy nhất gom tối đa 50 lệnh mỗi giao dịch ([02-liva-storage.md](../02-thanh-phan/02-liva-storage.md)). Lớp vector dùng sqlite-vec int8 384 chiều cộng FTS5 giữ dấu tiếng Việt; embedding là `multilingual-e5-small` qua ONNX CPU, có tiền tố `query:`/`passage:` đúng chuẩn E5. Truy xuất hợp nhất vector và FTS5 bằng RRF K=60, lấy top 3, **không có reranker**, ngưỡng cosine **0,832**, có suy giảm theo thời gian và củng cố mỗi lần dùng, loại 5 lượt gần nhất cùng hội thoại, và trần cứng 1.500 ký tự cho khối ký ức chèn vào prompt ([memory_scope.rs](../../liva-native-core/src/agent/graph/memory_scope.rs), [03-kien-truc-bo-nho-da-tang.md](../01-kien-truc/03-kien-truc-bo-nho-da-tang.md)). Bên cạnh đó có kho **fact hai mốc thời gian** (bitemporal) với nhật ký bằng chứng bất biến, bốn thao tác hợp nhất ADD/EXTEND/NOOP/INVALIDATE và nguồn gốc từng fact ([bitemporal.rs](../../liva-native-core/src/db/bitemporal.rs)); fact được ghi bằng **regex biên dịch sẵn**, không dùng LLM, có lớp chặn lời trợ lý tự sửa hồ sơ. Đồ thị L3 kiểu Personalized PageRank **tắt mặc định** vì A/B trên bộ K50 (n=3) không thấy tăng độ đúng mà tăng token. Toàn bộ L2/L3 và việc lưu lượt hội thoại chỉ chạy khi có model embedding; thiếu model thì lặng lẽ tắt, chỉ log WARN ([README.md](../../README.md)).

Repo có sẵn **bộ đo K50**: 60 kịch bản trong 5 nhóm (trích thông tin, đa phiên, thời gian, cập nhật, từ chối) trên 100 lượt thuộc 33 phiên, theo khuôn LongMemEval ([memory_vi.json](../../data/eval/memory_vi.json)). Harness đo trên đúng đường runtime: recall@1/3/5, hit@k theo nhóm, tỉ lệ ký ức cũ vượt ký ức mới, p50/p95 độ trễ, kích thước khối ký ức, có đối chứng âm ([memory_eval.rs](../../liva-native-core/tests/memory_eval.rs)). Nhưng repo **không lưu bảng kết quả số nào**.

**Bảo mật** là phần mạnh nhất. Dữ liệu nhạy cảm được mã hoá AES-256-GCM với khoá riêng cho từng bản ghi (HKDF-SHA256, salt 16 byte), đọc theo kiểu fail-closed nên sai khoá trả rỗng chứ không rò ciphertext vào prompt ([crypto.rs](../../liva-native-core/src/crypto.rs)). Khoá gốc 32 byte niêm phong bằng DPAPI phạm vi CurrentUser, có escrow hiện một lần để người dùng sao lưu ([keystore.rs](../../liva-native-core/src/keystore.rs)). Lệnh được phân quyền theo nguồn (`CommandPrincipal`, Telegram thấp nhất) và allowlist theo cửa sổ. Công cụ LLM đi qua `ExecPolicy` với nguyên tắc "đảo ngược được thì tự chạy, không đảo ngược được thì phải hỏi" ([tool_calling.rs](../../liva-native-core/src/llm/tool_calling.rs)). Bộ nhớ thị giác chỉ lưu chữ của cây UIA, chặn trước cửa sổ nhạy cảm, lọc bí mật, mã hoá, cần đồng ý qua `consent.json` và xoá tận byte.

**CUA (`liva-cua`)** là một **bộ thực thi hành động an toàn** cho Windows: denylist cứng ở mọi chế độ (chính Lyra, tiến trình lõi hệ điều hành, hộp thoại nâng quyền, trình quản lý mật khẩu), kiểm UIPI, allowlist mặc định chỉ 5 tiến trình, kill switch thăm dò phím Esc mỗi 5 ms hoặc giằng chuột trên 50 px, sổ kiểm toán chỉ ghi thêm ([05-liva-cua.md](../02-thanh-phan/05-liva-cua.md)). Nhưng nó chưa phải agent computer-use: đường nhận thức để thực thi dựa trên `EnumChildWindows` (mù với Electron, WinUI, Chromium), không OCR, không mô hình thị giác định vị, và lõi luôn truyền `visual_verifier = None` nên chế độ kiểm chứng trước/sau chỉ chạy một phần. Thị giác riêng (`vision:ask`) đưa ảnh chụp màn hình vào Gemma 4 qua mmproj, có sẵn projector Qwen3-VL-2B trong manifest nhưng không tải mặc định.

### Chỗ tài liệu lệch code

| Tài liệu nói | Code thực tế | Nguồn |
|---|---|---|
| Blueprint bộ nhớ 08/2026: L3 "dormant", embedder khoá `Mutex` toàn cục, `delete_subject` từ chối chủ khác `local` | Đã sửa cả ba: L3 có writer, embedder là `Arc`, `delete_subject` xoá được chủ khác | [blueprint](../99-luu-tru/bao-cao-lich-su/LIVA_4TIER_MEMORY_ARCHITECTURE_AUDIT_AND_BLUEPRINT.md), [lib.rs](../../liva-native-core/src/lib.rs) |
| Hàm suy giảm Ebbinghaus τ=180/30 ngày trong `fts_vietnamese.rs` | Chỉ test gọi (code chết); suy giảm thật nằm ở `search_similar_vectors` | [03-kien-truc-bo-nho-da-tang.md §7](../01-kien-truc/03-kien-truc-bo-nho-da-tang.md) |
| Tài liệu N21 (03/12): "chưa dùng IUIAutomation" | UIA có ở `uia_finder.rs`, `window.rs` cho chỉ dẫn chỉ đọc; đường thực thi SoM vẫn là `EnumChildWindows` | [12-so-sanh-liva-cua-va-cua-driver.md](./12-so-sanh-liva-cua-va-cua-driver.md) |
| N21: liva-cua 357 pass trên Windows CI | Tài liệu crate ghi bước "Run CUA Tests" chưa chạy lần nào; lộ trình 08/12 ghi 374/0/2 trên máy WIN1 | [05-liva-cua.md §5](../02-thanh-phan/05-liva-cua.md) |
| Blueprint nhắc "Decree 13" cho quyền xoá | Nghị định 13/2023 đã bị Nghị định 356/2025 thay từ 01/01/2026 | [NĐ 356/2025](https://thuvienphapluat.vn/van-ban/Quyen-dan-su/Nghi-dinh-356-2025-ND-CP-huong-dan-Luat-Bao-ve-du-lieu-ca-nhan-687428.aspx) |
| Threat model (07/08/2026) | Chưa cập nhật cho bộ nhớ thị giác, công cụ CUA và cầu nối cốc | [threat-model.md](../99-luu-tru/bao-cao-lich-su/threat-model.md) |

### Điểm yếu và rủi ro

Về **đo lường bộ nhớ**, ngưỡng 0,832 được chọn trên chính 60 kịch bản dùng để báo cáo (mọi ký ức đúng có similarity từ 0,8392, mọi ký ức lạc đề tới 0,8242), nên kết quả "chặn 100% lượt cần từ chối" là lạc quan vì khớp với tập test [suy luận]. Bộ đo chỉ đo truy hồi, chưa đo độ đúng câu trả lời; A/B cho L3 chỉ có n=3; và không có file kết quả nên không ai chạy lại để kiểm được. Về **chất lượng**, mỗi lượt được lưu thành một đoạn gộp "Người dùng: ... / LIVA: ..." rồi embed, nên lời trợ lý cũng vào chỉ mục vector; blueprint cũ đã cảnh báo đây là vòng lặp khuếch đại ảo giác, và ở L2 điều này vẫn còn. Nội dung hội thoại được mã hoá và không chép vào FTS5, nên với hội thoại "hybrid" thực chất chỉ còn dense, làm yếu việc tìm tên riêng và mã số, đúng loại câu mà K50 gắn cờ.

Về **bảo mật**, hàm `sanitize_untrusted` chỉ trung hoà 14 chuỗi phân cách (token lượt Gemma/ChatML, `</tool_result>`), không phát hiện chỉ thị kiểu "hãy bỏ qua..." ([persona.rs](../../liva-native-core/src/llm/prompt/persona.rs)). Trong khi đó `cua_inspect_ui` được **tự chạy**, nên chữ trên màn hình của bên thứ ba vào thẳng ngữ cảnh LLM ([mcp/server.rs](../../liva-native-core/src/mcp/server.rs)). Chuỗi nguy hiểm nhất là: nội dung màn hình hoặc công cụ MCP ngoài, rồi tới model 2 đến 4B, rồi đề xuất `cua_execute_som` hay `write_markdown` [suy luận]. Lớp bảo vệ thật hiện nay là cổng hỏi người dùng, không phải khả năng model nhận ra bị lái. Các điểm nhỏ hơn: DPAPI CurrentUser không có entropy riêng, nên mọi chương trình chạy dưới cùng tài khoản Windows đều mở được `.device_key`; embedding, đồ thị L3 và nhiều bảng vẫn lưu dạng rõ; khoá trong `EncryptionEngine` chưa bọc `zeroize` dù crate đã có sẵn; hằng `DEFAULT_ENCRYPTION_KEY = "0"×32` vẫn tồn tại để đọc dữ liệu cũ; và `deny.toml` phải bỏ qua RUSTSEC-2026-0387 và RUSTSEC-2026-0620 (đi qua `tauri-plugin-stronghold`) cùng RUSTSEC-2026-0459 (`libsqlite3-sys`) ([deny.toml](../../deny.toml)).

Về **luật**, Lyra xử lý loại dữ liệu mà Nghị định 356/2025 xếp vào nhóm nhạy cảm (vị trí qua geolocation IP, hành vi trực tuyến qua nội dung màn hình), cộng dữ liệu của người thứ ba (tin nhắn nhóm, chữ trên màn hình), nhưng repo chưa có hồ sơ tuân thủ nào [suy luận]. Về **CUA**, rủi ro là kỳ vọng: không nên hứa agent đa bước tự động với model cục bộ.

### So với bên ngoài

LongMemEval (500 câu, 5 năng lực, đúng khuôn K50 đang theo) cho thấy trợ lý thương mại tụt khoảng 30% độ chính xác khi phải nhớ dài, và đề xuất ba tối ưu: tách phiên, mở rộng khoá bằng fact, mở rộng truy vấn theo thời gian ([arXiv 2410.10813](https://arxiv.org/abs/2410.10813v2)). Zep dùng đồ thị ba tầng với mô hình bitemporal, đưa gpt-4o từ 60,2% lên 71,2% trên LongMemEval với khoảng 1,6 nghìn token thay vì 115 nghìn ([arXiv 2501.13956](https://arxiv.org/html/2501.13956v1)). Mem0 tự công bố LoCoMo 92,5 và LongMemEval 94,4, nhưng chính bài viết thừa nhận điểm phụ thuộc mạnh vào model trả lời, top-k, rerank và cách chấm ([Mem0 2026](https://mem0.ai/blog/state-of-ai-agent-memory-2026)) [số của nhà cung cấp, chưa kiểm độc lập]. Khảo sát "Anatomy of Agentic Memory" (02/2026) có phát hiện quan trọng cho Lyra: **đổi backbone sang Qwen-2.5-3B làm điểm sập** (Nemori từ 0,781 xuống 0,447, lỗi định dạng 30,4%), tức model nhỏ làm hỏng bộ nhớ khi được giao ghi bộ nhớ ([arXiv 2602.19320](https://arxiv.org/html/2602.19320)). Điều này ủng hộ lựa chọn "ghi bằng regex, không bằng LLM" của Lyra [suy luận]. Về thiết kế, Lyra đã có các mảnh mà ngành coi là tốt: lai dense + BM25, bitemporal + vô hiệu hoá, ADD/NOOP/INVALIDATE, lọc theo phạm vi chủ.

Về an ninh, Lyra hở ở mục LLM01 (prompt injection gián tiếp) và LLM08 (điểm yếu vector/embedding) trong OWASP Top 10 for LLM 2025 ([Invicti](https://invicti.com/blog/web-security/owasp-top-10-risks-llm-security-2025)). Ngay cả model biên giới có bộ phân loại riêng vẫn bị tấn công injection thành công 1,4 đến 1,9% số lần ([Anthropic](https://anthropic.com/research/prompt-injection-defenses)), nên với model 4B cục bộ thì cổng hỏi người dùng là bắt buộc [suy luận]. Về luật, Luật Bảo vệ dữ liệu cá nhân 91/2025/QH15 có hiệu lực từ 01/01/2026, đòi đồng ý riêng cho từng mục đích và quyền xoá ([thuvienphapluat](https://thuvienphapluat.vn/van-ban/EN/Bo-may-hanh-chinh/Law-91-2025-QH15-Personal-Data-Protection/665440/tieng-anh.aspx)); Nghị định 356/2025 cấm đồng ý mặc định, và với xử lý tự động hay AI thì phải thông báo, giải thích và cho chủ thể quyền không tham gia ([NĐ 356/2025](https://thuvienphapluat.vn/van-ban/Quyen-dan-su/Nghi-dinh-356-2025-ND-CP-huong-dan-Luat-Bao-ve-du-lieu-ca-nhan-687428.aspx)).

Về CUA, UFO2 của Microsoft lai UIA với OmniParser-v2, ưu tiên API native, chạy trong desktop ảo để không giành chuột của người dùng, và chỉ đạt 27,9 đến 30,5% trên Windows Agent Arena ([arXiv 2504.14603](https://arxiv.org/html/2504.14603v2)), nơi con người đạt 74,5% ([aiwiki](https://aiwiki.ai/wiki/windows_agent_arena)). Trên OSWorld-Verified, các model 7 đến 9B chỉ đạt khoảng **27 đến 48%** ([Yutori](https://yutori.com/leaderboards/osworld-verified.md)). Về định vị phần tử từ ảnh, Qwen3-VL-2B đạt 86,7 trên ScreenSpot-v2 và Qwen3-VL-8B đạt 91,7 ([arXiv 2602.06391](https://arxiv.org/html/2602.06391)), đủ làm "phương án dự phòng thị giác" khi cây UIA nghèo [suy luận]. Lyra đúng khi không dùng `trycua/cua` vì tiện ích OmniParser đi kèm là AGPL-3.0 ([12-so-sanh-liva-cua-va-cua-driver.md](./12-so-sanh-liva-cua-va-cua-driver.md)).

### Khuyến nghị theo thứ tự ưu tiên

| Ưu tiên | Việc | Vì sao, xong khi nào |
|---|---|---|
| 1 | Biến K50 thành thí nghiệm có kiểm soát: tách dev/test (30/30 hoặc k-fold) để chọn ngưỡng; mở rộng lên 150 đến 300 kịch bản; bảng ablation (không bộ nhớ, BM25, dense, hybrid, +ngưỡng, +suy giảm, +L3, +fact); đo recall@k, MRR, nDCG và độ đúng câu trả lời theo 5 nhóm; bootstrap CI; commit JSON kết quả + notebook | Phần data science rõ nhất của cả dự án |
| 2 | Sửa chất lượng truy hồi: tách đoạn người dùng khỏi lời trợ lý (hoặc hạ trọng số lời trợ lý); đưa fact bitemporal đang hoạt động vào prompt trước RAG thô; thêm kênh từ khoá cho hội thoại mà không lộ dữ liệu rõ (FTS chỉ trong RAM như bộ nhớ thị giác); thử mở rộng truy vấn theo thời gian | Chỉ giữ thay đổi nào ablation ở mục 1 chứng minh có lợi |
| 3 | Siết chống injection: khi một lượt đã đọc dữ liệu không tin cậy (`cua_inspect_ui`, MCP ngoài, tin nhắn bên thứ ba) thì mọi công cụ ghi hoặc không đảo ngược phải hỏi, kèm hiển thị đủ đích và tham số; dựng bộ 30 đến 50 chuỗi injection Việt/Anh và báo tỉ lệ thành công trước/sau | Khớp OWASP LLM01/LLM06; là chương "an toàn" mạnh cho đồ án |
| 4 | Khoá và bí mật: bọc khoá bằng `Zeroizing`; ghi rõ giả định DPAPI; cân nhắc chuyển bí mật vỏ Tauri sang Windows Credential Manager và bỏ Stronghold để gỡ 2 mục RUSTSEC; mã hoá `l3_nodes/l3_edges`; nâng `rusqlite` | Gỡ các mục bị bỏ qua trong `deny.toml` |
| 5 | Phụ lục tuân thủ Luật 91/2025 + NĐ 356/2025: thay mọi nhắc NĐ 13; bảng kiểm kê dữ liệu; đồng ý theo từng mục đích (mở rộng mẫu `consent.json`); thông báo + nút tắt xử lý tự động; mẫu đánh giá tác động | Rẻ, có giá trị khi bảo vệ |
| 6 | CUA: đưa đường thực thi sang cây UIA (đã có `uia_finder`), ưu tiên `InvokePattern`/`ValuePattern` trước SendInput; dùng Qwen3-VL-2B làm verifier dự phòng; bộ 15 đến 30 tác vụ ngắn theo khuôn WAA | Để sau cổng cốc; nằm ngoài phạm vi chấm |

## Phần 4. Giao diện, avatar và mô hình 3D: bộ vẽ tốt, dây nối còn hở

### Hiện trạng

Vỏ ứng dụng là **Tauri v2** với hai cửa sổ chính. Widget là cửa sổ trong suốt, không viền, luôn nằm trên cùng, phủ cả màn hình; để nhấp xuyên qua, giao diện gửi danh sách vùng tương tác lên Rust, và Rust thăm dò vị trí con trỏ theo chu kỳ 30/100/500 ms rồi bật/tắt `set_ignore_cursor_events` ([useWidgetWindow.ts](../../liva-ui/src/composables/useWidgetWindow.ts)). Đây đúng là cách người bảo trì Tauri khuyên ([tauri #9250](https://github.com/tauri-apps/tauri/issues/9250)). Dashboard 1200×800 có 15 trang, phần lớn đã nối dây, hai trang (`bi`, `obsidian`) còn là màn giữ chỗ ([08-liva-ui.md](../02-thanh-phan/08-liva-ui.md)) [chưa kiểm từng trang]. i18n Việt/Anh cân bằng, **754 khoá mỗi bên**, mặc định tiếng Việt ([useI18n.ts](../../liva-ui/src/composables/useI18n.ts)). Trợ năng ở mức cơ bản: nhãn aria song ngữ, chỉnh cỡ chữ, nhưng `prefers-reduced-motion` chỉ có ở 3 component và avatar đi dạo không tôn trọng nó.

Bộ vẽ avatar dùng **three.js r184 + three-vrm 3.5.2**, vật liệu MToon, chạy trong Web Worker bằng OffscreenCanvas (`avatarWorker.ts`, 1.773 dòng), có đường dự phòng trên luồng chính (`use3DModel.ts`, 2.039 dòng) lặp lại phần lớn logic ([avatarWorker.ts](../../liva-ui/src/workers/avatarWorker.ts)). Lớp thủ tục khá phong phú: chớp mắt theo máy trạng thái (có chớp đôi), liếc mắt, nhìn theo con trỏ bằng lò xo, vi biểu cảm khi không nói, phản ứng giật mình khi bị chen lời, lớp cảm xúc có trần 0,45 khi đang nói để không làm nhỏ khẩu hình, đi lại trên màn có foot-plant IK. Chuyển động lúc chạy vẫn là **6 clip Mixamo FBX** retarget lúc nạp ([mixamoClipLoader.ts](../../liva-ui/src/composables/mixamoClipLoader.ts)); 28 clip `.vrma` tự làm bằng Blender đã có loader nhưng **không chỗ nào trong `src/` trỏ tới chúng** ([vrma README](../../liva-ui/public/animations/vrma/README.md)). Khẩu hình do lõi Rust sinh từ chuỗi âm vị thành 6 viseme (`aa, ee, ih, oh, ou, nil`), thời lượng mỗi âm vị là trọng số kinh nghiệm chứ không căn theo sóng âm ([viseme.rs](../../liva-native-core/src/tts/viseme.rs)); giao diện neo dòng viseme vào đồng hồ `AudioContext` và trộn với năng lượng 5 dải RMS.

Trên cốc, hồ sơ `pi` đặt render scale 0,75 (810×1800), trần 30 FPS cho ra 25 FPS thật trên màn 50 Hz, tắt MSAA, tắt bóng, một bước phụ vật lý; ngưỡng nghiệm thu là từ 24 FPS, p95 khoảng 42 ms ([cupRenderProfile.ts](../../liva-ui/src/cup/cupRenderProfile.ts)). Trên Windows, lộ trình ghi việc đi lại của avatar (U33) đã đạt 4/4 điều kiện trên máy 100 Hz ngày 08/12 ([01-lo-trinh.md](./01-lo-trinh.md)) [chưa kiểm báo cáo đo gốc]. Client Android (`mobile_client/`) là nguyên mẫu chết: avatar là hình CSS giả, và app nối tới WebSocket cổng 8002 mà lõi đã gỡ từ 21/09/2026 ([App.vue](../../mobile_client/src/App.vue)).

**Mô hình 3D: tóm tắt hai báo cáo trước.** Phần mô hình đã được nghiên cứu riêng; ở đây chỉ nhắc kết luận và trỏ tới bản đầy đủ. Báo cáo “Mô hình 3D đẹp cho Lyra” (ngoài repo) kết luận nên **ngừng dựng toàn thân bằng Tripo từ một ảnh**, vì sáu nhóm lỗi của đợt Bellatrix 0.2.0 (mí mắt, mắt không đảo, áo dính thân, thiếu ngón, trọng số hỏng, mặt khuất bị đoán sai) cùng một gốc là "vỏ lưới liền"; thay vào đó dựng trên khung **VRoid Studio**, tạo nét riêng trong Blender, giữ **MToon** (đã đo 46 FPS trên Pi 5), dùng mocap thật (tự quay + 100STYLE CC BY 4.0) cho lớp chuyển động nền, và đưa Mixamo ra khỏi repo. Báo cáo tiếp theo, “Thử VRoid và làm lại Lyra” (ngoài repo), xác nhận VRoid giải tận gốc **5/6 nhóm lỗi** ngay khi xuất (mắt có xương, mí là da thật, đủ 30 xương ngón, áo tóc da tách lớp, ít tam giác hơn khoảng 3 lần), lưu ý 18 vật liệu cần gộp cho Pi, và ước lượng làm lại cả nhân vật mất **khoảng 4 đến 7 tuần buổi tối** [chưa kiểm]. Hai việc nền móng được nêu là K1 (khung đo các cấu hình vẽ trên Pi, chụp qua phim khói) và K4 (chọn mù trên cốc).

### Chỗ tài liệu lệch code

| Tài liệu nói | Code thực tế | Nguồn |
|---|---|---|
| Đầu `avatarWorker.ts`: "Guarantees steady 60 FPS" | Chỉ là chú thích, không phải số đo; Pi chạy trần 25 FPS | [avatarWorker.ts](../../liva-ui/src/workers/avatarWorker.ts) |
| README thư mục Mixamo: người dùng tự chép 6 file FBX vào | 6 file đã được commit vào repo công khai | `liva-ui/public/animations/mixamo/` |
| Tài liệu 13 (06/12): việc đi lại A1 còn mở, p99 33,4 ms | Lộ trình (08/12) ghi U33 đã đóng 4/4; tin bản mới hơn | [13-de-xuat-avatar-trang-phuc-va-loi-hoat-anh.md](./13-de-xuat-avatar-trang-phuc-va-loi-hoat-anh.md) |
| Tài liệu 08 (30/11): 58 file test UI | Hiện có 125 file test trong `liva-ui/tests` | [08-liva-ui.md](../02-thanh-phan/08-liva-ui.md) |
| Thiết kế client Android: three-vrm, Pinia, Clerk, Google Sign-In | `package.json` chỉ có Capacitor + Vue; avatar là hình CSS | [MOBILE_CLIENT_DESIGN.md](../../mobile_client/MOBILE_CLIENT_DESIGN.md) |
| `THIRD_PARTY_NOTICES.md` liệt kê thành phần bên thứ ba | Không nhắc Mixamo, Live2D Cubism Core, mô hình `pio`, mô hình Tripo, model MediaPipe | [THIRD_PARTY_NOTICES.md](../../THIRD_PARTY_NOTICES.md) |
| Engine Live2D có "lip-sync" | Thực chất là `startRandomMotion` | [08-liva-ui.md](../02-thanh-phan/08-liva-ui.md) |

### Điểm yếu và rủi ro

Lỗ hổng chức năng lớn nhất nằm ở **dây nối, không ở bộ vẽ**: lượt thoại chỉ đẩy `Speaker` và `Viseme` lên widget; lõi đã lọc thẻ cảm xúc khỏi lời nói nhưng không gửi riêng, nên **avatar không đổi biểu cảm hay động tác khi nói bằng giọng**, và bong bóng không hiện chữ của lượt thoại ([08-liva-ui.md](../02-thanh-phan/08-liva-ui.md) §3.4) [chưa kiểm phía lõi]. 14/29 sự kiện widget đang chờ không còn nơi phát (Eco Mode, `config_updated`...), nên đổi avatar ở dashboard phải nạp lại widget. Danh sách 11 thẻ điều khiển avatar phải khớp tay giữa Rust và TypeScript, không có test tự động.

Bảng viseme có thể làm **miệng đóng trên nguyên âm tiếng Việt**: bảng có `ɨ` và chữ `ư` nhưng thiếu `ɯ`, `ɤ`, `ʌ`, `ă`; nếu bộ G2P của VieNeu xuất các ký hiệu này cho "ư, ơ, â, ă" thì chúng rơi vào `nil` [suy luận, chưa in thử chuỗi âm vị]. Bản clone mới **không có avatar nào**, vì `models/vrm/Liva.vrm` bị `.gitignore` loại và worker chỉ nạp được VRM. Hai đường vẽ gần 4.000 dòng lặp logic, nên mỗi lần sửa lỗi phải làm hai nơi. Trên Windows, widget toàn màn hình với `maxFps: null` vẽ theo tần số màn cả khi avatar đứng yên, tốn GPU và pin laptop [suy luận].

Về pháp lý, repo công khai (MIT OR Apache-2.0) đang chứa **6 file Mixamo FBX thô**, **mô hình Live2D `pio` cùng `live2d.min.js` (Cubism 2)** và 2 mô hình Tripo FBX, trong khi FAQ Mixamo nói điều duy nhất không được làm là "distribute the raw character and animation files" ([Mixamo FAQ](https://community.adobe.com/t5/mixamo-discussions/mixamo-faq-licensing-royalties-ownership-eula-and-tos/td-p/13234775)). Phần 7 nói thêm hệ quả của việc này với ký mã.

### So với bên ngoài

AIRI (moeru-ai) có VRM và Live2D, chớp mắt, nhìn theo, chuyển động mắt khi nghỉ, và giữ bản di động Capacitor ở mức thử nghiệm ([AIRI README](https://raw.githubusercontent.com/moeru-ai/airi/HEAD/README.md)). Open-LLM-VTuber chỉ có Live2D, dùng thẻ `[emotion]` trong lời LLM giống Lyra, giữ cảm xúc tới thẻ kế tiếp ([docs.llmvtuber.com](https://docs.llmvtuber.com/en/docs/user-guide/live2d)). ChatVRM của pixiv là bản demo từ 2023 ([GIGAZINE](https://gigazine.net/news/20230508-chatvrm/)). Về bộ vẽ, Lyra đã ngang hoặc hơn các dự án này (worker OffscreenCanvas, viseme từ âm vị do lõi sinh, lớp cảm xúc có trần khi nói); khoảng cách nằm ở thư viện clip và dây nối sự kiện [suy luận]. wLipSync (MIT, MFCC qua WASM) chỉ đáng dùng làm dự phòng cho TTS không có âm vị như Kokoro ([mrxz/wLipSync](https://github.com/mrxz/wLipSync)).

Về đồ hoạ, three-vrm mới nhất là 3.6.1 và hỗ trợ WebGPURenderer qua `MToonNodeMaterial`, nhưng tự cảnh báo hệ NodeMaterial còn đang phát triển ([three-vrm 3.6.1](https://cdn.jsdelivr.net/npm/@pixiv/three-vrm@3.6.1/README.md)). Chrome mới chỉ bật WebGPU trên Linux theo từng dòng GPU, bắt đầu từ Intel Gen12+ rồi NVIDIA, không nhắc GPU ARM hay Raspberry Pi ([New in WebGPU 144](https://developer.chrome.com/blog/new-in-webgpu-144.md.txt), [155-156](https://developer.chrome.com/blog/new-in-webgpu-155-156.md.txt)); một báo cáo trên Pi 5 cho thấy `requestAdapter` trả null dù `chrome://gpu` báo có WebGPU ([FydeOS community](https://community.fydeos.io/t/topic/40762), tin cũ, hệ điều hành khác). Vì vậy nên **giữ WebGL2** cho cốc [suy luận].

### Khuyến nghị theo thứ tự ưu tiên

| Ưu tiên | Việc | Vì sao, xong khi nào |
|---|---|---|
| 1 | Nối cảm xúc và chữ cho lượt thoại: phát một sự kiện mới (ví dụ `TextEvent {controls, text, seq_id}`) neo cùng `seq_id` với đoạn PCM; thêm test so khớp 11 thẻ giữa Rust và TS | Khác biệt lớn nhất giữa "avatar biết nói" và "avatar có cảm xúc"; người chấm thấy ngay |
| 2 | Chuyển runtime sang VRMA tự làm (`idle_breathe`, `walk`, `run`, `jump_small`, `wave`, `think`, thêm `nod`, `listen`, `talk`); gỡ Mixamo FBX, `pio`, `live2d.min.js` khỏi repo; viết `LICENSE-ASSETS.md`/`CREDITS.md`; commit một VRM mẫu có quyền phát tán hoặc script tải | Gỡ rủi ro pháp lý và lỗi "clone mới không có avatar" cùng lúc |
| 3 | In chuỗi âm vị VieNeu cho câu có ơ, ư, â, ă, ê, ô; thêm `ɤ ɯ ʌ ă ɜ` vào bảng; test "không nguyên âm nào ra `nil`" | Nhỏ nhưng thấy rõ khi avatar nói tiếng Việt |
| 4 | Làm K1 của báo cáo 3D (khung đo cấu hình vẽ trên Pi, chụp qua phim) ngay khi dựng Pi; dựng **một** Lyra bằng VRoid (K3) nếu kịp; 21 nhân vật còn lại để sau cổng | Có số Pi thật mà không ăn hết thời gian của cốc [suy luận] |
| 5 | Nối `config_updated` và Eco Mode: trần FPS khi avatar đứng yên trên Windows; tắt đi dạo khi bật `prefers-reduced-motion` | Giảm GPU, tăng trợ năng |
| 6 | Sau cổng: gộp hai đường vẽ quanh một lớp logic chung; nâng three-vrm 3.6.x. Lưu trữ `mobile_client/` và ghi quyết định; nếu cần demo trên điện thoại thì mở `cup.html` như "thân" thứ hai qua Body Link | Giảm khoảng 2.000 dòng trùng; bỏ phần không chạy được |

## Phần 5. Cốc Lyra: phần mềm gần xong, phần cứng chưa từng bật

### Hiện trạng

Cốc là một "thân" mỏng. Pi 5 chỉ dựng nhân vật (Chromium kiosk + three.js), thu và phát âm thanh qua bo XVF3800, điều khiển LED và nút tắt mic. ASR, LLM, TTS, từ đánh thức và bộ nhớ chạy trên PC Windows, nối qua **một kết nối TLS 1.3 mTLS duy nhất** (Body Link v1, cổng 9443) do cốc chủ động mở ([10-body-link-spec.md](./10-body-link-spec.md) §1). Giao thức dùng khung nhị phân 12 byte, 17 opcode; mic là PCM s16le 16 kHz mono gói 20 ms, loa gói khoảng 100 ms, có `FLUSH` cho ngắt lời và hàng gửi 3 mức ưu tiên. Kênh MCP chạy ngược trên cùng kết nối: lõi là client, cốc là server với các công cụ `cup_*`; `cup_take_photo` bị tắt cứng ở v1 ([10-liva-cup-bridge.md](../02-thanh-phan/10-liva-cup-bridge.md)). Ghép đôi dùng **SPAKE2 với mã 6 số**, sống 120 s, sai một lần là huỷ mã, ghim vân tay chứng chỉ hai phía, PC chỉ lưu SHA-256 của token thiết bị.

Trên Pi, `liva-cup-bridge` (Rust 2024, `#![forbid(unsafe_code)]`) chạy dưới systemd với `NoNewPrivileges`, `ProtectSystem=strict`, không capability nào ([liva-cup-bridge.service](../../deploy/cup/liva-cup-bridge.service)). Mic thật đi qua Chromium (`getUserMedia` với `echoCancellation: true`), nội suy về 16 kHz rồi gửi qua WebSocket cục bộ tới cầu nối ([cupMicCapture.ts](../../liva-ui/src/cup/cupMicCapture.ts)). Bộ công cụ vận hành khá đủ: `install.sh`, `update.sh` tự quay lui khi health check lỗi, `selftest.sh` 7 bước, `soak.sh` 30 phút ghi nhiệt và cờ throttle, chống lưu ảnh AMOLED (dịch khung 3 px mỗi 3 phút, làm mờ phần tĩnh, nền đen thật) ([deploy/cup/README.md](../../deploy/cup/README.md), [cupAmoledGuard.ts](../../liva-ui/src/cup/cupAmoledGuard.ts)). Tất cả mới chạy trong container `debian:trixie`/`bookworm` arm64; checklist ghi rõ **"chưa chạy trên Pi 5 thật"** ([BRINGUP-CHECKLIST.md](../../deploy/cup/BRINGUP-CHECKLIST.md)). Khi PC tắt, cốc chỉ hiện "Lyra đang nghỉ" và tự nối lại; chưa có lệnh nào chạy cục bộ.

Mốc 4 "Cốc bản đầu", **hạn 28/02/2027**, có tiêu chí "Cốc dùng được cả ngày trong nhà, không chỉ là cái mic nối dây về PC". Đã xong 3/8: N37 (lõi gọi công cụ cốc qua MCP), N38 (hẹn giờ), N39 (đọc thông báo ra loa). Còn mở N40 (từ đánh thức trên Pi), N41 (công tắc mic + LED), N42 (chỉnh trễ khử vọng khoảng 150 ms), N43 (mặt nhìn theo người xem bằng camera), N44 (lệnh cục bộ khi PC tắt), tất cả đều cần Pi thật ([01-lo-trinh.md](./01-lo-trinh.md)). Backlog ghi bộ Pi về ngày 10/12 [chưa kiểm ngày nhận thực tế].

### Chỗ tài liệu lệch code

| Tài liệu nói | Code thực tế | Nguồn |
|---|---|---|
| Lộ trình K60, PR `#235`: đưa dò từ đánh thức streaming vào `liva-cup-bridge` | Grep `wake` trong `crates/liva-cup-bridge/` không ra gì; streaming wake nằm ở phía PC (`wake_model.rs`) | [crates/liva-cup-bridge](../../crates/liva-cup-bridge/src) |
| Spec: cốc khai `hardware_aec` để lõi tắt AEC3; tên capability `audio_s16le`, `viseme_v1` | HELLO thật khai `["mic_in","speaker_out","viseme","mcp_2024_11_05","mic_status_v1"]`, **không có `hardware_aec`**, tên khác spec | [upstream.rs](../../crates/liva-cup-bridge/src/upstream.rs), [cup/audio.rs](../../liva-native-core/src/cup/audio.rs) |
| Spec: nối lại backoff 500 ms đến 10 s | Cầu nối mặc định 1 s đến 30 s | [main.rs](../../crates/liva-cup-bridge/src/main.rs) |
| Bản vẽ phần cứng rev 6.2.1 (ZY12PDN + buck 5,1 V/6 A, 74AHCT125, phim khói VLT 35%) | Không có trong repo; RUNBOOK vẫn ghi nguồn 27 W USB-C PD chính hãng và ESP32 nối thẳng GPIO16 + 330 Ω | [RUNBOOK.md](../../deploy/cup/RUNBOOK.md) |
| Spec: SPEAKER_OUT của VieNeu 24.000 Hz | Mã ghi VieNeu 48 kHz | [10-body-link-spec.md §4.1](./10-body-link-spec.md) |

Lỗi `hardware_aec` là sửa một dòng nhưng tác động lớn: với cốc thật, tiếng có thể đi qua **ba lớp khử vọng** (XVF3800, Chromium, AEC3 trên PC chưa chỉnh trễ), dễ gây tự ngắt lời hoặc làm méo giọng [suy luận].

### Điểm yếu và rủi ro

**Nhiệt trong ống kín ở khí hậu Việt Nam** là rủi ro số một. Pi 5 bắt đầu throttle ở 80 °C; blog Raspberry Pi đo case có quạt đậy nắp tối đa khoảng 74 °C trong bài stress CPU ở phòng thí nghiệm ([Raspberry Pi blog](https://www.raspberrypi.com/news/heating-and-cooling-raspberry-pi-5/)), và repo dự đoán đúng con số đó mà không có số đo riêng. Whitepaper nhiệt 06/2026 không có số tải GPU/trình duyệt và không ghi nhiệt độ môi trường ([RP-010139-WP-1](https://pip-assets.raspberrypi.com/categories/685-app-notes-guides-whitepapers/documents/RP-010139-WP-1-Use-case-specific%20thermal%20performance%20of%20Raspberry%20Pi%20SBCs.pdf)). Màn DFR1262 chỉ chịu tới 60 °C ([CNX Software](https://www.cnx-software.com/2026/05/08/6-67-inch-flexible-amoled-display-works-with-raspberry-pi-lattepanda-sbc-hdmi/)). Ống acrylic kín có màn, ampli và buck cùng toả nhiệt, trong phòng 30 đến 35 °C, rất có thể vượt 80 °C khi chạy WebGL lâu nếu không có đường gió [suy luận]. Quạt chạy hết tốc ở 75 °C (35 đến 40 dB) lại nằm chung ống với mic.

**Nguồn** là rủi ro số hai. Pi 5 chỉ xin profile 5 V; không thấy PD 5 V/5 A thì tổng dòng USB bị hạ xuống **600 mA** trừ khi đặt `PSU_MAX_CURRENT=5000` trong EEPROM ([whitepaper RP-009856](https://pip-assets.raspberrypi.com/categories/685-app-notes-guides-whitepapers/documents/RP-009856-WP-1-USB%20Power%20delivery%20on%20Raspberry%20Pi%205.pdf)). Với buck 5,1 V không PD, XVF3800 (kéo cả ampli từ USB) có thể sụt nguồn lúc loa to [suy luận]. ZY12PDN có nút lập trình mức điện áp tới 20 V ([BudgetLightForum](https://budgetlightforum.com/t/test-review-of-yzxstudio-zy12pdn-pd-trigger/58515)), nên một lần bấm nhầm có thể đẩy 20 V vào buck [suy luận].

Các rủi ro còn lại: độ sáng 450 nit nhân VLT 35% còn khoảng **158 nit**, ổn trong phòng nhưng mờ cạnh cửa sổ ban ngày [suy luận]; nhân vật đứng giữa khung hàng giờ vẫn có nguy cơ lưu ảnh dù đã dịch 3 px; tắt mic hiện là **tắt mềm** ở cầu nối trong khi bo XVF3800 có sẵn chân mute phần cứng X0D30 ([Seeed wiki](https://wiki.seeedstudio.com/respeaker_xvf3800_introduction/)); lệnh LED đi Pi, Wi-Fi, router rồi mới tới ESP32 dù hai bo nằm cùng ống; ghép đôi phải nhập tay IP Windows, đổi DHCP là phải ghép lại; microSD dễ hỏng khi rút điện; và giao diện hiện là "bấm để nói", mâu thuẫn với tiêu chí "dùng được cả ngày". Seeed cũng ghi các lỗi XVF3800 trên Pi 5 như không nhận USB, mic bị mute hoặc mức 0, phát nhỏ ([Seeed FAQ](https://wiki.seeedstudio.com/respeaker_xvf3800_faq/)).

Chế độ chạy LLM trên Pi không khả thi cho v1: Pi 5 chạy model 1,5B khoảng 9 đến 12 token/s và 3B khoảng 4,6 đến 4,9 token/s trên CPU, còn **AI HAT+ 2 (Hailo-10H, 130 USD) lại chậm hơn CPU** (6,7 so với 11,7 token/s với Qwen2.5 1.5B), lợi ích chỉ là giảm tải và giảm điện ([CNX Software](https://www.cnx-software.com/2026/01/20/raspberry-pi-ai-hat-2-review-a-40-tops-ai-accelerator-tested-with-computer-vision-llm-and-vlm-workloads/), [geerlingguy/ai-benchmarks](https://github.com/geerlingguy/ai-benchmarks)). Trong khi Pi còn phải dựng WebGL, một LLM cục bộ sẽ tranh CPU, RAM và nhiệt [suy luận].

### So với bên ngoài

Sản phẩm gần nhất là **Razer Project AVA**: nhân vật hologram khoảng 5 đến 5,5 inch trong ống, cắm USB-C vào PC để lấy nguồn và dữ liệu, mic far-field kép tắt được, camera có nắp che vật lý ở bản bán lẻ ([Engadget](https://www.engadget.com/gaming/pc/razer-put-a-waifu-in-a-bottle-at-ces-2026-205315908.html)). Trang đặt chỗ chính thức hiện ghi **"ESTIMATED TO SHIP EARLY 2027"** ([Razer](https://www.razer.com/concepts/project-ava/reservation)). Looking Glass Go (299 USD) cần app desktop cho nhân vật AI và giới hạn khoảng 5 giờ/tháng ([New Atlas](https://newatlas.com/technology/review-looking-glass-go/)). Gatebox GTBX-100 từ 2018 có phí thuê bao hằng tháng ([Gizmodo Japan](https://www.gizmodo.jp/article/gatebox-gtbx-100/)). Hệ sinh thái Xiaozhi (ESP32, 31,9k sao) chạy **từ đánh thức offline trên thiết bị**, còn ASR/LLM/TTS ở máy chủ, và thiết bị làm MCP server cho phần cứng của nó ([78/xiaozhi-esp32](https://github.com/78/xiaozhi-esp32)), rất giống Body Link + `cup_*` của Lyra.

Ba bài học [suy luận]: phụ thuộc máy chủ là chuẩn ngành hiện nay, nên "não trên PC" không phải điểm yếu cần xấu hổ, nhưng phải nói rõ; từ đánh thức nên chạy trên thiết bị để khỏi stream mic liên tục; và tắt mic, che camera bằng phần cứng là tính năng riêng tư mà sản phẩm thương mại quảng bá. Việc ngay cả Razer cũng lùi AVA sang đầu 2027 cho thấy cổng 28/02 chỉ khả thi khi thu hẹp phạm vi.

### Khuyến nghị theo thứ tự ưu tiên

| Ưu tiên | Việc | Vì sao, xong khi nào |
|---|---|---|
| 1 | Tuần đầu có Pi: soak nhiệt trong ống thật (dán phim, đóng nắp, loa đang nói) ở 30 đến 35 °C, kéo `soak.sh` lên 120 phút, đo thêm không khí quanh màn và ồn quạt vào mic; nếu vượt 75 °C thì khoét lỗ hút ở đế, lỗ thoát trên nắp trước, hạ render scale sau | `T_SoC max < 75 °C`, `get_throttled=0x0` |
| 2 | Khoá cấu hình nguồn: `PSU_MAX_CURRENT=5000`; trigger PD cố định điện áp hoặc che nút ZY12PDN; buck chịu từ 20 V vào, có cầu chì/polyfuse + TVS; cập nhật RUNBOOK cho khớp rev 6.2.1 (kể cả 74AHCT125) | `get_throttled=0x0` khi loa to + WebGL + LED |
| 3 | Một lớp khử vọng: thêm `hardware_aec` vào HELLO, thống nhất tên capability với spec, cân nhắc `echoCancellation: false` trong `cupMicCapture.ts`; rồi làm N42 trên Pi thật; dùng chân mute X0D30 cho N41 | 0/20 lần tự ngắt do vọng như lộ trình đặt |
| 4 | Thu hẹp "cốc tự đứng": N40 (wake trên Pi, đo CPU khi đang vẽ) và N44 chỉ với ASR nhỏ + bộ hiểu lệnh luật + 3 lệnh (giờ, âm lượng, hẹn giờ) + câu trả lời ghi sẵn; không LLM trên Pi, không mua AI HAT+ 2 | Đúng tiêu chí "không chỉ là cái mic" mà không vỡ ngân sách nhiệt |
| 5 | Giảm ma sát và tăng độ bền: mDNS/DNS-SD chỉ để gợi ý host (vẫn ghim vân tay) hoặc dùng QR `liva-pair://` đã có; bật overlay FS chỉ đọc cho microSD; đo thời gian boot tới "Đã nối LIVA"; đồng bộ backoff với spec | Người không chuyên dùng được |
| 6 | Sau v1: nắp che camera vật lý, LED mic gắn cứng với mute phần cứng, độ sáng tự động theo ánh sáng phòng; cân nhắc UART nội bộ thay HTTP qua router cho LED | Riêng tư kiểu sản phẩm |

## Phần 6. Vòng tay Lyra: ý nghiên cứu hay, nhưng không thuộc cổng cốc

### Hiện trạng

Vòng tay đã có hai báo cáo riêng; phần này tóm tắt và bổ sung chỗ nối với mã Lyra. Báo cáo “Vòng tay Lyra nghiên cứu sâu” (ngoài repo) và bản “tổng quan và lộ trình” (ngoài repo) kết luận: phần điều khiển bằng cử chỉ ít rủi ro nhưng không mới; giá trị nghiên cứu nằm ở một ý hẹp là **kiểm xem mỗi cú nhấp chuột có một đợt sEMG của chính người đeo đi trước, đúng cửa sổ sinh lý, hay không**. Lập luận thời gian là từ lúc sEMG khởi phát tới lúc bấm nút khoảng 57 đến 118 ms, trong khi người ngồi cạnh muốn bấm theo phải chờ thời gian phản ứng khoảng 140 đến 200 ms; con số này **chưa ai đo riêng cho việc nhấp chuột**, và đó là thí nghiệm đầu tiên. Với ít kênh, IMU thường mạnh hơn sEMG (4 cảm biến cổ tay, 17 cử chỉ: IMU 83%, sEMG 63%; [arXiv 2512.07997](https://arxiv.org/html/2512.07997)), nên vòng tay luôn phải có mốc so "chỉ IMU". Phần cứng đề xuất là nRF52840 (khoảng 150.000đ ở Việt Nam), và theo luật dự án thì **chưa mua gì trước cổng cốc v1**. Đây vẫn là "chưa tìm thấy ai làm", không phải "chắc chắn chưa có".

Đối chiếu với mã: repo Lyra **không có dòng nào** về vòng tay, sEMG hay BLE; grep các từ `wrist`, `EMG`, `BLE`, `Bluetooth`, `nRF52` không ra gì. Backlog ghi rõ quyết định `QD-VONG-TAY-TACH`: tách thành dự án/repo private riêng, không vào lộ trình hay backlog của LIVA, và đặt nó trong mục "Đã bị loại: đừng đề xuất lại" ([14-de-xuat-backlog-lyra.md](./14-de-xuat-backlog-lyra.md)).

### Chỗ tài liệu lệch code

Hai báo cáo vòng tay trước viết "Body Link v1 chỉ nhận một phiên" theo trí nhớ, chưa kiểm mã. Mã xác nhận điều đó là đúng: cùng `device_id` thì kết nối mới thay kết nối cũ (`ERR_SESSION_SUPERSEDED`), `device_id` khác bị từ chối (`ERR_DEVICE_BUSY`), có test e2e riêng; và `HELLO` không có trường loại thiết bị ([10-body-link-spec.md](./10-body-link-spec.md) §2, §4.6, §9). Nghĩa là **vòng tay không thể nối thẳng vào Body Link như thiết bị thứ hai khi cốc đang chạy**. Không có chỗ lệch nào khác, vì chưa có mã.

### Điểm yếu và rủi ro

Rủi ro lớn nhất là **thời gian**: Mốc 4 mới xong 3/8, phần còn lại chờ phần cứng vừa về, và mọi giờ đổ vào vòng tay trước 28/02 đều lấy từ cốc. Rủi ro kỹ thuật đã được nêu ở báo cáo trước: di chuột nhẹ có thể gần như không có sEMG thấy được, IMU một mình đã mạnh, tín hiệu trôi khi đeo lại (87,78% xuống 48,32% sau khi xoay vòng 45°) [chưa kiểm lại]. Về luật, sEMG dùng để nhận ra người là dữ liệu sinh trắc nhạy cảm theo Luật 91/2025 và NĐ 356/2025, nên trước khi thu của người khác cần đồng ý riêng cho từng mục đích; giai đoạn chỉ dùng dữ liệu của chính chủ dự án và dữ liệu mở thì không vướng [suy luận]. Có thêm hai điểm va chạm với Lyra: hook chuột cấp thấp bị cấm trong LIVA (`passive/hook.rs` không được bật lại vì anti-cheat) ([01-lo-trinh.md](./01-lo-trinh.md)), và `liva-cua` tự bấm chuột bằng `SendInput`, nên bộ xác thực phải coi cú nhấp mang cờ `LLMHF_INJECTED` là "không phải tay người" chứ không phải kẻ gian.

| Cách tích hợp | Lyra phải đổi gì | Điều khiển | Xác thực | Nhận xét [suy luận] |
|---|---|---|---|---|
| A. Vòng là thiết bị BLE HID (như Mudra Link) | Không đổi gì; vòng gửi tổ hợp phím như `Ctrl+Shift+S` | Có, ở mức phím tắt | Không: HID không gửi sEMG thô, và Windows giữ dịch vụ HID cho riêng nó ([Nordic DevZone](https://devzone.nordicsemi.com/f/nordic-q-a/41530/characteristics-in-hid-service-access-denied-on-windows-app)) | Demo nhanh nhất, gần 0 dòng mã Lyra |
| B. GATT tự định nghĩa tới daemon trên Windows (repo riêng) | Cần một kênh vào Lyra (phím tắt, IPC cục bộ mới, hoặc MCP ngoài) | Có | Có, và là cách duy nhất hợp lý: sự kiện chuột nằm trên Windows, chỉ hai đồng hồ cần đồng bộ | Khớp `QD-VONG-TAY-TACH` |
| C. Vòng tới Pi rồi qua Body Link | Thêm BLE central vào `liva-cup-bridge`, opcode mới gắn capability | Có, dùng lại chuỗi tin cậy SPAKE2 | Kém: qua ba đồng hồ, mỗi chặng thêm jitter vài chục ms, trong khi cửa sổ cần đo khoảng 50 đến 100 ms | Đụng đúng crate Mốc 4 đang cần |

### So với bên ngoài

Bài Nature của Meta về giao diện thần kinh-cơ chung đã có thông tin thư mục chính thức: tập 645, trang 702 đến 711, đạt viết tay 20,9 từ/phút ([IDEAS/RePEc](https://ideas.repec.org/a/nat/nature/v645y2025i8081d10.1038_s41586-025-09255-w.html)). Meta mở SDK developer preview cho kính Ray-Ban Display ngày 14/05/2026 với Neural Band làm đầu vào, nhưng không nói cho lấy sEMG thô hay dùng vòng với PC ([Meta for Developers](https://developers.meta.com/blog/build-for-display-glasses/)). Dự án mã nguồn mở Kinesis (09/2026) đã dịch ngược luồng BLE **không mã hoá** của Neural Band để điều khiển macOS ([Notebookcheck](https://www.notebookcheck.net/Open-Source-Kinesis-reverse-engineers-Meta-s-Neural-Band-for-muscle-Mac-controls.1399361.0.html)). Mudra Link bán 499 USD và hiện ra như một chuột Bluetooth HID chuẩn ([Mixed News](https://mixed-news.com/en/mudra-link-499-emg-wristband-bluetooth-hid-xreal-rokid/)). Hệ quả [suy luận]: phần điều khiển càng không mới, nên đồ án nào có vòng tay phải trình bày nó là "tích hợp và đo đạc"; còn Kinesis cho thấy vòng tự làm phải bật LE Secure Connections ngay từ đầu và đưa "phát lại hoặc chèn gói BLE" vào mô hình đe doạ. Chưa có nguồn mới nào lấp khoảng trống "sEMG trước cú nhấp".

### Khuyến nghị theo thứ tự ưu tiên

| Ưu tiên | Việc | Vì sao, xong khi nào |
|---|---|---|
| 1 | Giữ `QD-VONG-TAY-TACH`; không thêm opcode hay capability vòng tay vào Body Link v1 trước 28/02/2027; trong đồ án Lyra, vòng tay chỉ nằm ở mục "hướng phát triển" | Mọi thay đổi giao thức kéo theo testdata, CI 3 hệ điều hành, rà an ninh, cạnh tranh trực tiếp với N40 đến N44 |
| 2 | Chỉ khi cốc đúng tiến độ: làm phần mềm Giai đoạn 0 ở repo riêng (baseline chuột trên SapiMouse, nhận cử chỉ trên GRABMyo hoặc dữ liệu Meta, bộ ghi chuột ngoài LIVA có xét Raw Input thay `WH_MOUSE_LL`, đánh dấu `LLMHF_INJECTED`) | Không cần phần cứng, không phạm luật cấm hook trong LIVA |
| 3 | Sau cổng, khi bắt đầu phần cứng: cách B cho nghiên cứu, cách A cho demo; bật LE Secure Connections | Chỉ cách B đo được cửa sổ 50 đến 100 ms |
| 4 | Khi nối vào Lyra lần đầu: cử chỉ không tự gọi công cụ và không thay cho "đồng ý" (như quy tắc Q3 của `PRESENCE`); điểm "đúng chủ máy" chỉ dùng để khoá hoặc hạ quyền, có thể ghép với nhận diện người nói BL-58 ở Mốc 6 | Không biến tín hiệu phụ thành quyền |

## Phần 7. Kỹ thuật, CI, phát hành và giấy phép: kỷ luật cao, nhưng chưa từng phát hành

### Hiện trạng

Lyra có **1.748 tệp được theo dõi**: khoảng 282 nghìn dòng Rust (563 tệp), 71 nghìn dòng TS, 24 nghìn dòng Vue, 21 nghìn dòng script `.mjs` và 70 nghìn dòng Markdown. Workspace Cargo có **10 crate**; riêng `liva-native-core` chiếm 206.583 dòng (73%), sau đó là `liva-cua` 37.671 và `liva-cup-bridge` 11.723 ([Cargo.toml](../../Cargo.toml)). Có nhiều "god file": `cup/server.rs` 4.177 dòng, `llm/engine.rs` 3.482, vỏ Tauri `lib.rs` 3.299, `db.rs` 3.284. Mốc đo lại ngày 08/12 trên máy WIN1: `liva-native-core` 2.327 pass / 0 fail / 19 ignored, `liva-desktop` 69/0/0, `liva-cua` 374/0/2; Vitest 1.139 pass với độ phủ **94,20% câu lệnh, 85,89% nhánh** ([01-lo-trinh.md](./01-lo-trinh.md) §2) [chưa kiểm, báo cáo gốc `test_runs/` không có trong repo].

CI có 4 workflow (647 dòng YAML). `test.yml` chạy 3 job ubuntu (docs và trích dẫn, `npm audit`, `cargo fmt`, eslint; vue-tsc và vitest coverage; `cargo deny`, `clippy -D warnings`) rồi mới tới job Windows test và build ([test.yml](../../.github/workflows/test.yml)); `body-link.yml` chạy 3 crate Body Link trên 3 hệ điều hành cộng kiểm biên dịch arm64; `release.yml` build NSIS, kiểm bảng import DLL theo allowlist, sinh SHA256SUMS nhưng **chỉ upload artifact Actions, không tạo GitHub Release** ([release.yml](../../.github/workflows/release.yml)); `e2e-live-models.yml` tự bỏ qua khi runner không có model. Mọi workflow dùng `dtolnay/rust-toolchain@stable`, repo **không có `rust-toolchain.toml`** và không có Dependabot.

Bộ cài là NSIS `currentUser`, chưa ký, chưa có updater; model tải ở lần chạy đầu theo manifest 40 tệp (profile `minimal` khoảng 5,6 GB, `full` khoảng 11,6 GB) và từ chối tệp thiếu sha256 ([tauri.conf.json](../../liva-desktop/src-tauri/tauri.conf.json), [README.md](../../README.md)). Tag duy nhất là `demo-2026-07`; CHANGELOG có mục 1.0.0 ngày 03/08/2026 nhưng chưa có tag `v1.0.0` ([CHANGELOG.md](../../CHANGELOG.md)). Mã gốc là **MIT OR Apache-2.0**, có ngoại lệ rõ cho model/asset bên thứ ba và cho model wake huấn luyện trên dữ liệu phi thương mại ([LICENSE](../../LICENSE)).

### Chỗ tài liệu lệch code

| Tài liệu nói | Thực tế | Nguồn |
|---|---|---|
| README: "The root `Cargo.toml` declares seven members" | 10 member (thiếu `liva-body-link`, `liva-body-sim`, `liva-cup-bridge`); `CLAUDE.md` ghi đúng 10 | [README.md](../../README.md), [CLAUDE.md](../../CLAUDE.md) |
| `tauri.conf.json`: "Copyright (c) 2026 DuongNAD. All rights reserved." | LICENSE là MIT OR Apache-2.0 | [tauri.conf.json](../../liva-desktop/src-tauri/tauri.conf.json) |
| Tài liệu 09: `LICENSE` "là giấy phép riêng" | Đã lỗi thời, hiện là MIT/Apache kép | [09-nghien-cuu-phat-hanh-beta-windows.md](./09-nghien-cuu-phat-hanh-beta-windows.md) |
| `tech-debt-ledger.json` điểm 100 | Chỉ là nhật ký điểm tự động, không có mục nợ cụ thể; nợ thật nằm ở lộ trình §3 | [tech-debt-ledger.json](../../tech-debt-ledger.json) |
| Lộ trình trích `test_runs/...`, `verdicts/...` | Thư mục không có trong repo, không kiểm lại được | [01-lo-trinh.md](./01-lo-trinh.md) |
| `npm run test:e2e` | Vẫn mở WebSocket `ws://.../ws` đã xoá từ 21/09/2026 | [04-kiem-thu-va-ci.md §6](../03-phat-trien-van-hanh/04-kiem-thu-va-ci.md) |
| `release.yml` | Vẫn build `liva-mobile-client` dù client đã chết | [release.yml](../../.github/workflows/release.yml) |
| Manifest vẫn có hash `vec0.dll`; `CLAUDE.md` nhắc `verify_integrations` | sqlite-vec đã link tĩnh; `verify_integrations` không tồn tại | [09-nghien-cuu-phat-hanh-beta-windows.md §2](./09-nghien-cuu-phat-hanh-beta-windows.md) |

### Điểm yếu và rủi ro

CI đỏ lặp lại vì những lý do không liên quan code Lyra: Cargo từ 1.100 làm `ort-sys` panic, Rust 1.100 đổi thứ tự phân giải `WaitOnAddress` gây sập `0xc0000005`, `tauri-build` 2.7.6 đổi mặc định `static_vc_runtime`, cộng advisory mới của `cargo-deny`/`npm audit` (khoảng 15 mục `ignore`) ([04-kiem-thu-va-ci.md](../03-phat-trien-van-hanh/04-kiem-thu-va-ci.md) §6). Tài liệu tự khai **không có branch protection trên `main`**, CI chỉ báo chứ không chặn, và CI không chạy test của 4 crate nhỏ (`liva-storage`, `liva-llm`, `liva-tools`, `liva-core-types`) cũng như test hàm chấm eval. PR `#41` treo đang chặn khoảng 10 hàng việc (N13, N16, N27, N28, N29...) và phần thoại của N38 ([14-de-xuat-backlog-lyra.md](./14-de-xuat-backlog-lyra.md)). Kho lưu trữ `docs/99-luu-tru` dài 41.520 dòng, gấp khoảng 6 lần tài liệu đang sống; hồ sơ InnoStart "LIVA Banking Harness" bị lưu 3 bản giống hệt (cùng md5), trong đó có một zip ở gốc repo; `stdin.txt` 43 byte là phần thừa của test; `teamwork_projects/` có 171 tệp phần lớn không được ai tham chiếu.

Về giấy phép, model mặc định đều cho phép thương mại (Gemma 4 Apache 2.0, Nemotron theo OpenMDW-1.1, Parakeet-vi theo NVIDIA Open Model License, Smart Turn BSD-2) ([HF nvidia parakeet-vi](https://huggingface.co/nvidia/parakeet-ctc-0.6b-Vietnamese), [HF pipecat-ai/smart-turn-v3](https://huggingface.co/pipecat-ai/smart-turn-v3)), nhưng có **ba điểm vướng** nếu phát hành công khai: giọng Piper `en_US-lessac` (profile `full`) dựa trên dữ liệu Lessac Blizzard 2013 **chỉ cho nghiên cứu** ([Lessac license](https://www.cstr.ed.ac.uk/projects/blizzard/2013/lessac_blizzard2013/license.html)); FBX Mixamo commit thẳng vào repo; Live2D Cubism runtime + mô hình `pio` và FBX Tripo chưa rõ điều khoản. `models-manifest.json` không có trường `license` cho mục nào, và `THIRD_PARTY_NOTICES.md` (bản nháp) còn ghi "chưa rõ" cho nhiều model ([THIRD_PARTY_NOTICES.md](../../THIRD_PARTY_NOTICES.md)). Không điểm nào chặn đồ án nội bộ [suy luận].

Một rủi ro trình bày: repo dựa rất nhiều vào agent AI (`AGENTS.md`, `CLAUDE.md`, 26 tệp `.claude/skills`, các "verdict" từ máy Case/Dell/Mac khắp lộ trình) ([AGENTS.md](../../AGENTS.md)). Clone nông không có lịch sử nên không ước được tỉ lệ mã do agent sinh. Khi bảo vệ hay phỏng vấn, người hỏi sẽ hỏi phần nào là của chủ dự án [suy luận].

### So với bên ngoài

Ký mã cho một cá nhân ở Việt Nam khá khó. **Azure Artifact Signing chỉ cấp cho cá nhân ở Mỹ và Canada**; chứng thư OV khoảng 150 đến 300 USD/năm với khoá trên HSM; EV từ 400 USD/năm và không còn đáng tiền chỉ để tránh SmartScreen; không ký thì SmartScreen chặn mạnh ([Microsoft Learn](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/code-signing-options)). SignPath Foundation miễn phí cho dự án mã nguồn mở nhưng đòi **mọi thành phần** dùng giấy phép OSI, cấm mã độc quyền và đòi đã có bản phát hành ([SignPath terms](https://signpath.org/terms)), nên Lyra hiện không đủ điều kiện vì `live2d.min.js`, `pio` và các FBX. Certum "Open Source Code Signing" giá 49 EUR, cấp cho cá nhân với khoá trên cloud HSM ([Certum](https://shop.certum.eu/open-source-code-signing-on-simplysign.html)) [chưa kiểm có nhận hồ sơ cư dân Việt Nam]. Updater của Tauri v2 bắt buộc chữ ký riêng (minisign), mất khoá là mất kênh cập nhật ([Tauri v2 Updater](https://v2.tauri.app/plugin/updater/)). MSIX qua Store được Store ký miễn phí, nhưng Tauri hiện chỉ sinh EXE và MSI, và bản lên Store phải offline, tự cập nhật và đã ký ([Tauri: Microsoft Store](https://v2.tauri.app/distribute/microsoft-store/)); với kiến trúc tải 5,6 đến 11,6 GB model lúc chạy, NSIS hợp hơn [suy luận].

### Khuyến nghị theo thứ tự ưu tiên

| Ưu tiên | Việc | Vì sao, xong khi nào |
|---|---|---|
| 1 | Ổn định CI rẻ: ghim `rust-toolchain.toml` và nâng có lịch; bật branch protection + required checks cho 3 job ubuntu và job Windows; thêm Dependabot hoặc lịch rà advisory hằng tuần; đưa `graders.test.mjs` và test 4 crate nhỏ vào `test.yml`; xoá script `test:e2e` chết | CI xanh 5 lần liên tiếp trên `main` |
| 2 | Dọn repo (chỉ xoá trong git, lịch sử vẫn giữ): zip InnoStart, `stdin.txt`, `teamwork_projects/liva_banking_harness/`, WAV của `omnivoice_poc`, các báo cáo teamwork không ai tham chiếu, `tests/websocket_stress_test.py`, `tests/e2e-stress.js`, log 498 KB, `liva-ai-tests/`; sửa README (10 crate) và `copyright` | Giảng viên hay nhà tuyển dụng mở repo thấy gọn |
| 3 | Dọn giấy phép: bỏ `en_US-lessac` khỏi `full`; gỡ Mixamo, `pio`, `live2d.min.js` (xem Phần 4); ghi nguồn Tripo; thêm `license` + `licenseUrl` cho từng mục manifest và hiện ở cửa sổ setup | Điều kiện để xin SignPath sau này |
| 4 | Quyết PR `#41` trước 10/01/2027: merge hoặc cắt các hàng phụ thuộc khỏi phạm vi cốc v1 | Gỡ nút cổ chai lớn nhất |
| 5 | Sau U2 trên máy sạch: phát hành `v0.9.0-coc` thành GitHub Release thật (NSIS CPU chưa ký + `SHA256SUMS.txt` + hướng dẫn "More info, Run anyway", ghi chú Smart App Control) | Lấp lỗ "chưa từng phát hành" trên CV |
| 6 | Sau cổng: ký mã bằng Certum Open Source hoặc OV cloud qua `signCommand`; updater Tauri; bộ cài CUDA tách riêng; tách god file; xét MSIX khi tới Beta công khai | Không đáng tiền và rủi ro trước 28/02 |

## Phần 8. Phạm vi đồ án và lộ trình tới 28/02/2027

### Đề tài nên là "Lyra Cốc v1", không phải "cả Lyra" hay "chỉ cốc"

"Cả Lyra" (khoảng 400 nghìn dòng tính cả UI và script) quá rộng để bảo vệ, còn "chỉ cốc" không đứng riêng được về kỹ thuật, vì cốc là thân nối qua Body Link về lõi trên PC [suy luận]. Đề tài hợp lý nhất là **"Lyra Cốc v1: trợ lý giọng nói tiếng Việt chạy cục bộ, thân là cốc Pi 5"**. **Trong phạm vi chấm**: cốc Pi 5 (Body Link, N40 wake trên Pi, N41 mute + LED, N42 khử vọng, N38/N39 hẹn giờ và thông báo, N44 tối thiểu 3 lệnh cục bộ), lõi PC (chat, STT/TTS tiếng Việt, bộ nhớ), bộ cài Windows bản CPU, và bộ đánh giá. **Ngoài phạm vi chấm** (giữ trong repo, ghi là tính năng mở rộng): CUA, client Android, Telegram, Messenger, API OpenAI, nhóm `experimental`, bộ cài CUDA, và N43 camera (chỉ làm nếu dư thời gian). **Vòng tay**: loại khỏi đồ án này, khớp `QD-VONG-TAY-TACH`. Nên ghi điều này thành một quyết định `QD-DO-AN` trong lộ trình để mọi agent làm việc theo cùng phạm vi.

Yêu cầu đồ án của trường là ẩn số lớn nhất. Không tìm được văn bản chính thức của trường về tiêu chí chấm (nhóm hay cá nhân, số trang, có bắt buộc ERD/CSDL không) [chưa kiểm]; nguồn duy nhất là mô tả một eProject sinh viên nhắc "coding, documentation, ER diagrams, testing, and a final project report" ([GitHub eProject](https://github.com/ibtisamadnan16-oss/Movie-Booking-System-2nd-Semester-Project)) [chưa kiểm toàn văn]. Nếu trường chấm theo tài liệu vòng đời phần mềm, Lyra có SQLite (bảng `timers`, `turn_telemetry`, `facts`) để vẽ ERD, và nên trích một bộ tài liệu đồ án riêng khoảng 30 đến 50 trang từ `docs/01` đến `docs/03` thay vì nộp nguyên 6.800 dòng tài liệu sống [suy luận].

### Bộ đánh giá là con bài data science, nhưng phải có thống kê

Lyra đã có tài sản đánh giá hiếm thấy ở sinh viên: bộ **36 việc tiếng Việt** trong 6 nhóm (trả lời ngắn kiểu nói, đáp án kiểm được, nên từ chối, không nên từ chối, nhiều lượt, chống chèn lệnh) với 8 hàm chấm bằng code ([lyra-tasks.json](../../scripts/eval/lyra-tasks.json)); bộ **60 kịch bản bộ nhớ** kiểu LongMemEval; WER FLEURS-vi; phân vị độ trễ trong bảng `turn_telemetry`. Repo ghi pass@1 = **87,0%** (WIN1, CUDA, k=3, 108 lượt) và **77,8% (28/36)** khi chạy lại độc lập trên Mac ([01-lo-trinh.md](./01-lo-trinh.md) hàng N80) [chưa kiểm]. Khoảng Wilson 95% của 28/36 là khoảng **62% đến 88%** (nhóm nghiên cứu tự tính), tức chênh lệch giữa hai máy chưa chắc có ý nghĩa thống kê. Muốn kết luận được, cần 100 đến 150 việc, chạy nhiều lượt và báo khoảng tin cậy [suy luận].

Định vị portfolio [suy luận]: biến các bộ đo thành sản phẩm chính bằng một notebook Python/pandas chạy lại được, đọc trace JSONL và `turn_telemetry`; có khoảng tin cậy và kiểm định cho các A/B (Parakeet với Nemotron, GTCRN bật/tắt, ngưỡng bộ nhớ chọn trên dev và báo trên test, model ứng viên); có dashboard p50/p95 độ trễ theo commit; và đưa báo cáo `test_runs/` đã khử thông tin cá nhân vào repo để mọi con số trong README đều kiểm được. Đây là thứ phân biệt Lyra với các "AI assistant" demo khác. Khi trình bày, nên chủ động nói rõ vai trò của chủ dự án (kiến trúc, các quyết định `QD-...`, thiết kế bộ đo, chạy phần cứng) và phần do agent sinh.

### Lộ trình theo ngày

Lộ trình dưới đây dựa vào số hàng việc còn mở trong repo, không dựa vào tốc độ đo được, vì clone nông không có lịch sử commit [suy luận]. Điểm khác so với ghi chú gốc: **Tết Nguyên đán 2027 rơi vào khoảng 06/02/2027** [chưa kiểm ngày chính xác], nên đóng băng và phát hành phải xong trước Tết, không để vào nửa đầu tháng 2.

| Khoảng ngày | Việc chính | Xong khi |
|---|---|---|
| 11/12 đến 20/12/2026 | Sửa nhanh các chỗ "nói khác làm" (hardware_aec, temperature, lịch sử widget, README, config opt-in); ghim toolchain, branch protection, dọn repo; dựng Pi theo `BRINGUP-CHECKLIST.md`; chạy K1 đo cấu hình vẽ | `selftest.sh` xanh trên Pi; CI xanh liên tiếp trên `main` |
| 21/12/2026 đến 10/01/2027 | Soak nhiệt 30 đến 35 °C, khoá nguồn, N41 mute phần cứng, N42 một lớp khử vọng; đo baseline đầu cuối bản release (PC chỉ CPU, PC có GPU, đường cốc); thu 30 đến 60 phút giọng hội thoại; quyết PR `#41` | Nghiệm thu đúng cột của lộ trình; có file số đo baseline có ngày, commit, máy |
| 11/01 đến 31/01/2027 | N40 wake trên Pi; N44 3 lệnh; GTCRN chỉ cho VAD và kênh ASR XVF3800; nối cảm xúc lượt thoại + VRMA + dọn asset; chạy toàn bộ bộ đánh giá trên cùng một commit; soak từ 8 giờ | Soak không treo; bộ số đo hoàn chỉnh; notebook bản đầu |
| 01/02 đến 05/02/2027 | Đóng băng tính năng; U2 trên máy sạch; tag `v0.9.0-coc` + GitHub Release; quay video U16 dưới 90 giây | Release công khai tải được |
| Khoảng 06/02 đến 14/02/2027 | Tết; chỉ dùng làm đệm cho lỗi phần cứng | Không đặt việc bắt buộc |
| 15/02 đến 28/02/2027 | Viết báo cáo đồ án và báo cáo đánh giá; N43 chỉ khi dư; rà cổng Mốc 4 | Mốc 4 đạt ít nhất 7/8 (N43 có thể hoãn, ghi rõ) |

### Danh sách việc hợp nhất, theo thứ tự ưu tiên

P0 là tuần này, P1 trước 10/01, P2 trước 31/01, P3 trước cổng 28/02, P4 sau cổng.

| Mã | Mức | Việc | Phần |
|---|---|---|---|
| R8-1 | P0 | Ghi quyết định `QD-DO-AN`: đề tài "Lyra Cốc v1", danh sách trong và ngoài phạm vi | 8 |
| R8-2 | P0 | Thêm `hardware_aec` vào HELLO của `liva-cup-bridge`, thống nhất tên capability với spec | 5 |
| R8-3 | P0 | Widget gửi lịch sử hội thoại; lõi đọc temperature/topP/maxTokens từ config | 1 |
| R8-4 | P0 | Sửa README (hàng đợi, token OpenAI, 10 crate) và `copyright`; đưa geolocation, VieNeu về opt-in; gỡ số giả (báo cáo teamwork, chú thích Parakeet, manifest `turn-shadow`) | 1, 2, 7 |
| R8-5 | P0 | Ghim `rust-toolchain.toml`, bật branch protection + required checks, thêm Dependabot, đưa test 4 crate nhỏ và `graders.test.mjs` vào CI | 7 |
| R8-6 | P0 | Dọn repo: zip và bản trùng InnoStart, `stdin.txt`, WAV POC, test WebSocket cũ, `test:e2e` | 7 |
| R8-7 | P0 | Dựng Pi theo checklist, chạy `selftest.sh`; chạy K1 đo cấu hình vẽ trên Pi | 4, 5 |
| R8-8 | P1 | Soak nhiệt trong ống thật ở 30 đến 35 °C, 120 phút; sửa đường gió nếu vượt 75 °C | 5 |
| R8-9 | P1 | Khoá nguồn: `PSU_MAX_CURRENT=5000`, trigger cố định hoặc che nút, buck chịu 20 V, cầu chì + TVS; RUNBOOK theo rev 6.2.1 | 5 |
| R8-10 | P1 | N41 dùng chân mute X0D30; N42 một lớp khử vọng, 0/20 tự ngắt | 5 |
| R8-11 | P1 | Đo baseline đầu cuối bản release (CPU, GPU, cốc); thu 30 đến 60 phút giọng hội thoại của chủ dự án | 1, 2 |
| R8-12 | P1 | Quyết PR `#41`: merge hoặc cắt hàng phụ thuộc | 7 |
| R8-13 | P2 | N40 wake trên Pi (công thức sạch nếu kịp, `asr_prefix` làm dự phòng); N44 với 3 lệnh luật | 2, 5 |
| R8-14 | P2 | GTCRN chỉ cho VAD; bật kênh ASR XVF3800; thử ngưỡng Smart Turn 0,80 đến 0,85 trên giọng thật | 2 |
| R8-15 | P2 | Nối cảm xúc + chữ cho lượt thoại; chuyển sang VRMA; gỡ Mixamo/`pio`/`live2d.min.js`; VRM mẫu; sửa bảng viseme tiếng Việt | 4 |
| R8-16 | P2 | Bộ đánh giá: mở rộng 36 việc lên 100 đến 150; K50 tách dev/test + ablation; `wer_bench` GTCRN bật/tắt; commit JSON + notebook có khoảng tin cậy | 1, 3, 8 |
| R8-17 | P3 | U2 trên máy sạch; GitHub Release `v0.9.0-coc` (NSIS CPU chưa ký + SHA256) | 7 |
| R8-18 | P3 | Bỏ `en_US-lessac` khỏi `full`; thêm trường `license` cho manifest | 7 |
| R8-19 | P3 | Phụ lục tuân thủ Luật 91/2025 + NĐ 356/2025; siết quyền sau khi đọc dữ liệu không tin cậy | 3 |
| R8-20 | P3 | Video U16 dưới 90 giây; báo cáo đồ án 30 đến 50 trang trích từ `docs/` | 8 |
| R8-21 | P4 | A/B model trong họ Gemma 4; A/B định dạng gọi công cụ gốc; đo offload một phần | 1 |
| R8-22 | P4 | A/B STT (PhoWhisper, Zipformer); VieNeu INT8 + streaming; wake "Hey Lyra" bản sạch phát tán được | 2 |
| R8-23 | P4 | Sửa truy hồi bộ nhớ; khoá và bí mật (zeroize, Credential Manager, mã hoá L3); CUA UIA-first + verifier Qwen3-VL-2B | 3 |
| R8-24 | P4 | Làm lại 22 nhân vật bằng VRoid; gộp hai đường vẽ; lưu trữ `mobile_client` | 4 |
| R8-25 | P4 | Vòng tay: phần mềm Giai đoạn 0 ở repo riêng (chỉ khi cốc đúng tiến độ), phần cứng sau cổng | 6 |
| R8-26 | P4 | Ký mã (Certum hoặc OV), updater Tauri, bộ cài CUDA, tách god file | 7 |

Ba câu hỏi chỉ chủ dự án trả lời được và quyết định lại cả bảng trên: hạn nộp và bảo vệ đồ án thật của trường (có thể sớm hơn 28/02), đồ án làm nhóm hay cá nhân, và bộ Pi đã thực sự về đủ linh kiện chưa (Pi 5, XVF3800, màn DFR1262, camera).

## Kết luận

Lyra đã được tối ưu theo bề rộng: rất nhiều tính năng, nhiều lớp an toàn, tài liệu dày, CI chặt. Nhưng cả đồ án lẫn hồ sơ data science đều được chấm theo bề sâu của bằng chứng: một con số có ngày, commit, máy và khoảng tin cậy thuyết phục hơn mười tính năng chưa đo. Hầu hết các lỗi tìm thấy trong đợt này không phải lỗi thuật toán mà là **lệch giữa lời mô tả và hành vi thật** (README, dashboard, spec, báo cáo teamwork), một dấu hiệu điển hình của cách làm nhiều agent song song khi không có bước kiểm "lời hứa so với mã". Một bài test nhỏ kiểm các khẳng định quan trọng của README (giá trị mặc định, số crate, capability của cốc) sẽ rẻ hơn nhiều so với việc bị người chấm phát hiện [suy luận].

Với cốc, phần mã đang đi trước phần cứng chứ không phải ngược lại. Mười một tuần tới vì vậy là bài toán đo đạc: nhiệt trong ống, nguồn, một lớp khử vọng, từ đánh thức trên Pi. Viết thêm mã lúc này giúp ít hơn bật Pi lên và ghi số. Nếu giữ được kỷ luật đó, "Lyra Cốc v1" có thể trở thành một đồ án hiếm có: trợ lý tiếng Việt chạy cục bộ, có thân vật lý, và mọi tuyên bố đều kèm số đo kiểm lại được.

## Liên quan

- [Lộ trình](./01-lo-trinh.md): nơi duy nhất giữ việc đang mở. Chưa đề xuất `R8-*` nào được lấy lên.
- [Đề xuất backlog Lyra](./14-de-xuat-backlog-lyra.md): Mốc 4–6, `QD-VONG-TAY-TACH`, ngoại lệ hạn mức cho việc sửa chỗ nói sai.
- [Đặc tả Body Link v1](./10-body-link-spec.md) và [liva-cup-bridge](../02-thanh-phan/10-liva-cup-bridge.md): chỗ lệch capability `hardware_aec` ở Phần 5.
- [Harness và system prompt](../01-kien-truc/05-harness-va-system-prompt.md): hai harness của một lượt chat ở Phần 1.
- Nghiên cứu cùng chủ đề trước đây: [LLM nhỏ tiếng Việt](./07-nghien-cuu-llm-nho-tieng-viet.md), [lượt nói tiếng Việt](./08-nghien-cuu-luot-noi-tieng-viet.md), [phát hành Beta](./09-nghien-cuu-phat-hanh-beta-windows.md), [so sánh liva-cua và Cua Driver](./12-so-sanh-liva-cua-va-cua-driver.md), [avatar: trang phục và lỗi hoạt ảnh](./13-de-xuat-avatar-trang-phuc-va-loi-hoat-anh.md).
