---
title: "Khó khăn từng phần của Lyra (12/12/2026): thu hẹp để kịp đẹp"
updated: 2026-12-12
commit: c5cc194f
status: living
covers:
  - liva-ui/src/cup/CupApp.vue
  - liva-ui/src/workers/avatarWorker.ts
  - liva-native-core/src/agent/graph/intent.rs
  - liva-native-core/src/cognitive/deterministic_writer.rs
---

# Khó khăn từng phần của Lyra: thu hẹp để kịp đẹp

Tài liệu này lưu báo cáo "Khó khăn từng phần của Lyra" mà chủ dự án gửi ngày 12/12/2026. Báo cáo gộp chín ghi chú nghiên cứu: giao diện cốc và màn hình, mô hình 3D, hoạt ảnh, lõi AI, giọng nói, bộ nhớ và an ninh, phần cứng cốc, vòng tay, kỹ thuật và quy trình. Kết luận chính của báo cáo:

- Việc cần làm tới cổng "cốc v1" (28/02/2027) khoảng **145–215 ngày công**, trong khi một người chỉ có chừng 9 tuần, nên phải thu hẹp phạm vi.
- Lyra trong cốc chưa đẹp vì ba lý do, xếp theo sức nặng: nhân vật vẽ quá nhỏ, mô hình là lớp vỏ liền khối nên mắt không động, và chuyển động chạy bằng công thức.
- Báo cáo đưa ra một công thức 18 bước để sửa phần hình ảnh, kèm 20 quyết định chỉ chủ dự án làm được.

**Nguồn và giới hạn.**

- Báo cáo gốc là một tệp Markdown 506 dòng, do một đợt nghiên cứu tự động làm trên bản chỉ đọc của repo, với `main` ở commit `c5cc194f`.
  - Đợt đó không chạy Lyra, Pi 5 hay model thật nào.
  - Vài kết luận về bộ định tuyến từ khoá, bộ ghi nhớ và 28 clip là do người nghiên cứu viết lại lô-gic bằng Python để thử.
  - Mọi ước lượng ngày công là suy luận.
- Từ mục [Báo cáo gốc](#báo-cáo-gốc) trở đi là lời của báo cáo, giữ nguyên nội dung. Chỉ có hai chỗ đổi:
  1. Dòng tiêu đề của báo cáo ("Lyra cần thu hẹp để kịp đẹp") được bỏ, và đoạn mở đầu được gắn nhãn "Tóm tắt".
  2. Ở 15 chỗ báo cáo sai hoặc nói quá, có chèn một liên kết "(đính chính A…)" trỏ về [Phần 0.2](#02-đính-chính). Câu chữ của báo cáo không đổi.
- Ngày ghi tài liệu này, `origin/main` vẫn ở `c5cc194f`, nên mã báo cáo đọc chính là mã hiện tại trên `main`. Toạ độ dòng trong báo cáo gốc tính trên commit đó.
- **Chưa đề xuất nào vào [lộ trình](./01-lo-trinh.md).** 20 quyết định ở mục [Hai mươi quyết định chỉ chủ dự án làm được](#hai-mươi-quyết-định-chỉ-chủ-dự-án-làm-được) vẫn chưa được chốt.

## Phần 0. Kiểm chứng ngày 12/12/2026

**Cách kiểm.**

- Lead kiểm báo cáo ngay trong ngày nhận, cùng bốn phiên kiểm phụ chạy song song, mỗi phiên một nhóm phần. Tổng cộng khoảng 70 khẳng định có dẫn tệp và dòng.
- Mọi phép kiểm đọc mã ở `origin/main` `c5cc194f`. Các nhánh chưa gộp được đọc bằng `git show`, không checkout.
- Không build, không chạy Lyra, Pi hay model nào.
- Bộ định tuyến từ khoá và bộ ghi nhớ được kiểm bằng cách đọc luật và chép regex sang Python. Như vậy phần này vẫn là mô phỏng, giống cách báo cáo làm.
- Thông số màn DFR1262 lấy từ trang sản phẩm của DFRobot.

### 0.1 Kết luận kiểm chứng

- **Kết luận chính đứng vững.**
  - Các phép cộng tính lại đều đúng: 145–215 ngày công, 51–78 ngày công cho 18 bước, và 78 ngày lịch từ 12/12 tới 28/02/2027.
  - Ba nguyên nhân khiến Lyra trong cốc chưa đẹp đều có trong mã. Tính lại từ máy quay ở (0; 1,05; 5,8), góc nhìn dọc 30° và tỉ lệ 0,72: nhân vật cao 1,55 m chiếm 35,8–35,9 % chiều cao màn, tức khoảng 55 mm; mặt rộng 4,7–5,4 mm.
- **Lộ ra một lỗi thật mà báo cáo đọc nhầm.** Đầu không "rung 0,4°" mà trôi tới khoảng ±5° và giật khoảng 1,3°, vì hàm nhiễu `simplex2D` vừa sai hằng chia vừa gián đoạn. PR #274 (chưa gộp) viết lại hàm này ([A1](#02-đính-chính)).
- **Một khẳng định về bộ nhớ chỉ đúng một nửa, và phần sai làm rủi ro nặng hơn** ([A2](#02-đính-chính)). Lượt hội thoại cũ vẫn được RAG đưa vào lời nhắc, nên lời của khách cũng vào được theo đường này.
- Các chỗ sai hoặc nói quá còn lại nằm ở 0.2 và 0.3. Không chỗ nào đổi thứ tự ưu tiên mà báo cáo đề xuất.

### 0.2 Đính chính

| Mã | Báo cáo nói | Thực tế | Neo |
|---|---|---|---|
| A1 | Đầu chỉ rung khoảng 0,4° theo nhiễu simplex | Hàm `simplex2D` có ba bản (worker, composable, utils), và cả ba mắc hai lỗi. Thứ nhất, hàm chia cho 6 thay vì 47, nên đầu ra đạt ±14 thay vì ±1. Thứ hai, hàm trộn phép xoay lưới của simplex Gustavson với cách chia tam giác của OpenSimplex và thiếu đỉnh phụ, nên nhảy tới 4,6 giữa hai điểm sát nhau. Hệ số micro-sway 0,005 + 0,002 rad (khoảng 0,4°) vì thế thành đầu trôi tới khoảng ±5° gật và ±3,9° quay, và giật khoảng 1,3° mỗi khi qua ranh giới ô. PR #274 viết lại đúng OpenSimplex 2D: đầu ra ±0,866, liên tục. Ý "đầu không quay theo ánh nhìn" vẫn đúng | `liva-ui/src/workers/avatarWorker.ts#simplex2D`, `liva-ui/src/utils/openSimplexNoise.ts#simplex2D` |
| A2 | Điều đã nhớ về người dùng không bao giờ được đưa vào lời nhắc | Chỉ đúng với fact có cấu trúc: khối `<user_profile>` không được đưa vào. Còn lượt hội thoại cũ (dạng "Người dùng: … / LIVA: …") thì vẫn được RAG lấy ra (top 3, ngưỡng 0,832, bỏ 5 lượt gần nhất) và chèn vào tin cuối của người dùng, ở cả đường chữ lẫn đường giọng, miễn có model nhúng. Hệ quả có hai: lời của khách cũng vào lời nhắc theo đường này, và lệnh "Quên…" (chỉ đè `[FORGOTTEN]` lên fact) không gỡ được lượt thô. Muốn có chế độ khách thì phải chặn cả việc lưu lượt cho RAG | `liva-native-core/src/agent/graph/memory_scope.rs#recall_context_scoped`, `liva-native-core/src/llm/prompt/chat_prompt.rs#inject_memory_into_latest_user`, `liva-native-core/src/llm/prompt/chat_prompt.rs#user_turn_with_memory` |
| A3 | `reset_memory` chưa viết trong khi giao diện có nút xoá toàn bộ; dữ liệu nhớ trải trên 17 bảng | `reset_memory` đúng là chưa viết, nhưng nút "Reset trí nhớ" không gọi nó mà gọi `memory:delete_subject`, lệnh này đã có. Lệnh đó xoá cứng 13 bảng và sót 5 bảng: `evidence_log` (có trigger chặn DELETE), `facts_history`, `session_events`, `session_checkpoints`, `memory_conflict_queue`. Đếm được khoảng 21 bảng có thể chứa nội dung ký ức; số 17 chỉ là một chú thích trong mã | `liva-ui/src/components/dashboard/SettingsView.vue:429`, `liva-native-core/src/db/deletion.rs#delete_subject`, `liva-native-core/src/commands/memory.rs:1079` |
| A4 | Ngưỡng thăng hạng từ đánh thức là "không quá 1 lần nhầm mỗi giờ", quá lỏng | Cổng thật là 0,50 lần mỗi giờ: model C28c bị giữ ở dạng tuỳ chọn vì đo được 1,00 lần mỗi giờ trên nhạc. Số 1,0 chỉ là mặc định của công cụ đo. Lập luận vẫn đứng một phần: 0,50 lần mỗi giờ × 16 giờ là 8 lần tự kích mỗi ngày | `liva-native-core/src/bin/wakeword_benchmark.rs#DEFAULT_MAX_FPPH`, `liva-native-core/src/wake.rs:74` |
| A5 | 1.352 ms từ từ đầu tiên tới khung âm thanh đầu tiên là vì VieNeu chưa phát theo từng khung | Quãng này gồm cả thời gian mô hình sinh xong mệnh đề đầu lẫn thời gian VieNeu tổng hợp trọn mệnh đề. Lần đo C40 dùng VieNeu, vốn là tuỳ chọn; mặc định là Piper. Tài liệu đo không ghi nguyên nhân | `liva-native-core/src/tts/vieneu/mod.rs` |
| A6 | Model nguội sau 5 phút nghỉ thì lượt đầu mất 7–10 giây | Con số 7–10 giây đo ở lượt đầu sau khởi động, khi STT được nạp lười. Lượt đầu sau khi model bị dỡ vì nghỉ 300 giây thì chưa ai đo; chỉ suy ra được vì cùng cơ chế | `liva-native-core/src/boot.rs#check_voice_idle_unload` |
| A7 | #41 và #55 lệch `main` ở 17 tệp của lõi AI; `engine.rs` dài 3.482 dòng | Diff ba chấm dưới `liva-native-core/src` ra 8 tệp với #41 và 12 tệp với #55. `engine.rs` dài 3.482 dòng trên `main` và 3.638 dòng trên hai nhánh đó. Hai nhánh tụt sau `main` 303 commit | — |
| A8 | Khoảng 7.000 dòng mô-đun mồ côi | Không có nguồn. Các mô-đun mà tài liệu ghi là mồ côi hoặc thử nghiệm cộng lại khoảng 3.100 dòng | — |
| A9 | Dáng đứng yên là tổng các sóng sin; hơi thở bị tắt khi có clip chạy | Trên `main`, dáng đứng hiển thị là clip Mixamo `idle.fbx`, nên hơi thở thủ tục gần như luôn tắt. Dáng sóng sin chỉ lộ ra khi bỏ FBX, như PR #264 và PR #269 làm | `liva-ui/src/composables/mixamoClipLoader.ts#DEFAULT_MIXAMO_CLIP_PATHS` |
| A10 | Trong 28 clip VRMA, hông không dịch chuyển milimét nào | 7 trên 28 clip có dịch hông, từ 0,012 m (`surprised`) tới 0,090 m (`jump_small`). Bộ nạp VRMA chỉ đọc kênh quaternion nên bỏ phần này khi chạy, vì vậy kết luận thực tế không đổi. Chi tiết `cheer` đối xứng gương, 127,1° hai bên, là đúng | `liva-ui/src/composables/vrmaClipLoader.ts:95` |
| A11 | README nói mô hình "chuyên gia" 12B chỉ có trong cấu hình | README trên `main` không nhắc tới 12B. Mô hình chuyên gia đã nối vào đường chat và được tráo vào nếu có tệp; nó chỉ chưa có trong manifest tải. Ý "hàng đợi ưu tiên không nằm trên đường chạy" thì đúng | `liva-native-core/src/lib.rs#handle_chat_completion_scoped` |
| A12 | `liva-cua` có 374 bài kiểm thử; "mắt" dùng `EnumChildWindows` | Có 333 bài: 141 `#[test]` và 192 `#[tokio::test]`. Phần nhận diện đúng là dùng `EnumChildWindows`, nhưng crate có dùng UIA thật cho Show-Me-How | — |
| A13 | Thêm mã lệnh cho vòng tay kéo theo ba crate khoảng 19.000 dòng; giao thức chỉ cho một cốc một phiên | Con số 19.169 dòng là tính cả kiểm thử của body-link, cup-bridge và body-sim. Riêng mã nguồn khoảng 12.000 dòng, cộng thêm `liva-native-core/src/cup` 9.696 dòng. Hello đã có trường `capabilities` để đàm phán. Giới hạn một cốc nằm ở lúc chạy (chỉ một tuyến thoại), không nằm trong giao thức | `crates/liva-body-link/src/message.rs:417` |
| A14 | Router lên chậm hơn 30 giây thì kiosk thoát | 30 giây là thời gian kiosk chờ cầu nối cục bộ `127.0.0.1:9444`. Mạng lên chậm thì cầu nối lên chậm và kiosk hết giờ chờ, nên router chỉ ảnh hưởng gián tiếp | `deploy/cup/kiosk-autostart.sh` |
| A15 | Bộ định tuyến từ khoá không có tập câu "không phải lệnh" để thử | Có khoảng 10 câu kiểm thử âm, ví dụ "làm bài tập xong chưa" và "play the next song" phải ra Chat. Nhưng không câu nào cho nhánh thời tiết hay nhánh nhìn màn hình. Cả năm câu bị hiểu nhầm mà báo cáo nêu đều khớp với luật trong mã | `liva-native-core/src/agent/graph.rs:607`, `liva-native-core/src/agent/graph/intent.rs#route_intent` |

### 0.3 Lệch nhỏ, không đổi kết luận

- **Khung hình:** chân nhân vật nằm ở khoảng 94 % chiều cao màn chứ không phải 96 %, vì máy quay chúc xuống 0,49°.
- **Trang cốc:** có tín hiệu "đang nghe" qua viền sáng (chỉ có tác dụng nếu mô hình có biểu cảm `rimListen`) và một biểu ngữ trên màn. Hướng tiếng của XVF3800 thì đúng là không được dùng ở đâu.
- **Cử chỉ:** chỉ vẫy tay là ghi đè cứng. Gật và lắc được cộng thêm vào góc hông.
- **Đèn trên PR #266:** nhánh này giữ bộ 5 đèn cũ cho model không dùng MToon. `main` vốn đã không dùng tone mapping.
- **"+1015,7 ms":** con số này có thể là trung vị của hiệu từng cặp. Nên gọi là "chưa giải thích" hơn là "tự mâu thuẫn".
- **Bộ đánh giá:** khoảng tin cậy Wilson coi 108 lượt chạy là độc lập, nhưng thực chất chỉ có 36 bài, nên khoảng thật rộng hơn. Ở nhánh mở rộng 102 bài, "30 bài" là phần tách làm tập thử, chưa có kết quả chạy.
- **MCP:** `npx -y` không ghim phiên bản chỉ có trong tệp cấu hình mẫu. Bộ lọc 14 chuỗi chỉ đổi `<` thành `&lt;` và chỉ áp cho `<tool_result>`, không áp cho mô tả công cụ.
- **Model nhúng:** mỗi vector có lưu id của model nhúng. Khi đổi model, vector cũ bị bỏ qua lúc truy xuất, chỉ để lại một dòng cảnh báo trong log; chưa có công cụ nhúng lại.
- **Tài liệu bộ nhớ:** chu kỳ bán rã thật khoảng 20,8 ngày. Về phiên bản lược đồ, ngoài số 15 và 18, tài liệu còn ghi cả số 14; mã ghi 19.
- **Tài liệu 15** (PR #270):
  - 9,8 mm là số trước khi sửa; sau khi sửa là 0 mm.
  - Ngón lấn 4,8 mm chỉ xảy ra ở dáng nắm tay và chỉ tay.
  - "Phóng to khoảng 3 lần" nói về các lỗi còn sót.
  - Bộ đèn ACES 1,3 / 0,6 / 1,3 là bộ T1, không thuộc lựa chọn V4.
- **`AGENTS.md`:** luật chạy tuần tự chỉ áp cho build và kiểm thử.
- **Đếm tên:** có 252–287 tên `LIVA_*` khác nhau tuỳ phạm vi đếm, không phải 242.
- **22 lần `main` đỏ** trong khoảng 30/11–08/12: 16 lần ở workflow kiểm thử, 3 lần ở bản phát hành chạy theo lịch, 3 lần ở CI của Body Link.
- **Bảng "Bảy chỗ tài liệu trước nói sai":** bốn chỗ kiểm được trên repo đều đúng (88 US$, K60, khử vọng phần cứng, khung hình). Ba chỗ về điều khoản Tripo, bằng sáng chế Pison và con số 18,1 % là nguồn ngoài, lượt này chưa kiểm lại.

### 0.4 Màn không cảm ứng: tài liệu hướng dẫn trong repo chưa theo kịp

Báo cáo nói đúng là màn DFR1262 không có cảm ứng. Trang sản phẩm của DFRobot xác nhận điều này ("This display does not feature a touch interface"). Trang đó cũng ghi:

- độ sáng điển hình 450 cd/m², tần số quét 50 Hz;
- nhận hình qua bo HDMI đi kèm, cấp nguồn 5 V qua cổng Micro USB.

Báo cáo đã nêu trang cốc còn mang nút bấm. Điều báo cáo chưa nêu là [Hướng dẫn người dùng Cốc Lyra](../03-phat-trien-van-hanh/06-huong-dan-nguoi-dung-coc-lyra.md) cũng hướng dẫn thao tác chạm: vuốt từ mép trên, "chạm 3 lần liên tiếp" vào thanh trạng thái, và thanh trạng thái "sáng lại ngay khi chạm". Lượt này chưa sửa tài liệu hướng dẫn.

### 0.5 Bối cảnh sau ngày chụp

- **VRoid:** việc dựng thử Lyra bằng VRoid (thẻ K93) đã được giao cho máy case qua hub điều phối từ tối 11/12. Báo cáo thì nhận định việc này nên do chủ dự án tự tay làm. Lúc ghi tài liệu này, K93 chưa có báo cáo.
- **Quạt hút và nhận lệnh offline:** ngày 12/12, máy Mac được giao thẻ K104 (đưa quạt hút 40 mm vào bản vẽ) và K105 (thử Vosk với ngữ pháp cố định cho lệnh tiếng Việt). Đó là hai việc báo cáo nêu là chưa có người làm.
- **PR liên quan:** PR #273 sửa tài liệu giấy phép dữ liệu từ đánh thức; báo cáo có nhắc nhánh của PR này. PR #274 sửa hàm nhiễu ([A1](#02-đính-chính)).
- **Trùng câu hỏi đã có:** ba trong 20 quyết định trùng câu hỏi đã có trong kế hoạch hoàn thiện nhân vật (nằm ngoài repo):
  - chất liệu: đã chọn PBR cho Bellatrix trên màn PC; báo cáo đề nghị chọn lại bằng phép thử mù qua phim;
  - Mixamo: đã chọn gỡ khỏi repo công khai; PR #269 chờ gộp;
  - làm lại Lyra bằng VRoid: đã chọn dựng thử thô trước, giao qua K93.
- **Tài liệu 16** (PR #271) là đợt nghiên cứu một ngày trước báo cáo này. Bảng "Bảy chỗ tài liệu trước nói sai" của báo cáo sửa vài điều trong đó.

## Báo cáo gốc

**Tóm tắt.** Khó khăn lớn nhất của Lyra không nằm ở một phần riêng nào mà ở phép cộng: chín ghi chú nghiên cứu ước lượng khoảng **145–215 ngày công** cho những việc cần làm, kể cả khi đã chọn phương án hẹp ở mọi phần, trong khi từ 12/12/2026 tới cổng "cốc v1" ngày 28/02/2027 chỉ còn **78 ngày, khoảng 9 tuần làm việc** sau khi trừ Tết, và người làm chỉ có một. Năm hàng còn mở của cổng đều cần đo trên phần cứng thật mà màn AMOLED và bo mic XVF3800 chưa về, trong lúc khoảng 22–26 nhánh mã đã viết xong đang nằm ngoài `main` vì mọi thứ phải qua một người duyệt. Riêng câu hỏi chủ dự án quan tâm nhất, vì sao Lyra trong cốc chưa đẹp, có ba nguyên nhân xếp theo sức nặng: nhân vật đang được vẽ quá nhỏ (khuôn mặt chỉ rộng khoảng **5 mm** trên màn), mô hình là một lớp vỏ sinh bằng AI nên mắt không liếc được và mí chỉ bật tắt, và chuyển động là các công thức sóng sin trong khi trang cốc mới nối mỗi phần nhép môi. Không shader nào sửa được ba thứ đó; đường ra là phóng nhân vật lên khung nửa người, dựng lại Lyra trên nền VRoid Studio rồi sửa trong Blender, nối ánh nhìn, đầu và hành vi theo trạng thái, và tự quay vài clip đứng yên. "Đẹp và chân thực" trên chiếc cốc này nên được hiểu là một nhân vật hoạt hình nhất quán, có dấu hiệu sống, nổi trên nền đen sau lớp phim khói, chứ không phải giống người thật. Gần như mọi con số về hình ảnh, nhiệt, khử vọng và độ trễ hiện có đều chưa được đo trên đúng thiết bị trong vỏ kín, nên bước đầu tiên ở phần nào cũng là nhìn và đo thật. Đề xuất của báo cáo: tháng 12 dành cho một tuần tích hợp, các việc gỡ rủi ro chỉ cần chiếc Pi đang có và phần "nhìn" của Lyra; tháng 1 dành cho lắp ráp và đo khi linh kiện về; tháng 2 chỉ để sửa lỗi chặn và diễn tập; còn vòng tay, 21 nhân vật khác, từ đánh thức chạy ngay trên Pi và bản beta công khai lùi sau cổng.

## Lyra hôm nay: lõi chạy tốt trên một máy, cốc mới chạy ngoài vỏ

Lyra (tên cũ là LIVA) là một trợ lý AI tiếng Việt chạy ngay trên máy của người dùng. Lõi viết bằng Rust (`liva-native-core`), giao diện viết bằng Vue và three.js (`liva-ui`), đóng gói bằng Tauri. Chiếc PC chính (i5-14600KF, RTX 5060 Ti 16 GB, trong dự án gọi là WIN1) chạy "bộ não": mô hình ngôn ngữ, nhận giọng nói, đọc thành tiếng, bộ nhớ. "Cốc Lyra" là phần thân: một Raspberry Pi 5, một màn AMOLED DFR1262 6,67 inch 1080×2400 điểm ảnh, 50 Hz, không cảm ứng, đặt đứng trong ống acrylic đường kính 130 mm dán phim khói cho 35 % ánh sáng đi qua, cùng mảng micro XVF3800, loa, và vòng 20 LED nằm trong một "giếng gương vô cực". Pi nói chuyện với PC qua giao thức Body Link, chạy chương trình `liva-cup-bridge` và một trang Chromium toàn màn hình vẽ nhân vật 3D định dạng VRM.

Tại ngày 12/12/2026, nhánh `main` đứng ở commit `c5cc194` từ 08/12 và không đổi trong bốn ngày. Lộ trình đã đóng 143 trên 173 hàng, nhưng Mốc 4 "Cốc bản đầu" (hạn 28/02/2027) mới đóng **3 trên 8 hàng**; năm hàng còn mở là N40 (từ đánh thức trên Pi), N41 (công tắc cắt mic và đèn báo), N42 (khử vọng, đạt 0 trên 20 lần tự ngắt lời), N43 (mặt nhìn theo người) và N44 (lệnh khi PC tắt), tất cả đều ghi điều kiện "trên Pi thật" (`docs/04-ke-hoach/01-lo-trinh.md:105`, `:141–150`, nhánh `main`). Cổng được định nghĩa là "cốc dùng được cả ngày trong nhà, không chỉ là cái mic nối dây về PC". Pi 5 và đợt linh kiện đầu về ngày 08/12, ngày 09/12 đã chạy và đo được với một màn HDMI thường, ngoài vỏ. Linh kiện nhỏ và mỏ hàn về khoảng 13–14/12; màn AMOLED đang trên đường; XVF3800 đặt từ kho ở Trung Quốc với thời gian 7–20 ngày làm việc, tức về trong khoảng 22/12/2026 tới 08–11/01/2027.

Những gì đã chạy và có số đo là thật và đáng kể: 2.327 bài kiểm thử Rust qua (tổng 2.770 khi tính cả các bộ khác) trên WIN1 ngày 08/12; một lượt trò chuyện "ấm" trên GPU mất 139–281 ms; lệnh huỷ có trung vị 0,5 ms; từ lúc người dùng ngừng nói tới lúc có khung âm thanh đầu tiên có trung vị 1.727 ms (23 mẫu, một máy); và trên Pi 5 thật trang cốc đạt trung vị 46 khung hình mỗi giây khi nhân vật nói liên tục ba phút. Phần còn lại của báo cáo nói về chỗ chưa ổn, nên cần đọc nó cùng với nền này: Lyra không phải dự án hỏng, mà là dự án đã viết nhanh hơn tốc độ tích hợp, đo và quyết định.

Báo cáo giữ nguyên cách phân loại bằng chứng của các ghi chú, vì nhiều kết luận quan trọng dựa trên phép tính chứ chưa dựa trên phép đo. Bảng dưới là quy ước dùng xuyên suốt.

| Nhãn trong báo cáo | Nghĩa là gì | Ví dụ |
|---|---|---|
| Đã kiểm trong mã | Người nghiên cứu tự đọc tệp, dòng, nhánh trong bản sao chỉ đọc của repo | Trần 30 khung hình mỗi giây ở `cupRenderProfile.ts` |
| Đã đo | Có phép đo do dự án ghi lại, kèm điều kiện đo | 46 khung hình mỗi giây trên Pi 5 với màn HDMI |
| Tự tính hoặc mô phỏng | Người nghiên cứu tính từ số trong mã, hoặc viết lại lô-gic bằng Python để thử, không chạy đúng chương trình thật | Khuôn mặt rộng 5 mm; câu "tăng vốn tiếng Anh" bị hiểu thành tăng âm lượng |
| Suy luận | Nhận định hoặc ước lượng công sức, chưa có số đo | Mọi con số "ngày công" trong báo cáo |
| Chưa đo trên máy thật | Chưa ai làm phép đo đó trên đúng thiết bị, đúng điều kiện | Hình trên màn DFR1262 sau phim khói; nhiệt trong ống kín |

Mọi ước lượng công sức đều là suy luận của người nghiên cứu và tính theo "ngày công" của một người làm trọn ngày, hoặc theo "buổi" (khoảng 3–4 giờ) ở phần phần cứng. Các đoạn nói về luật trong báo cáo là cách đọc văn bản luật của người không phải luật sư, không phải tư vấn pháp lý.

## Vì sao Lyra trong cốc chưa đẹp: ba nguyên nhân, xếp theo sức nặng

Ba ghi chú về màn hình, mô hình và hoạt ảnh được viết độc lập nhưng cùng chỉ về một chuỗi: người đứng cách cốc nửa mét trước hết phải **thấy được khuôn mặt**, rồi khuôn mặt đó phải **có mắt và mí biết động**, rồi cả người phải **phản ứng với cuộc trò chuyện**. Hôm nay cả ba mắt xích đều đứt, và mắt xích đầu là rẻ nhất để nối.

| Thứ tự | Nguyên nhân | Bằng chứng chính | Loại bằng chứng | Sửa bằng gì |
|---|---|---|---|---|
| 1 | Nhân vật quá nhỏ: cao khoảng 36 % màn (chừng 55 mm), mặt rộng khoảng 5 mm, mắt khoảng 1,1 mm | Camera và tỉ lệ ở `avatarWorker.ts:252`, `:1279–1280`; trang cốc truyền `avatar-scale 0.72` ở `CupApp.vue:1019–1020` | Đã kiểm trong mã, kích thước là tự tính | Đổi hai con số khung hình; một ngày kể cả đo lại |
| 2 | Mô hình là vỏ liền khối sinh từ một ảnh: tròng mắt vẽ trên da, mí là miếng dán bật tắt, miệng là một tấm nhỏ tách rời, tóc và áo dính vào thân | Tài liệu 13 và 15 của repo; không mở được tệp `.vrm` nào vì `.gitignore` loại chúng | Đọc từ tài liệu dự án; nhận xét thẩm mỹ là suy luận | Đổi nền mô hình sang VRoid rồi sửa; một cuối tuần cho bản đầu, các buổi tối tới hết tháng 1 cho bản hoàn chỉnh |
| 3 | Chuyển động là công thức: 28 clip "sạch giấy phép" gần như sóng sin thuần, đầu không theo ánh nhìn, trang cốc chỉ nối nhép môi, ngắt lời, "đang nghĩ" và biểu cảm | Người nghiên cứu tự đo 28 tệp bằng Python; `CupApp.vue:106–108`, `:531`, `:784`, `:822` | Đã đo trên tệp (một phần), đã kiểm trong mã | Nối hành vi theo trạng thái, đầu mang ánh nhìn, tự quay clip |
| 4 | Ánh sáng ám tím và "trông nhựa" (chính chủ dự án nhận xét) | Bộ đèn cũ lệch màu trung bình 12,2/255, lệch xanh trừ đỏ +15,9; bản sửa đã có trên nhánh, chưa gộp | Đã đo trên PC, chưa chạy trên Pi | Gộp nhánh ánh sáng mới |
| 5 | Chưa ai nhìn hình trên đúng màn, sau đúng lớp phim, và chưa có ảnh chuẩn để so | Màn DFR1262 chưa từng sáng trong dự án | Chưa đo trên máy thật | "Lần nhìn đầu tiên" và bộ ảnh chuẩn |

Thứ tự này quan trọng vì nó ngược với nơi công sức đã chảy. Nhánh nhân vật Bellatrix 0.2.0 đã dành nhiều công cho lỗ kim, răng cưa của normal map và ngón tay, là những thứ theo chính tài liệu 15 "chỉ thấy khi phóng to khoảng 3 lần", trong khi ở khoảng cách một cánh tay người ta chỉ thấy dáng, màu trên nền đen, mắt có sống không, chớp mắt có mượt không và tóc có đung đưa không. Ba mục tiếp theo đi vào từng phần; sau đó là phần gộp: thế nào là đẹp trên phần cứng này, nên đi đường nào, và làm theo thứ tự nào.

## Giao diện cốc và màn hình: nhân vật chiếm 36 % màn, và chưa ai nhìn hình thật qua phim khói

Vấn đề nặng nhất của phần hiển thị là **khung hình**, không phải chất lượng dựng hình. Máy quay ảo đặt ở (0; 1,05; 5,8) với góc nhìn 30 độ (`liva-ui/src/workers/avatarWorker.ts:252`, `:1279–1280`), còn trang cốc truyền tỉ lệ 0,72 và vị trí chân ở 96 % chiều cao màn (`liva-ui/src/cup/CupApp.vue:1019–1020`). Tính từ các số đó với một nhân vật cao 1,55 m, Lyra chỉ cao khoảng 36 % màn hình, tức chừng 55 mm trên tấm màn cao 154,56 mm; khuôn mặt rộng khoảng 5 mm và con mắt khoảng 1,1 mm, bằng 7 phút cung khi nhìn từ 50 cm. Ghi chú hiển thị nói gọn: không shader nào cứu được một khuôn mặt 5 mm. Đây là số tự tính từ mã, chưa đo bằng thước trên màn thật, nhưng sai số không thể đổi kết luận. Vấn đề này chặn mọi nỗ lực khác về vẻ đẹp, vì biểu cảm, ánh nhìn và nhép môi đều diễn ra trong vùng 5 mm đó. Lối ra rất rẻ, chỉ là đổi hai con số rồi đo lại hiệu năng, nhưng nó kéo theo ba hệ quả phải xử lý cùng lúc, nêu ở bảng dưới.

| Khung hình | Tỉ lệ cần đặt | Mặt rộng | Mắt (góc nhìn ở 50 cm) | Hệ quả |
|---|---|---|---|---|
| Hiện tại | 0,72 | 5,0 mm | 1,1 mm (7 phút cung) | Không đọc được biểu cảm |
| Toàn thân, cao 85 % màn | khoảng 1,7 | 11,9 mm | 17 phút cung | Hợp lúc rảnh, thấy cả dáng |
| Nửa người, từ đùi trở lên | khoảng 2,6 | 18,4 mm | 3,9 mm (27 phút cung) | Hợp lúc trò chuyện; mắt nằm ở khoảng 75 % chiều cao màn |
| Bán thân | khoảng 3,5 | lớn hơn nữa | | Vai chạm hai mép màn, lộ hình chữ nhật |

Bảng trên là tự tính với giả định nhân vật cao 1,55 m. Ba hệ quả của khung nửa người đều chưa đo. Một là số điểm ảnh phải tô tăng khoảng 7 lần, vì các phép đo hiệu năng hiện có được lấy khi nhân vật chỉ phủ chừng 5 % màn; mọi kết luận về độ phân giải và khử răng cưa phải đo lại ở khung hình mới. Hai là nguy cơ lưu ảnh trên AMOLED tăng: khung nửa người làm sáng khoảng 34 % điểm ảnh, trong khi hướng dẫn cho màn luôn bật của đồng hồ Wear OS khuyên không quá 15 % ([Android Developers](https://developer.android.com/training/wearables/always-on)), và mức dịch 3 điểm ảnh hiện có là không đủ. Ba là mép cắt ở đùi sẽ lộ ra tấm màn nếu không làm mờ dần về đen.

Vấn đề nặng thứ hai là **chưa ai thấy hình thật**. Màn DFR1262 chưa từng sáng trong dự án; mọi số đo trên Pi 5 lấy với màn HDMI thường, ngoài vỏ, không có phim. Trên `main`, hồ sơ dựng cho Pi giới hạn tỉ lệ dựng 0,75, trần 30 khung hình mỗi giây và tắt khử răng cưa (`liva-ui/src/cup/cupRenderProfile.ts:15`, `:24`, `:31`, `:64–67`, `:157`). Hai nhánh chưa gộp lại đo hai cấu hình khác: nhánh `origin/lead/k74-pi-cup-fixes` (09/12) chạy tỉ lệ 1,0 có MSAA trên màn HDMI 1080×1920 60 Hz, thời gian vẽ phía CPU khoảng 1 ms mỗi khung; nhánh `origin/lead/avatar-cup-motion` nâng trần lên 60 và đo trên màn HDMI 50 Hz, nhân vật nói ba phút: trung vị 46, phân vị 10 là 43, thấp nhất 40 khung hình mỗi giây, nhiệt độ 38,4–41,1 °C, quạt không quay, nhưng vẫn ở tỉ lệ 0,75 và không khử răng cưa. Như vậy có **ba cấu hình Pi mâu thuẫn nhau** và không cấu hình nào là cái sẽ chạy trên màn thật. Thêm một bẫy: "tỉ lệ 1,0" thật ra chỉ là 0,894 (966×2147 điểm ảnh) vì có giới hạn tổng số điểm ảnh bằng 1920×1080 ở `liva-ui/src/composables/useAvatarWorkerBridge.ts:361–380`, nhỏ hơn 1080×2400 của màn cốc (tự tính). Nguyên nhân gốc của cả nhóm này là hàng chưa về cộng với hàng chờ gộp; hệ quả là mọi quyết định thẩm mỹ đang được ra trên màn PC.

Nhóm thứ ba là **nhịp khung hình và cách đo**. Trần 30 trên màn 50 Hz không cho 30 mà cho 25 khung hình mỗi giây (đã đo trên nhánh `avatar-cup-motion`), còn trung vị 46 trên 50 nghĩa là khoảng 8 % số lần quét màn bị lỡ, tạo cảm giác giật nhẹ không đều. Bộ đo hiện tại lại mù với đúng thứ cần thấy: `frameTimeMs` chỉ đo thời gian CPU, còn phân vị 95 được tính trên các trung bình một giây (`liva-ui/src/cup/cupFpsMonitor.ts:98–99`, `:173–187`), nên một khung dài 60 ms chìm mất trong trung bình. Chi phí của lớp ghép hình (lệnh xoay màn 180 độ bằng `wlr-randr`, canvas có kênh alpha, đường ANGLE) và nhiệt trong ống kín đều chưa đo. Không có phép đo công khai nào về three.js với VRM trên Pi 5 để tham chiếu; trình điều khiển V3D của Mesa có những giới hạn riêng ([Mesa V3D](https://docs.mesa3d.org/drivers/v3d.html)) và WebGPU chưa chạy trên Linux/ARM ([Chrome 146](https://developer.chrome.com/blog/new-in-webgpu-146.md.txt)), nên dự án phải tự đo.

Nhóm thứ tư là **ánh sáng và chất liệu**. Bộ năm đèn trên `main` (`avatarWorker.ts:435–445`) làm màu lệch trung bình 12,2 trên thang 255 và ám tím (xanh trừ đỏ +15,9); chính chủ dự án nhận xét Lyra "trông nhựa". Nhánh `origin/claude/musing-burnell-b4717c` thay bằng một đèn hướng cộng đèn nền, không tone mapping, kéo sai lệch xuống 2,3 và +3,8; cùng phép thử cho thấy tone mapping kiểu AgX lệch 34,8 và Neutral 7,8. Bản sửa này "chưa chạy trên Pi 5" theo chính ghi chú của nhánh. Ngược chiều với nó, tài liệu 15 trên nhánh `origin/lead/tong-ket-3d-bellatrix` ghi chủ dự án đã chọn phương án "V4: PBR 2K" (tone mapping ACES 1,3, môi trường trắng 0,6, đèn chính 1,3) cho nhân vật Bellatrix, chọn trên màn PC, chưa đo trên Pi, và nhân vật đó chưa vào ứng dụng. Trên cốc, hình chỉ còn khoảng 150 nit sau phim và đứng trên nền đen tuyệt đối, là điều kiện gần như ngược với màn PC. Ngoài ra màu của trạng thái (nghe, nghĩ, nói) đang được định nghĩa ở ba nơi không chung nguồn: mã Rust điều khiển LED (`crates/liva-cup-bridge/src/wled.rs:690–730`), CSS của trang, và các biểu cảm `rimListen`, `rimThink`, `rimSpeak` trong mô hình.

Nhóm thứ năm là **quang học của chiếc ống**, phần cố hữu của thiết kế. Màn sáng tối đa 450 cd/m² ([DFRobot](https://www.dfrobot.com/product-3113.html)); qua phim 35 % và hai mặt acrylic, màu trắng chỉ còn khoảng 145–158 nit và màu da khoảng 75–95 nit (tự tính). Phim khói vẫn là lựa chọn đúng vì ánh sáng do màn phát ra chỉ đi qua phim một lần còn ánh sáng phòng lọt vào rồi dội ra phải đi qua hai lần, nguyên lý của kính lọc tăng tương phản ([WO2000036629A1](https://patents.google.com/patent/WO2000036629A1/en)); theo tính toán, tỉ lệ sáng giữa hình và một vật trắng trong ống tăng từ 4:1 lên 11:1 khi có phim. Nhưng mặt ngoài của ống phản xạ khoảng 4 % ánh sáng tới mà phim không giảm được ([ACRYLITE](https://www.acrylite.co/resources/knowledge-base/article/how-do-you-measure-the-reflectance-of-acrylic-sheet)): một cửa sổ sáng 5.000 nit cho vệt phản xạ khoảng 200 nit, sáng hơn cả màu trắng của hình. Vì thế trong phòng sáng, giới hạn là chỗ đặt cốc chứ không phải mã. Bất cứ thứ gì sáng màu trong ống (viền màn, dây, nhựa in) và ánh LED của giếng gương hắt lên đều phá ảo giác "nhân vật lơ lửng".

Nhóm thứ sáu là **những thứ quanh nhân vật**. Chữ trên trang cốc cao 11–14 điểm ảnh, nhỏ hơn khoảng bốn lần mức đọc được từ ghế ngồi; chuẩn công thái học đòi chữ cao tối thiểu 16 phút cung, tức khoảng 51 điểm ảnh trên màn này, và nên là 64–71 ([UXmatters](https://uxmatters.com/mt/archives/2009/01/text-treatment-and-the-user-interface.php)). Có một bẫy ở đây: bật cờ phóng đại hệ số 2 của Chromium để chữ to lên sẽ chia đôi độ phân giải của canvas. Trang còn mang các nút bấm dù màn không cảm ứng, chưa nhúng phông có đủ dấu tiếng Việt, và chưa có sân khấu tối thiểu nào để nhân vật "đứng" (bệ, bụi sáng, bóng). Hai mô-đun đã viết cho ảo giác chiều sâu là thị sai theo vị trí đầu người xem (`cupOffAxisParallax.ts`, 714 dòng, nhánh `origin/liva-mac/k101-cup-parallax`) và bộ lọc ánh nhìn (nhánh `origin/dell/k81-cup-gaze-filter`) đều chưa được nối; mô-đun thị sai còn dùng kích thước cả tấm mô-đun (74,46×162,56 mm) thay cho vùng hiển thị (69,552×154,56 mm), và bộ dò khuôn mặt chỉ cho khoảng 12 lần dò mỗi giây. Thị sai theo đầu người xem có cơ sở thật (trong thí nghiệm kinh điển, sai số nhận biết chiều sâu giảm từ 22 % xuống 3,2 %, [Ware và cộng sự, CHI 1993](https://scholars.unh.edu/ccom/178)), nhưng trên nền đen thiếu vật mốc thì lợi ích giảm, nên đây là hạng mục duy nhất của phần hiển thị có thể bỏ khỏi v1 mà không tiếc.

| Nhóm vấn đề | Mức độ | Chặn gì | Lối ra và công sức ước lượng |
|---|---|---|---|
| Nhân vật quá nhỏ; mép cắt; lưu ảnh khi phóng to | Nặng nhất về thẩm mỹ | Mọi cải thiện về mặt, mắt, môi | Khung nửa người khi nói, toàn thân 85 % khi rảnh, mờ đáy 10–15 %, lề hai bên 5–8 %; 1 ngày |
| Chưa nhìn hình thật; ba cấu hình Pi; bốn cải tiến ngoài `main` | Nặng | Mọi quyết định về chất liệu và độ phân giải | Gộp bốn nhánh, "lần nhìn đầu" và bộ ảnh chuẩn; 0,5–1 ngày, lặp lại khi màn AMOLED về |
| Nhịp khung, bộ đo mù, lớp ghép hình, nhiệt | Nặng | Nghiệm thu N43 và cảm giác mượt | Bộ đo từng khung, tỉ lệ khung lỡ, thời gian GPU, log vào repo: 1 ngày; chọn độ phân giải và khử răng cưa: 0,5–1 ngày; ba phép so A/B lớp ghép hình: 0,5–1 ngày |
| Ánh sáng tím; chất liệu chưa thiết kế cho nền đen; màu trạng thái ba nơi | Vừa đến Nặng | Cảm giác "nhựa", đèn và hình lệch tông | Lượt chất liệu 1–2 ngày; một bảng màu chung cho Rust và TypeScript 1 ngày; chọn mù PBR hay MToon qua phim 1–2 ngày |
| Quang học ống: độ sáng, phản xạ, vật sáng trong ống, LED hắt | Vừa, phần lớn cố hữu | Ảo giác lơ lửng | Sơn đen mờ bên trong, mặt nạ đen quanh vùng hiển thị, vách chắn LED, hướng dẫn chỗ đặt; 0,5–1 ngày khi có ống và màn |
| Chữ nhỏ, phông, nút thừa, không có sân khấu, lưu ảnh | Vừa | Đọc trạng thái mic, tuổi thọ màn | Lớp chữ từ 51 điểm ảnh 1 ngày; sân khấu tối thiểu và các chế độ rảnh, vắng, ngủ 1–2 ngày |
| Thị sai và lọc ánh nhìn chưa nối, hình học sai | Nhẹ cho v1 | Chỉ ảo giác chiều sâu | Sửa hình học, nối, có công tắc tắt; 2–4 ngày; bỏ được |

Tổng công cho phần hiển thị theo ghi chú là khoảng **12–18 ngày công**, kèm một phép thử ngâm hai giờ trong ống kín và một bảng kiểm 12 điểm (nêu ở phần nghiệm thu bên dưới). Ghi chú cũng xét và loại các đường đổi nền dựng hình trước cổng: Godot trên Pi 5 còn nhiều trục trặc theo người dùng báo ([diễn đàn Godot](https://forum.godotengine.org/t/running-godot-engine-with-rp5-on-raspberry-pi-os/140050)), phát video dựng sẵn vướng việc Chromium trên Pi 5 giải mã bằng phần mềm ([gist](https://gist.github.com/schickling/089f4faf412b5267508f758408f0645f)); giữ three.js và sửa trong khuôn khổ đó là lựa chọn đúng cho 78 ngày. Nếu chỉ có ba ngày cho phần này, bốn việc đáng làm nhất là gộp và nhìn lần đầu, phóng to nhân vật, thêm viền sáng, và sơn đen bên trong ống.

## Mô hình 3D: một lớp vỏ liền khối khiến mắt, mí và miệng không thể sống

Cần nói trước giới hạn của bằng chứng ở phần này: người nghiên cứu **không mở được tệp `.vrm` nào** vì `.gitignore` loại chúng khỏi repo (dòng 201–210), và chưa hề thấy ảnh dựng của nhân vật. Mọi con số về mô hình lấy từ hai tài liệu của dự án, tài liệu 13 (`docs/04-ke-hoach/13-de-xuat-avatar-trang-phuc-va-loi-hoat-anh.md`, nhánh `main`) và tài liệu 15 (`docs/04-ke-hoach/15-tong-ket-nhan-vat-3d-bellatrix.md`, nhánh `origin/lead/tong-ket-3d-bellatrix`). Các nhận xét về thẩm mỹ vì thế là suy luận từ cấu trúc tệp, không phải đánh giá bằng mắt.

Vấn đề gốc là **cách mô hình được sinh ra**. Cả 22 tệp VRM 1.0 hiện có (21 nhân vật cộng `Liva.vrm`, tức Lyra 0.3.1) đều đi qua một đường ống: dịch vụ Tripo sinh một khối GLB từ một bức ảnh, script giảm lưới rồi tự gắn xương. Kết quả là 116.000–124.000 tam giác chia thành ba mảnh: `Body` khoảng 100.000 tam giác trong đó tóc và quần áo dính liền vào thân, `FaceEyes` là các miếng mí mắt phủ lên, và `FaceMouth` là một tấm miệng 225 đỉnh với 10 hình biến dạng. Bộ xương có 20 xương người, không có ngón tay, mắt hay hàm. Một lớp vỏ như vậy trông ổn trong ảnh tĩnh nhưng không có các bộ phận rời để chuyển động, và chính nhà cung cấp cũng viết rằng mô hình sinh ra "vẫn cần một bộ xương người phù hợp, các biểu cảm" trước khi dùng làm avatar ([Tripo](https://www.tripo3d.ai/blog/vrm-model-generator)). Mọi vấn đề cụ thể bên dưới đều mọc từ gốc này, và điều khó là không thể vá từng cái: thêm xương mắt vào một khuôn mặt có tròng mắt vẽ trên da thì vẫn không có nhãn cầu để xoay.

| Vấn đề | Biểu hiện mà người xem thấy | Mức độ | Hết khi đổi nền mô hình? |
|---|---|---|---|
| Mắt không động: tròng mắt vẽ trên da, không có xương mắt, điểm đặt ánh nhìn sai | Mắt "chết", mọi mã ánh nhìn và bộ lọc K81 vô dụng | Nặng | Có |
| Mí mắt là miếng dán bật tắt, không có trạng thái khép hờ | Chớp mắt giật, không làm được buồn ngủ hay cười híp mắt | Nặng | Có |
| Miệng là tấm nhỏ tách rời | Nhép môi không kéo theo má và cằm | Vừa đến Nặng | Có |
| Lông mày nằm dưới tóc mái, `sad` gần giống `angry` | Các biểu cảm trông như nhau | Vừa | Có |
| Tóc dính vào thân; 779 đỉnh ở cằm và cổ bị gán vào xương tóc | Tóc cứng, cằm xê dịch tới 9,8 mm khi tóc đung đưa | Vừa | Có |
| Quần áo dính liền; trọng số da và tư thế nghỉ không nhất quán | Vai và khuỷu gãy khi giơ tay | Vừa | Có |
| Bàn tay: bản Bellatrix 0.2.0 thêm 30 xương ngón nhưng ngón đâm vào nhau tới 4,8 mm | Tay như găng | Vừa | Có |
| Một ảnh chất liệu chung có sẵn bóng đổ của đèn lúc sinh | Bóng "bẩn", không khớp đèn trong cảnh | Vừa | Không, phải vẽ lại |
| Chất liệu PBR "như thật" trên dáng hoạt hình, chọn trên màn PC | Tối và phẳng sau phim khói | Vừa | Không, là quyết định thiết kế |
| Tam giác đặt sai chỗ (mẫu VRoid chỉ 35.696 tam giác mà đủ bộ phận) | Nặng máy mà không đẹp hơn | Nhẹ | Có |
| Không có bước thiết kế nhân vật, không có bản vẽ mẫu | Lyra chưa có dáng nhận ra từ xa | Vừa (suy luận) | Không, là việc của chủ dự án |
| Quyền với kết quả của Tripo và tệp nguồn trong repo công khai | Rủi ro uy tín khi nói "mã nguồn mở" | Vừa | Có, nếu thay hẳn |
| Quy trình không lặp lại được | Mỗi nhân vật là một lần sửa tay | Vừa | Có |

Ghi chú về mô hình sửa hai điều mà nghiên cứu ngày 11/12 đã nói sai, và cả hai liên quan tới quyền sử dụng. Thứ nhất, con số **88,09 đô la Mỹ** trong tài liệu 15 là chi phí gọi API của các tác tử Claude dùng để dựng và sửa nhân vật (trong đó khoảng 24 đô la cho các kết quả bị bỏ), **không phải tiền mua credit của Tripo**. Câu hỏi cũ "credit API của Tripo có được tính là nội dung trả phí không" vì thế dựa trên một cách đọc nhầm. Câu hỏi đúng là: 22 mô hình đó được sinh khi tài khoản Tripo đang ở gói trả phí, bằng credit đã mua, hay ở gói miễn phí. Thứ hai, điều khoản của Tripo (cập nhật 13/11/2026) định nghĩa "Paid Content" rộng hơn cách hiểu trước: gồm cả nội dung sinh ra "through the purchase or use of paid entitlements", và ghi rõ "Free Outputs do not automatically become Paid Content when you later purchase a paid subscription or credits" ([Tripo Terms](https://www.tripo3d.ai/terms)). Trang trợ giúp của hãng lại viết gọn hơn rằng hãng giữ mọi quyền với đầu vào và đầu ra của người dùng miễn phí ([Tripo Help](https://www.tripo3d.ai/help/privacy-policy/how-to-use-tripo-models-commercially)); hai trang không khớp hẳn nhau, và khi lệch thì điều khoản chính thức là văn bản ràng buộc. Việc cần làm chỉ mất 30 phút: mở tài khoản xem gói và ngày sinh từng mô hình. Trong lúc đó, hai tệp nguồn Tripo dạng FBX vẫn nằm trong repo công khai dưới `liva-ui/public/models/`.

Vì sao phần này khó với riêng dự án: việc sửa mô hình đòi con mắt thẩm mỹ và quyết định của chính chủ dự án, là thứ tác tử lập trình không làm thay được. Thẻ K93 (thử VRoid) từng được giao cho một máy tác tử; ghi chú nhận định việc này phải do chủ dự án tự tay làm vì nó gồm chọn tỉ lệ đầu, bảng màu và dáng. Công sức theo ba giai đoạn của ghi chú cộng lại khoảng **15–25 ngày công** (người viết báo cáo tự cộng; hai mục của giai đoạn cuối chưa có số), trải từ cuối tuần này tới 31/01/2027. Ghi chú tính các con số này cho một người mới, làm buổi tối và cuối tuần, và chưa có lần làm thật nào để đối chiếu; quy ra ngày làm trọn thì có thể ít hơn.

## Hoạt ảnh: 28 clip "sạch giấy phép" là sóng sin, và trang cốc chỉ nối mỗi phần nhép môi

Phần hoạt ảnh có hai vấn đề nặng ngang nhau và chúng nhân với nhau. Vấn đề thứ nhất: **đôi mắt và cái đầu không tham gia cuộc trò chuyện**. Mọi mã ánh nhìn đều gọi `vrm.lookAt.applier.applyYawPitch` (`avatarWorker.ts:739–750`), mà mô hình hiện tại không có nhãn cầu để xoay; còn đầu thì không bao giờ quay theo ánh nhìn, chỉ rung khoảng 0,4 độ theo nhiễu simplex (`avatarWorker.ts:609–643`) ([đính chính A1](#02-đính-chính)). Vấn đề thứ hai: **trang cốc gần như không dùng hệ hoạt ảnh**. `CupApp.vue` chỉ nối nhép môi, tín hiệu ngắt lời, cờ "đang nghĩ" và biểu cảm (dòng 106–108, 531, 784, 822); không có cử chỉ, không có ánh nhìn, không có hành vi "đang nghe", và hướng tiếng nói mà XVF3800 cung cấp không được dùng. Người đứng trước cốc vì thế thấy một hình đứng yên có cái miệng mấp máy. Theo xếp hạng của người nghiên cứu (chưa thử với người xem), thứ làm nhân vật trông giả nhất là mắt và đầu chết, rồi tới miệng, rồi dáng đứng lặp, rồi thiếu phản ứng nghe và nghĩ, cuối cùng mới là chuyển tiếp giữa các động tác.

Vấn đề thứ ba là **nguồn chuyển động**. Người nghiên cứu tự phân tích cả 28 tệp VRMA "sạch giấy phép" bằng Python ngày 12/12: tỉ lệ năng lượng dồn vào hai tần số mạnh nhất là 0,74–1,00, biên độ tay trái và tay phải bằng nhau tới 0,1 độ (ví dụ clip `cheer` là 127,1 độ và 127,1 độ), và hông không dịch chuyển milimét nào trong mọi tệp ([đính chính A10](#02-đính-chính)). Nói cách khác, đó là các sóng sin đối xứng, không phải chuyển động người. Chủ dự án đã từng bác một lô clip sinh bằng công thức vì "think đứng yên, wave bẻ ngược tay, walk như con rối, idle như bị gió thổi" (tài liệu 15) dù các chỉ số tự động khi đó đều đạt. Dáng đứng yên cũng là tổng các sóng sin (`liva-ui/src/composables/useAvatarAnimation.ts:259–275`), hơi thở chỉ là 0,46 độ trên một xương ở 0,25 Hz và bị tắt khi có clip chạy ([đính chính A9](#02-đính-chính)). Sáu tệp Mixamo dạng FBX còn trên `main`; nhánh `origin/lead/bo-fbx-mixamo` gỡ chúng, và khi đó bản dựng sạch rơi về dáng công thức, tức trông tệ hơn. Nghiên cứu về dáng đứng yên cho thấy cái mắt người nhận ra là sự thiếu dịch trọng tâm và thiếu bất đối xứng; trong một thử nghiệm với 123 người, dáng đứng yên do người diễn và thu bằng bốn webcam không bị phân biệt với dáng thật (53,7 % so với 53,9 %) ([arXiv 2509.05023](https://arxiv.org/pdf/2509.05023)).

| Nhóm vấn đề | Bằng chứng | Mức độ | Lối ra và công sức |
|---|---|---|---|
| Mắt không động trên mô hình hiện tại; đầu không theo ánh nhìn | `avatarWorker.ts:739–750`, `:609–643` | Nặng | Cho đầu và cổ mang 60–70 % góc nhìn, thân 0–15 %, mắt phần còn lại; quay về phía người nói bằng hướng tiếng của XVF3800; 3–4 ngày |
| Trang cốc chỉ nối môi, ngắt lời, "nghĩ", biểu cảm | `CupApp.vue:106–108`, `:531`, `:784`, `:822` | Nặng | Hành vi nghe, nghĩ, bị ngắt theo thông điệp `STATE`; 2–3 ngày |
| Clip là sóng sin; dáng đứng yên là công thức; hơi thở tắt khi có clip | Phép đo 28 tệp; `useAvatarAnimation.ts:259–275` | Nặng | Tự quay 5 dáng đứng và 4 động tác vặt bằng video rồi làm sạch trong Blender: 5–7 ngày; lớp cộng thêm cho hơi thở luôn bật: 3–5 ngày |
| Clip không điều khiển cổ, đầu, ngón; bộ nạp VRMA bỏ dịch chuyển hông; gật và lắc lại xoay hông | `mixamoRetarget.ts:9–15`, `vrmaClipLoader.ts:79–114`, `useAvatarAnimation.ts:388–416` | Vừa | Nhận cổ, đầu và dịch chuyển hông từ clip; gật, lắc bằng cổ và đầu; 3–4 ngày |
| Miệng mặc định chạy theo 5 dải tần âm thanh thay vì âm vị; đường âm vị đang tắt | `liva-native-core/src/tts/viseme.rs:161–162`, `.env.example:177` | Vừa đến Nặng | Bật đường âm vị, làm mượt, buộc khép môi ở m, b, p; 2–3 ngày |
| Nhiều nơi cùng ghi biểu cảm; lỗi nhảy cường độ 0,58 → 0,35 → 0,58; `surprised` ngẫu nhiên | `avatarWorker.ts:820–869` | Vừa | Một bộ trộn biểu cảm duy nhất (chớp mắt trên môi, môi trên cảm xúc); 1–2 ngày |
| Chuyển tiếp thô: trộn Euler tuyến tính 0,28 giây, cử chỉ ghi đè | Đã kiểm trong mã | Vừa | Chồng lớp bằng quaternion; cử chỉ vào ra 0,15–0,25 giây |
| Vật lý tóc phụ thuộc tốc độ khung | Mỗi khung một bước; quán tính tính theo mỗi lần gọi ([three-vrm](https://raw.githubusercontent.com/pixiv/three-vrm/dev/packages/three-vrm-springbone/src/VRMSpringBoneJoint.ts)) | Vừa | Bước thời gian cố định có tích luỹ; 1–2 ngày |
| Chớp mắt và liếc mắt không gắn với hành vi; "nghĩ" và "bị ngắt" quá nghèo | `avatarMath.ts:32` | Vừa | Chớp mắt theo trạng thái và theo lần đổi hướng nhìn; 1 ngày |
| Không có cách chấm "tự nhiên" | | Vừa | Bộ lọc tự động, video cạnh nhau trên cốc thật, thử mù 5–10 người |

Các ngưỡng nghiệm thu mà ghi chú đề xuất dựa trên nghiên cứu công bố. Người ta chớp mắt 8–21 lần mỗi phút lúc nghỉ và 10,5–32,5 lần lúc trò chuyện, mí khép nhanh gấp đôi lúc mở ([Ruhland và cộng sự, 2015](https://scispace.com/pdf/a-review-of-eye-gaze-in-virtual-agents-social-robotics-and-2c9hut2mca.pdf)); người nói nhìn người nghe khoảng 41 % thời gian còn người nghe nhìn lại khoảng 75 % ([Eyes Alive, SIGGRAPH 2002](https://www.cis.upenn.edu/~badler/papers/EyesAlive.pdf)); đảo mắt đi chỗ khác là tín hiệu "đang nghĩ" ([Andrist và cộng sự, 2013](https://www.microsoft.com/en-us/research/?p=557586)). Với miệng, người xem bắt đầu nhận ra lệch khi tiếng đi trước hình quá 45 ms hoặc đi sau hình quá 125 ms theo khuyến nghị ITU-R BT.1359 ([Wikipedia](https://en.wikipedia.org/wiki/Audio-to-video_synchronization)), và các âm môi m, b, p bắt buộc phải khép ([JALI, SIGGRAPH 2016](https://dgp.toronto.edu/~elf/JALISIG16.pdf)). Chưa tìm thấy bảng khẩu hình tiếng Việt nào đã công bố, nên bảng của Lyra phải tự kiểm bằng mắt.

Điều làm phần này khó không phải là viết mã mà là **duyệt**: mỗi hạng mục chỉ đánh giá được bằng video trên cốc thật, và các chỉ số tự động đã từng cho qua một lô clip xấu. Ghi chú tự cộng toàn bộ kế hoạch bốn pha là **55–80 ngày công chỉ riêng hoạt ảnh** (cộng từng dòng thì được khoảng 47–69), tức một mình nó đã vượt quỹ thời gian tới cổng. Thứ tự cắt mà ghi chú đề nghị: giữ trọn pha 0 (môi theo âm vị, một bộ trộn biểu cảm, đầu mang ánh nhìn, hành vi theo trạng thái, vật lý bước cố định), rồi hơi thở cùng thư viện dáng đứng và bộ xếp lịch, rồi ánh nhìn theo hướng tiếng (camera để sau), rồi 4–6 cử chỉ thay vì 12, và bỏ hẳn mô hình sinh mặt từ âm thanh. Đi lại không thuộc cốc v1; nhân vật nên "đứng" hoặc "lơ lửng", chọn một.

## "Đẹp và chân thực" trên chiếc cốc này nghĩa là đáng tin trong một phong cách, không phải giống người thật

Chữ "chân thực" dễ kéo dự án về phía da thật, tóc thật, chất liệu vật lý. Bằng chứng nghiên cứu nói nên đi hướng ngược lại. Mori, người đặt tên "thung lũng kỳ lạ", khuyên người thiết kế nhắm vào đỉnh thứ nhất của đường cong thiện cảm, tức nhân vật cách điệu rõ ràng, thay vì cố vượt thung lũng ([IEEE Spectrum](https://spectrum.ieee.org/the-uncanny-valley)). Một nghiên cứu về mức cách điệu kết luận rằng chất liệu như thật đặt trên hình dáng hoạt hình là tổ hợp kém hấp dẫn nhất ([Zell và cộng sự, 2015](https://ls7-gv.cs.tu-dortmund.de/publications/2015-stylize.pdf)); nghiên cứu này dùng ảnh tĩnh của hai nhân vật nên chỉ là chỉ báo, nhưng nó trùng với đúng tình huống của Lyra: dáng anime từ Tripo cộng chất liệu PBR 2K. Ở phía thực hành, trò chơi Guilty Gear Xrd đạt vẻ "như vẽ tay" với nhân vật chỉ khoảng 40.000 tam giác nhờ sửa tay pháp tuyến khuôn mặt và đặt hướng đèn riêng cho từng nhân vật ([Motomura, GDC 2015](https://www.ggxrd.com/Motomura_Junya_GuiltyGearXrd.pdf)). Từ đó ghi chú mô hình định nghĩa "chân thực" bằng ba điều: nhất quán trong một phong cách, vật lý hợp lý (tóc và vải có quán tính, chân không trượt), và có dấu hiệu sống.

Phần cứng của cốc biến định nghĩa đó thành các điều kiện đo được. Hình chỉ sáng khoảng 150 nit sau phim, đứng trên nền đen tuyệt đối, trong một vùng rộng chưa tới 70 mm, người xem ở cách 40–60 cm, màn quét 50 lần mỗi giây và bộ xử lý đồ hoạ của Pi 5 yếu hơn điện thoại tầm trung. Các thiết bị thương mại cùng loại ra mắt đầu 2026 cho thấy hướng chung là màn sáng hơn nhiều, ví dụ một mẫu công bố 900 nit ([Notebookcheck](https://www.notebookcheck.com/Anime-Partner-auf-3D-Display-Character-Pod-bringt-AI-Assistent-in-die-reale-Welt.1085618.0.html)); Lyra không đua được về độ sáng nên phải thắng bằng thiết kế cho điều kiện tối. Bảng dưới là định nghĩa làm việc mà báo cáo đề nghị dùng; mỗi dòng đều kiểm được bằng mắt hoặc bằng thước trên cốc thật.

| "Đẹp và chân thực" gồm | Điều kiện cụ thể trên cốc | Thuộc phần nào |
|---|---|---|
| Thấy được khuôn mặt | Mặt rộng từ khoảng 18 mm khi trò chuyện; thấy đốm sáng trong mắt và hướng nhìn từ 60 cm | Khung hình |
| Dáng nhận ra từ xa | Tỉ lệ 5–5,5 đầu, chốt trước khi dựng; ba dấu nhận diện ở bóng dáng (kiểu tóc, phụ kiện, tà áo) | Thiết kế nhân vật |
| Màu hợp nền đen | Không có mảng lớn màu đen hay xanh đậm (sẽ tan vào nền); màu vùng tối tự chọn, sáng ít nhất 35–40 % và lệch sắc, không để máy tự làm tối; 3–4 màu chính và 1 màu nhấn | Vẽ chất liệu |
| Tách khỏi nền | Viền sáng quanh người, đổi màu theo trạng thái và cùng tông với bệ và LED | Chất liệu, bảng màu chung |
| Mặt sạch | Mặt gần như không có bóng đổ nhờ pháp tuyến lấy từ một khối trứng trơn; đốm sáng mắt là lớp riêng; không viền nét | Mô hình, chất liệu |
| Có dấu hiệu sống | Mắt liếc và chớp có chuyển tiếp; thở liên tục; tóc đung đưa; có phản ứng nhìn thấy được trong 300 ms khi đổi trạng thái; không có khung hình đứng im quá 2 giây | Mô hình, hoạt ảnh |
| Không lộ tấm màn | Không thấy hình chữ nhật ở 50 cm trong phòng 200 lux; mép dưới mờ dần; bên trong ống đen mờ | Quang học, sân khấu |
| Mượt và đều | Dưới 1 % số lần quét bị lỡ, không khung nào dài quá 60 ms trong ba phút nói | Dựng hình |

## Các đường đi: VRoid cộng Blender cho mô hình, MToon "nướng khối" cho chất liệu, tự quay cho chuyển động

Với mô hình, ghi chú so sáu đường. Đường được khuyến nghị là dựng trên **VRoid Studio rồi sửa trong Blender và vẽ lại chất liệu**: miễn phí, điều khoản của VRoid cho phép dùng và phân phối mô hình mình tạo ([VRoid](https://vroid.com/en/studio/guidelines)), và quan trọng nhất là mô hình xuất ra đã có sẵn mọi bộ phận mà lớp vỏ Tripo thiếu. Tệp mẫu `AvatarSample_B.vrm` của VRoid có 57 hình biến dạng, 14 biểu cảm chuẩn, 54 xương người gồm 30 xương ngón và 2 xương mắt, 22 chuỗi lò xo với 80 khớp, chỉ 35.696 tam giác. Cái giá là mô hình xuất thẳng từ VRoid trông giống mọi mô hình VRoid khác, nên phần "làm cho ra Lyra" nằm ở vẽ lại mắt, mặt, tóc, quần áo và một phụ kiện cứng tự làm.

| Đường | Chi phí | Điểm mạnh | Điểm yếu | Kết luận |
|---|---|---|---|---|
| 1. VRoid + Blender + vẽ lại chất liệu | 0 đồng; nghiên cứu trước ước 4–7 tuần buổi tối, kể cả phần chuyển động | Đủ xương mắt, ngón, biểu cảm, tóc rời; giấy phép sạch cho repo công khai | Dễ "trông như VRoid" nếu không vẽ lại | Đường chính |
| 2a. Mua mô hình trên Booth (ví dụ 5.000 yên, [Booth](https://booth.pm/en/items/7571437)) | Theo giá từng mô hình | Đẹp ngay | Giấy phép thường cấm đưa tệp vào repo công khai | Chỉ dùng riêng, không vào repo |
| 2b. Thuê người sửa hoặc dựng | Vài chục tới vài trăm đô la cho sửa VRoid; từ khoảng 1.500 đô la nếu dựng từ đầu ([Nerdbot](https://nerdbot.com/2026/11/10/how-much-does-a-vtuber-model-cost-in-2026-2d-3d-and-rigging-prices-compared/)) | Chất lượng nghề | Tốn tiền, phải viết đề bài kỹ | Phương án B, quyết ngày 26/12 |
| 3. Dựng từ đầu trong Blender | 150–300 giờ (ước lượng của người nghiên cứu, không có nguồn) | Hoàn toàn của mình | Không kịp cổng | Mục tiêu học sau cổng |
| 4. Sinh 3D bằng AI (Tripo và tương tự) | Rẻ, nhanh | Tốt cho đồ vật cứng và làm tham khảo | Vẫn là vỏ, mặt không gắn xương được; thử nghiệm độc lập với bản mới cũng cho kết quả tương tự ([Digital Production](https://digitalproduction.com/2026/09/29/tripo-p2-0-put-quad-mesh-generation-to-the-test/)) | Chỉ cho phụ kiện |
| 5. Đường "người thật" (MetaHuman và tương tự) | Nặng | Rất thật | Sai phong cách, quá nặng cho Pi | Loại |
| 6. Lai: AI vẽ bản thiết kế 2D và phụ kiện | Rẻ | Giải bước thiết kế nhân vật | Không tự ra mô hình | Hỗ trợ cho đường 1 |

Với chất liệu, hai ghi chú hiển thị và mô hình cùng nghiêng về **MToon có "nướng" khối**: giữ kiểu tô hoạt hình của VRM nhưng vẽ sẵn độ khối vào ảnh chất liệu, thêm matcap cho tóc và viền sáng tham số, thay vì chất liệu PBR với ảnh môi trường và tone mapping. Lý do là điều kiện của cốc (tối, nền đen, hình nhỏ) và kết quả về sự lệch phong cách nêu trên. Nhưng đây vẫn là lập luận, vì cả hai phương án đều chưa được dựng trên Pi và nhìn qua phim, và nó ngược với lựa chọn PBR 2K mà chủ dự án đã chốt cho Bellatrix trên màn PC. Cách chốt đúng là một phép thử mù: cùng một nhân vật, hai chất liệu, chụp qua phim trên cốc thật, cho 3–5 người chọn.

Với chuyển động, có bốn nguồn và chỉ một nguồn vừa tự nhiên vừa sạch quyền. Công thức sóng sin đã bị chính chủ dự án bác. Thư viện có sẵn giấy phép mở tồn tại, ví dụ Universal Animation Library của Quaternius theo CC0 ([Quaternius](https://quaternius.com/packs/universalanimationlibrary.html)) và Mesh2Motion ([GitHub](https://github.com/scottpetrovic/mesh2motion-app)), nhưng thiên về chạy nhảy của trò chơi, ít dáng đứng nói chuyện; còn tệp Mixamo thì không được phân phối lại dạng thô (theo nghiên cứu trước, lượt này không đọc lại điều khoản). Mô hình sinh cử chỉ từ lời nói cho chuyển động trông giống người nhưng khớp kém với nội dung ([GENEA 2022](https://arxiv.org/html/2303.08737v2)). Còn lại là **tự quay**: chủ dự án diễn 20–30 đoạn ngắn trước webcam hoặc điện thoại, chuyển video thành chuyển động, làm sạch và gắn vào bộ xương trong Blender rồi xuất VRMA; mất 1–2 ngày dựng quy trình rồi 0,5–1 giờ mỗi clip, và kết quả là tài sản của chính mình. Vì VRMA ghi chuyển động theo bộ xương người chuẩn của VRM ([vrm.dev](https://vrm.dev/en/vrma/)), clip quay cho bản Lyra đầu tiên vẫn dùng được cho bản cuối, nên không cần chờ mô hình xong mới quay (đây là suy luận của người viết báo cáo từ cách định dạng hoạt động, cần kiểm bằng một clip thử).

## Bốn chỗ ba ghi chú lệch nhau, và cách chốt

**Tốc độ khung hình đích.** Mã trên `main` đặt trần 30, thực tế cho 25 trên màn 50 Hz. Nhánh chuyển động đo được trung vị 46. Ghi chú mô hình giả định 25 khung hình mỗi giây khi chỉnh lò xo tóc và coi "từ 24 trở lên, ổn định" là đạt. Ghi chú hiển thị đòi 50 với dưới 1 % khung lỡ, nếu không thì khoá cứng 25. Ghi chú hoạt ảnh muốn con số này được chốt ngay đầu pha 0. Cách chốt: **mọi chuyển động và vật lý phải tính theo thời gian thật, không theo số khung**, nên việc đầu tiên là đưa vật lý tóc về bước thời gian cố định có tích luỹ; khi đó tóc và hơi thở trông như nhau ở 25 và 50. Đích là 50 khung hình mỗi giây khớp nhịp màn; sau khi phóng to nhân vật và bật khử răng cưa, nếu không giữ được dưới 1 % khung lỡ thì lùi độ phân giải dựng từ 1,0 thật xuống 0,894 rồi 0,75, và nếu vẫn không được thì khoá cứng 25, là ước số của 50 nên đều nhịp. Không để trôi nổi quanh 40–46 và không dùng trần 30. Người viết báo cáo gợi ý thêm: chọn bước vật lý chia hết cho chu kỳ 20 ms của màn (ví dụ 10 ms) thay cho 1/60 giây mà ghi chú hoạt ảnh nêu, để mỗi khung luôn có cùng số bước; đây là suy luận, cần thử.

**Khung hình nhân vật.** Ghi chú mô hình viết theo giả định của nghiên cứu ngày 11/12 rằng nhân vật toàn thân cao khoảng 1.600 điểm ảnh, đầu khoảng 246 điểm ảnh (chừng 16 mm). Ghi chú hiển thị đọc mã và thấy khung hình thật nhỏ hơn nhiều: khoảng 36 % chiều cao màn, mặt 5 mm. Số đọc từ mã là số đúng của hôm nay; giả định 1.600 điểm ảnh gần với phương án "toàn thân 85 %" chứ không phải hiện trạng. Chốt: **nửa người từ đùi trở lên khi trò chuyện** (tỉ lệ khoảng 2,6, mắt ở khoảng 75 % chiều cao màn, khớp với hệ số 0,74 mà mô-đun thị sai K101 đã giả định), **toàn thân 85 % khi rảnh**, không có đi lại. Hệ quả cho mô hình: tam giác và độ phân giải chất liệu dồn vào mặt, mắt, tóc và bàn tay; chân và giày là thứ ít được thấy nhất. Hệ quả cho hoạt ảnh: cử chỉ giữ trong bề rộng vai, tay nâng tới ngang ngực mới lọt khung và không che mặt; biểu cảm không cần cường điệu nhiều như khi mặt chỉ 5 mm. Hệ quả cho dựng hình: đo lại toàn bộ hiệu năng ở khung mới, và thêm chế độ rảnh, vắng, ngủ để giảm số điểm ảnh sáng.

**Mô hình mới phải có những gì cho lớp hoạt ảnh.** Hai ghi chú mô hình và hoạt ảnh liệt kê theo hai cách; gộp lại thành một "hợp đồng" dưới đây. Điều cần tránh là làm thừa: bộ 52 hình biến dạng kiểu ARKit không cần cho cốc.

| Thành phần của mô hình | Yêu cầu | Lớp hoạt ảnh dùng để làm gì |
|---|---|---|
| Xương `leftEye`, `rightEye`; ánh nhìn kiểu `bone` có bảng giới hạn góc | Bắt buộc | Liếc mắt, giật mắt nhỏ, nhìn người nói; không có thì đầu phải gánh toàn bộ ánh nhìn |
| `blink`, `blinkLeft`, `blinkRight` trên da thật, có trạng thái khép hờ sạch; mí trên hạ theo khi mắt nhìn xuống | Bắt buộc | Chớp có chuyển tiếp, buồn ngủ, cười híp mắt, chớp khi đổi hướng nhìn |
| Năm khẩu hình `aa ih ou ee oh`, miệng khép kín ở trạng thái nghỉ, có khoang miệng và răng | Bắt buộc | Nhép môi theo âm vị, khép môi ở m, b, p |
| `happy sad angry surprised relaxed` và `neutral`, trong đó `sad` và `angry` phải khác nhau rõ; lông mày vẽ đè lên tóc mái | Bắt buộc | Cảm xúc; ứng dụng giới hạn cảm xúc ở 0,45 khi đang nói (`liva-ui/src/utils/avatarEmotionLayer.ts`) |
| Luật ghi đè: `happy` và `relaxed` chặn chớp mắt; `surprised` trộn với miệng; không dùng `isBinary` | Bắt buộc | Để bộ trộn biểu cảm không cho ra mặt méo |
| Biểu cảm thêm: cười híp, buồn ngủ, ngượng, bĩu môi, "nghĩ" với một bên mày nhướng | Nên có | Hành vi nghe và nghĩ |
| `rimListen`, `rimThink`, `rimSpeak` gắn vào màu viền sáng của chất liệu | Bắt buộc | Viền sáng đổi theo trạng thái cùng LED |
| 30 xương ngón tay; cổ và đầu sạch trọng số | Bắt buộc | Cử chỉ tay; đầu mang 60–70 % góc nhìn |
| Tóc là các mảnh rời, 8–12 chuỗi lò xo, tâm tính theo đầu; váy 6–8 chuỗi | Bắt buộc | Vật lý bước cố định, tóc đung đưa khi quay đầu |
| Mày và khoé miệng tách trái phải; mí dưới nâng khi cười; xương hàm | Tuỳ chọn | Biểu cảm bất đối xứng, tinh hơn |

Ngân sách kỹ thuật cho Pi mà ghi chú mô hình đề xuất: 40.000–60.000 tam giác (trần 80.000), 6–8 chất liệu (trần 10, trong khi mẫu VRoid xuất ra 18), ảnh chất liệu mặt và mắt 1K, tóc 1K, thân 2K, không dùng normal map, khoảng 60 hình biến dạng, tệp 8–15 MB. Các con số này chưa được kiểm trên Pi với khung nửa người.

**Thứ tự giữa mô hình, dựng hình và hoạt ảnh.** Ghi chú hiển thị muốn gộp, nhìn và đo trước; ghi chú mô hình muốn có Lyra bản VRoid ngay cuối tuần này; ghi chú hoạt ảnh muốn làm trước các phần không phụ thuộc mô hình. Ba ý này không loại nhau nếu xếp theo phụ thuộc. Việc nhìn lần đầu và việc dựng bản VRoid đầu tiên làm song song trong cùng cuối tuần, vì bản VRoid là thứ duy nhất trả lời câu "mắt động thì có khác không". Lượt chất liệu đầy đủ **không nên làm trên mô hình Tripo**, vì công đó sẽ bỏ đi khi đổi mô hình; trên mô hình cũ chỉ cần gộp nhánh ánh sáng và thử viền sáng. Phép thử mù PBR hay MToon đặt vào ngày 26/12, trùng với điểm quyết định "bản VRoid đã ra Lyra chưa, hay thuê người". Các việc hoạt ảnh không cần mắt (môi theo âm vị, bộ trộn biểu cảm, hành vi theo trạng thái, vật lý bước cố định, đầu mang ánh nhìn) giao cho tác tử làm ngay từ tuần đầu; các việc cần mắt chờ bản VRoid, tức chỉ chờ vài ngày. Thị sai theo đầu người xem xếp cuối và bỏ được.

## Công thức 18 bước, xếp theo thứ tự phụ thuộc

Bảng dưới gộp công thức của ba ghi chú thành một chuỗi duy nhất. Cột "Ai làm" là đề xuất của người viết báo cáo: "Chủ" là việc cần mắt, tay hoặc quyết định của chủ dự án; "Tác tử" là việc mã mà tác tử viết được, chủ dự án chỉ duyệt bằng video trên cốc. Công sức lấy từ các ghi chú và đều là ước lượng.

| Bước | Việc | Ai làm | Công | Đạt khi |
|---|---|---|---|---|
| 1 | Gộp các nhánh hình ảnh vào `main` theo thứ tự `k74-pi-cup-fixes`, `avatar-cup-motion` (trần 60), `cup-borderless`, cùng nhánh ánh sáng mới; chạy trên Pi với màn HDMI dựng dọc; chụp bộ ảnh chuẩn đầu tiên | Chủ duyệt gộp | 0,5–1 ngày | `main` chạy đúng cấu hình đã đo; ảnh và một dòng cấu hình nằm trong repo |
| 2 | Lyra v0 bằng VRoid: xem gói Tripo (30 phút); chốt tỉ lệ đầu, bảng màu, ba dấu nhận diện (2–3 giờ); dựng bằng các mẫu có sẵn và xuất VRM 1.0 (3–4 giờ); soi tệp bằng script `kham_vrm.py`, nạp vào ứng dụng bằng `npm run cup:demo` rồi lên màn; thử một vòng nhập và xuất qua Blender (1 giờ) | Chủ | Khoảng 1 ngày | Tệp có xương mắt, ánh nhìn kiểu `bone`, 30 xương ngón, 5 khẩu hình, 3 kiểu chớp, 5 cảm xúc, dưới 60.000 tam giác; trên màn mắt nhìn theo, chớp có chuyển tiếp, không nháy hình trong 240 khung; đa số 3–5 người xem mù chọn v0 là "sống hơn"; qua Blender không mất gì |
| 3 | Bộ đo: khoảng cách từng khung, tỉ lệ khung lỡ (khung dài hơn 30 ms trên màn 50 Hz), thời gian GPU, dòng cấu hình, ghi kết quả vào repo | Tác tử | 1 ngày | Một lệnh cho ra một tệp báo cáo |
| 4 | Khung hình: nửa người khi nói, toàn thân 85 % khi rảnh, mờ đáy 10–15 %, lề 5–8 %, điểm nhìn mặc định của người xem cao hơn tâm màn 150–250 mm | Tác tử, chủ chốt số | 1 ngày | Mặt rộng từ 18 mm đo bằng thước trên màn; không thấy mép cắt |
| 5 | Độ phân giải, khử răng cưa và nhịp khung ở khung hình mới: bật MSAA kèm alphaToCoverage trước, rồi lên 1,0 thật; nếu không giữ được thì lùi 0,894, 0,75, cuối cùng khoá 25 | Tác tử đo, chủ chốt | 0,5–1 ngày | Dưới 1 % khung lỡ, không khung nào quá 60 ms trong 3 phút nói; không thấy răng cưa mép từ 40 cm |
| 6 | Hoạt ảnh pha 0 không cần mô hình mới: môi theo âm vị, làm mượt, khép môi ở m, b, p; một bộ trộn biểu cảm; hành vi nghe, nghĩ, bị ngắt; cử chỉ vào ra mượt; gật và lắc bằng cổ; vật lý bước cố định | Tác tử, chủ duyệt video | 7–11 ngày | Hình không muộn hơn tiếng quá 45 ms và không sớm quá 100 ms; 18 trên 20 từ có m, b, p thấy khép môi; có hành vi thấy được trong 300 ms khi đổi trạng thái; không khung đứng im quá 2 giây; miệng khép trong 80–120 ms khi bị ngắt |
| 7 | Đầu và cổ mang ánh nhìn; quay về phía người nói theo hướng tiếng của XVF3800 | Tác tử; phần hướng tiếng chờ bo mic | 3–4 ngày | Quay đúng phía trong 0,6 giây, lệch không quá 20 độ; không quay về phía loa của chính cốc |
| 8 | Lyra v0.5: bản vẽ nhân vật đầy đủ (1–2 ngày); vẽ lại mắt và mặt (2–4); tóc (2–4); quần áo (1–2); biểu cảm (1); lượt script Blender thứ nhất: xoá da khuất, gộp chất liệu, giản lược lò xo, luật ghi đè, biểu cảm riêng, ánh nhìn (1–2) | Chủ; tác tử viết script Blender | 8–15 ngày | Từ 4 trên 5 người xem mù thích v0.5 hơn; 6 biểu cảm được gọi đúng tên bởi 4 trên 5 người ở 60 cm; bóng dáng khác mô hình VRoid mặc định; không quá 10 chất liệu, 60.000 tam giác, 20 chuỗi lò xo; quyền sử dụng đã ghi lại |
| 9 | Lượt chất liệu trên v0.5: viền sáng theo trạng thái, màu vùng tối tự chọn, mặt gần như không bóng, đốm sáng mắt riêng, matcap cho tóc, tắt viền nét, nướng độ khối vào ảnh | Chủ và tác tử | 1–2 ngày | Da không ám tím hay cam; không thấy dải màu ở độ sáng 0,18 |
| 10 | Hai phép chọn mù qua phim trên Pi: MToon nướng khối so với PBR; v0.5 so với mô hình cũ | Chủ | 1–2 ngày | Có kết quả của 3–5 người và ảnh lưu trong repo; chốt chất liệu; chốt có thuê người hay không |
| 11 | Một bảng màu trạng thái dùng chung cho Rust và TypeScript; viền sáng, bệ và LED đổi cùng lúc; LED ở mức 10–30 trên 255 khi màn đang hiển thị | Tác tử | 1 ngày | Ba thứ cùng tông khi nhìn bằng mắt |
| 12 | Lớp chữ: nhúng phông tiếng Việt, chữ từ 51 điểm ảnh (nên 64), bỏ nút cảm ứng, phụ đề tuỳ chọn | Tác tử | 1 ngày | Câu thử đủ dấu đọc được từ 60 cm; nhận ra trạng thái tắt mic trong 1 giây |
| 13 | Bên trong ống: sơn đen mờ, mặt nạ đen quanh vùng hiển thị, vách chắn LED, phim nhuộm không tráng kim loại, hướng dẫn chỗ đặt | Chủ; cần ống và màn | 0,5–1 ngày | Không thấy hình chữ nhật ở 50 cm, 200 lux; vệt phản xạ không cắt ngang mặt |
| 14 | Sân khấu tối thiểu và chống lưu ảnh: bệ phát sáng, 20–60 hạt bụi sáng, nhân vật trôi chậm 16–24 điểm ảnh, các chế độ rảnh, vắng, ngủ | Tác tử | 1–2 ngày | Sau 30 phút rảnh không điểm ảnh sáng nào đứng yên quá 2 phút |
| 15 | Hoạt ảnh pha 1: lớp quaternion và lớp cộng thêm với hơi thở luôn bật (3–5 ngày); nhận cổ, đầu và dịch hông từ clip (2–3); quy trình tự quay, 5 dáng đứng và 4 động tác vặt (5–7); bộ xếp lịch dáng đứng (2); chớp mắt theo trạng thái (1) | Tác tử viết lớp; chủ tự quay và duyệt | 13–18 ngày | Mỗi clip qua bộ lọc tự động (năng lượng ở hai tần số mạnh nhất dưới một nửa, biên độ trái phải lệch từ 10 %, hông có dịch chuyển) và qua mắt chủ dự án trên cốc; chạy 30 phút không thấy lặp lộ liễu |
| 16 | Lyra 1.0-rc: pháp tuyến mặt, một phụ kiện cứng tự làm, kiểm bộ xương (2 ngày), chỉnh vật lý (1–2), tối ưu lượt hai (1), giấy phép và nơi lưu tệp nguồn (0,5); đóng băng ngày 31/01 | Chủ | Khoảng 7–10 ngày | Qua bảng kiểm chất lượng mô hình; tệp nguồn lưu bằng Git LFS hoặc repo tài sản riêng, có `assets/LICENSE-ASSETS.md` và `CREDITS.md` |
| 17 | Ba phép so A/B của lớp ghép hình; ngâm 2 giờ trong ống kín; chạy bảng kiểm 12 điểm | Chủ; cần màn AMOLED và vỏ | 1,5–2 ngày | Bảng kiểm 12 điểm đạt |
| 18 | Thị sai K101 với hình học đúng và bộ lọc ánh nhìn K81, có công tắc tắt | Tác tử | 2–4 ngày | Chỉ làm khi 17 bước trên đã xong; phân vị 10 của tốc độ khung không dưới 40 |

Hai ghi chú kỹ thuật làm nền cho bước 5: trên bộ xử lý đồ hoạ dựng theo ô như của Pi, MSAA rẻ hơn nhiều so với trên máy bàn ([Imagination](https://docs.imgtec.com/performance-guides/graphics-recommendations/html/topics/msaa-performance.html)), và alphaToCoverage của chất liệu MToon chỉ có tác dụng khi MSAA bật ([three-vrm](https://pixiv.github.io/three-vrm/docs/classes/three-vrm.MToonMaterial.html)). Một rủi ro cần kiểm trong 30 phút đầu của bước 2: tiện ích VRM cho Blender ghi hỗ trợ tới Blender 4.4, trong khi bản dài hạn hiện hành là 5.2.1.

## Nghiệm thu bằng mắt và bằng thước trên cốc thật, không bằng chỉ số tự động

Dự án đã có một bài học rõ: lô clip công thức và mô hình Bellatrix đều qua các chỉ số tự động rồi bị chính chủ dự án bác khi nhìn. Vì thế phần hình ảnh cần một chuẩn nhìn cố định. Cách chụp ảnh chuẩn mà ghi chú hiển thị đề xuất: điện thoại trên chân máy cách cốc 50 cm, cao hơn tâm màn 20 cm, tốc độ màn trập là bội số của 20 ms để không dính sọc quét, chụp ở ba mức sáng của phòng, và mỗi lần phải chọn giữa hai phương án thì cho 3–5 người chọn mà không biết cái nào là cái nào.

| # | Bảng kiểm 12 điểm cho hình trên cốc | Điều kiện |
|---|---|---|
| 1 | Nhân vật trông lơ lửng, không thấy hình chữ nhật của màn | Cách 50 cm, phòng khoảng 200 lux |
| 2 | Không thấy răng cưa ở mép | Cách 40 cm |
| 3 | Da không ám tím hay cam | So với ảnh chất liệu gốc |
| 4 | Thấy đốm sáng trong mắt và hướng nhìn | Cách 60 cm |
| 5 | Môi khớp tiếng | Trong các ngưỡng 45 ms và 100 ms |
| 6 | Dưới 1 % khung lỡ, không khung nào quá 60 ms | Ba phút nhân vật nói |
| 7 | Không thấy dải màu ở vùng tối | Độ sáng 0,18 |
| 8 | Câu thử có đủ dấu đọc được; nhận ra tắt mic trong 1 giây | Cách 60 cm |
| 9 | Viền sáng, bệ và LED cùng tông | Cả ba trạng thái nghe, nghĩ, nói |
| 10 | Vệt phản xạ không cắt ngang khuôn mặt | Ở chỗ đặt cốc đã chọn |
| 11 | Nhiệt: bộ xử lý dưới 75 °C, `throttled=0x0`, phân vị 10 của tốc độ khung giảm không quá 5 %, mặt sau màn dưới 45 °C | Hai giờ trong ống kín, phòng khoảng 30 °C |
| 12 | Không điểm ảnh sáng nào đứng yên quá 2 phút | Sau 30 phút rảnh |

Với hoạt ảnh, phép thử cuối là cho 5–10 người xem hai đoạn video cạnh nhau, bản cũ và bản mới, và đạt khi ít nhất 70 % chọn bản mới là tự nhiên hơn. Với mô hình, tiêu chí nằm ở cột "Đạt khi" của các bước 2, 8 và 16. Không tiêu chí nào trong các bảng này đã từng được chạy; chúng là đề xuất của các ghi chú, và một số ngưỡng (ví dụ tỉ lệ năng lượng dưới một nửa cho clip) là do người nghiên cứu đặt, chưa được kiểm trên clip thật do người diễn.

## Kế hoạch ba chặng: cuối tuần này, hết 26/12, hết 31/01/2027

Kế hoạch dưới đây chỉ gồm phần "nhìn" của Lyra và đã tính tới việc màn AMOLED, bo mic và vỏ chưa có. Trước khi màn về, mọi việc nhìn và đo làm trên màn HDMI dựng dọc với một mẫu phim khói đặt trước; kết quả khi đó chỉ là tạm, và bước 1 phải làm lại trên màn thật.

| Chặng | Làm gì | Sản phẩm | Điểm quyết định |
|---|---|---|---|
| Cuối tuần 12–13/12 | Bước 1 và 2; thử nhanh khung nửa người bằng cách đổi hai con số của bước 4; giao tác tử bắt đầu bước 3 và hai mục đầu của bước 6 | Tệp Lyra v0; bộ ảnh chuẩn đầu tiên; danh sách những gì mắt thấy sai | Mắt động có làm Lyra "sống hơn" không; tiện ích VRM có chạy với bản Blender đang dùng không |
| Tới 26/12 | Bước 3, 4, 5; trọn bước 6; phần đầu mang ánh nhìn của bước 7; bước 8 và 9; bước 12; cuối chặng làm bước 10 | Lyra v0.5; hồ sơ dựng cho Pi đã đo ở khung mới; hoạt ảnh pha 0 nằm trong `main`; kết quả hai phép chọn mù | Ngày 26/12: MToon hay PBR; tự làm tiếp hay thuê người (nếu thuê, nhận hàng trước 20/01); đích 50 hay khoá 25 khung hình mỗi giây |
| Tới 31/01/2027 | Bước 11, 13, 14; bước 15 ở mức đã thu hẹp (hơi thở luôn bật, 3–5 dáng đứng tự quay, bộ xếp lịch); bước 16; khi màn AMOLED và vỏ về thì làm lại bước 1 trên màn thật, chọn phim, rồi bước 17; khi bo mic về thì nối hướng tiếng của bước 7 | Lyra 1.0-rc đóng băng ngày 31/01; bảng kiểm 12 điểm đạt trên cốc thật | Có làm bước 18 hay không, chỉ khi còn dư thời gian |
| Tháng 2 | Chỉ sửa lỗi chặn; phép thử mù video cũ và mới; chạy 30 phút liên tục; dọn giấy phép hoạt ảnh | Bản trình diễn | Không nhận thêm việc mới về hình |

Cộng theo cột công sức, 18 bước là khoảng **51–78 ngày công**, quá nhiều cho một người nếu tự làm tất cả. Phần chỉ chủ dự án làm được (bước 2, 8, 10, 13, 16, việc tự quay ở bước 15 và việc duyệt video) vào khoảng 22–35 ngày; phần còn lại tác tử viết được. Các con số của bước 2, 8 và 16 do ghi chú mô hình tính cho một người mới làm buổi tối và cuối tuần. Đây là cách chia của người viết báo cáo, và nó chỉ đúng nếu hàng chờ gộp được giải, vì hôm nay chính các nhánh hình ảnh đang kẹt ở đó. Nếu phải cắt nữa, thứ tự cắt là: bước 18, rồi các cử chỉ, rồi phụ kiện tự làm của bước 16, rồi bước 14; không cắt bước 2, 4, 6 và 8 vì đó là bốn bước tạo ra phần lớn khác biệt mà người xem thấy.

## Lõi AI: một chatbot nhanh với năm phím tắt từ khoá, còn phần "tác tử" gần như đang tắt

Phần sinh chữ của Lyra chạy tốt: llama.cpp nằm ngay trong tiến trình, tái dùng được phần đầu của ngữ cảnh, huỷ được giữa chừng, đổi được sang mô hình nhìn ảnh. Nhưng thứ làm một trợ lý khác một chatbot, tức hiểu ý rồi tự gọi công cụ, thì mặc định tắt. Gọi công cụ bằng mô hình ngôn ngữ bị khoá bằng cờ `LIVA_TOOL_CALLING` mặc định là `false` (`liva-native-core/src/llm/tool_calling.rs:1040`), vì theo số của dự án, bật lên làm một lượt trò chuyện ấm trên GPU chậm từ 166,4 ms lên 1.300,0 ms và 3 trên 11 câu trò chuyện thường bị gọi nhầm công cụ tự chạy. Con số này nằm trong một báo cáo không có trong repo, và lộ trình ghi mức chậm thêm là "+1015,7 ms" bên cạnh một cặp số có hiệu là 1.133,6 ms, tức tự mâu thuẫn và không kiểm lại được. Kết quả này khớp với nghiên cứu bên ngoài: các mô hình nhỏ bịa lời gọi công cụ ở 16–52 % số tình huống không nên gọi ([When2Call](https://arxiv.org/html/2504.18851v1)), và Home Assistant cũng chọn cách cho luật chạy trước, mô hình chạy sau ([Home Assistant](https://www.home-assistant.io/blog/2025/09/11/ai-in-home-assistant)). Việc giữ tắt là hợp lý; vấn đề nằm ở thứ đang thay thế nó.

Vấn đề chặn cổng thực tế đầu tiên là **bộ định tuyến bằng từ khoá**. Hàm `route_intent` (`liva-native-core/src/agent/graph/intent.rs:345`) bắt từ khoá rồi tự chạy lệnh, và chưa từng được đo trên câu nói bình thường. Người nghiên cứu viết lại lô-gic đó bằng Python (không chạy chương trình Rust thật) và thấy: "làm sao để tăng vốn tiếng Anh nhanh nhất" bị hiểu là tăng âm lượng; "cho tôi một bài tập khác đi" thành chuyển bài nhạc; "nhiệt độ sôi của nước là bao nhiêu" thành hỏi thời tiết; "nên mua màn hình nào để lập trình" thành chụp màn hình; còn câu lệnh gõ không dấu "bat nhac len" thì bị bỏ lỡ. Nguyên nhân gốc là luật viết cho các câu lệnh mẫu mà không có tập câu "không phải lệnh" để thử ([đính chính A15](#02-đính-chính)). Nó khó vì tiếng Việt nhiều từ đa nghĩa và người dùng cốc sẽ nói đủ thứ quanh nó. Trên một chiếc cốc luôn nghe, mỗi lần hiểu nhầm là một hành động thật, nên đây là lỗi người dùng gặp ngay ngày đầu. Lối ra mất 2–4 ngày: một tập 300–500 câu thường và 100 câu lệnh, siết luật, so khớp không phân biệt dấu, và hỏi lại khi mơ hồ.

Vấn đề chặn cổng thứ hai: **Lyra không biết hôm nay là ngày nào, mấy giờ, người dùng tên gì, và không hẹn giờ được bằng giọng nói**, trong khi hàng N44 đòi cốc trả lời giờ, chỉnh âm lượng và hẹn giờ khi PC tắt. Bộ phân tích lệnh ngoại tuyến đã viết (`crates/liva-cup-bridge/src/offline_command.rs`, 1.538 dòng, nhánh `origin/liva-mac/k89-offline-cmd-parser`) tự ghi là chưa nối vào đâu. Công sửa 4–6 ngày. Vấn đề thứ ba là điều kiện để làm hai việc trên: hai nhánh sống lâu `origin/liva-next3` (PR #41) và `origin/liva-next4` (PR #55) lệch khỏi `main` ở 17 tệp của lõi AI và giữ tệp `engine.rs` dài 3.482 dòng ở trạng thái đóng băng ([đính chính A7](#02-đính-chính)); lộ trình nhắc tới #41 tới 21 lần và khoảng chín hàng đang chờ nó. Phải cắt chúng thành 4–6 PR nhỏ rồi gộp trước (4–7 ngày), nếu không mọi sửa đổi vào lõi sẽ tiếp tục xung đột.

Vấn đề thứ tư là **hai đường xử lý không đối xứng**. Giọng nói đi qua một đồ thị trạng thái (`agent/graph/pipeline.rs`), còn chữ đi qua một đoạn mã khác trong `lib.rs` (dòng 604–934). Đường chữ không có bộ nhớ ngắn hạn, bộ định tuyến hay công cụ (`liva-ui/src/composables/useWidgetTransport.ts:97–105`); đường giọng thì không có trần số từ hay thời gian cho câu trả lời (`llm/engine.rs:943`) và không được bộ đánh giá nào phủ. Cốc dùng đường giọng, nên cốc đang chạy trên đúng đường **chưa có điểm chất lượng nào**. Bộ đánh giá `scripts/eval-lyra.mjs` có 36 bài, chạy trên đường chữ: 87,0 % trên WIN1 (108 lượt) và 77,8 % trên máy Mac (28 trên 36). Người nghiên cứu tính khoảng tin cậy Wilson 95 % cho hai kết quả là 79,4–92,1 và 61,9–88,3, tức hai máy không khác nhau về mặt thống kê, và cách nói trung thực là "khoảng 78–87 % trên 36 bài tự thiết kế, đường chữ, sai số chừng cộng trừ 12 điểm". Nhánh `origin/liva-mac/k103-eval-mo-rong` nâng lên 102 bài nhưng chưa gộp và chưa có kết quả.

| Vấn đề còn lại, gom nhóm | Bằng chứng | Mức độ với cổng | Lối ra |
|---|---|---|---|
| Không có trần độ dài câu trả lời trên đường giọng | `llm/engine.rs:943` | Nên sửa trước cổng | 1 ngày |
| Chỉ có một phép đo độ trễ giọng (05/12, WIN1, 23 mẫu); chưa có số đầu-cuối trên CPU hay với Pi thật; thư mục `test_runs/` và `verdicts/` không có trong repo | Đã kiểm là thiếu | Nên đo trước cổng | 2–3 ngày khi có Pi và mic |
| README nói quá (hàng đợi ưu tiên chưa nằm trên đường chạy; mô hình "chuyên gia" 12B chỉ có trong cấu hình) ([đính chính A11](#02-đính-chính)); bản sửa nằm ở nhánh `origin/liva-mac/k97-readme-sua-sai` chưa gộp | Đã kiểm trong mã | Không chặn | Gộp nhánh |
| Khoảng 7.000 dòng mô-đun mồ côi ([đính chính A8](#02-đính-chính)); tham số lấy mẫu cố định (nhiệt độ 0,7, top_p 0,9) chưa từng chỉnh; ngữ cảnh 4.096; mẫu hội thoại viết tay | Đã kiểm trong mã | Không chặn | Sau cổng |
| Bản phát hành chỉ chạy CPU, nơi đọc 2.220 từ mã mất 51,1 giây; bản GPU cần khoảng 6,9 GiB bộ nhớ đồ hoạ trống, không có mức giữa | Đã đo trên một máy | Không chặn buổi trình diễn | Sau cổng |
| Chưa có thước đo tiếng Việt cho mô hình nhỏ ([SEA-HELM](https://arxiv.org/html/2502.14301v2)); ứng viên SEA-LION kẹt ở chấm mù và giấy phép | Suy luận | Không chặn | Quyết định của chủ dự án, sau cổng |

Tổng công tối thiểu của lõi AI cho cổng là **16–26 ngày công**, theo thứ tự: cắt và gộp chuỗi #41/#55, song song sửa bộ định tuyến, rồi ngày giờ và hẹn giờ, rồi trần độ dài, rồi đưa đường giọng vào bộ đánh giá (3–5 ngày), cuối cùng đo với Pi. Việc coi bộ định tuyến và việc thiếu số đo là "chặn cổng" là cách người nghiên cứu đọc định nghĩa "dùng được cả ngày", cần chủ dự án xác nhận. Về kỳ vọng độ trễ: mục tiêu 800 ms hay được nhắc là mục tiêu của hệ thống chạy trên đám mây ([Soniox](https://soniox.com/wiki/voice-agent-latency-budget)); người dùng cộng đồng với cùng loại card báo 1,5–3 giây mỗi lượt cho trợ lý giọng nói chạy tại nhà ([Home Assistant Community](https://community.home-assistant.io/t/my-journey-to-a-reliable-and-enjoyable-locally-hosted-voice-assistant/944860)), nên con số 1,7 giây của Lyra nằm trong vùng bình thường.

## Giọng nói: cốc chưa có từ đánh thức, ba bộ khử vọng chồng nhau, và 1,35 giây chờ nằm ở khâu đọc thành tiếng

Vấn đề đầu tiên là **cốc chưa tự nghe được**. Hôm nay cốc là thiết bị bấm để nói: `liva-cup-bridge` không thu âm (tệp `crates/liva-cup-bridge/Cargo.toml` không có thư viện suy luận `ort`), âm thanh chỉ đi khi trang ở chế độ nói, mà chế độ đó bật bằng một nút trên màn không cảm ứng hoặc phím cách trên một thiết bị không có bàn phím. Lộ trình (dòng 148) ghi thẻ K60 đã đưa từ đánh thức vào bridge; điều đó sai, mã nằm ở `liva-native-core/src/wake_model.rs` trên PC. Phía mô hình cũng chưa sẵn: mô hình mặc định là bản cá nhân hoá cho câu "hey liva" (`wake.rs:67`), không phát hành được; câu "Lyra ơi" chưa từng được huấn luyện; dữ liệu huấn luyện vướng giấy phép từng bản ghi và tài liệu trên `main` mô tả sai (bản sửa ở nhánh `origin/lead/sua-tai-lieu-wake-sach`, chưa gộp); làm lại với dữ liệu sạch cần 4–8 tuần lịch. Số liệu báo nhầm hiện có là 0 lần trong 10,16 giờ, cho cận trên 95 % khoảng 0,295 lần mỗi giờ, chưa ai chạy lại độc lập; còn ngưỡng "không quá 1 lần nhầm mỗi giờ" để được thăng hạng thì quá lỏng ([đính chính A4](#02-đính-chính)), vì một chiếc cốc bật 16 giờ mỗi ngày có thể tự kích 16 lần mà vẫn "đạt". Có hai lối ra. Lối hẹp: cốc truyền mic liên tục về PC và dùng bộ gác từ đánh thức có sẵn trong lõi, 3–5 ngày, cộng một nút cứng bấm để nói làm phương án chắc chắn. Lối đúng từng chữ của N40: một tiến trình thu âm riêng trên Pi, 2–4 tuần kỹ thuật cộng thời gian làm mô hình.

Vấn đề thứ hai là **khử vọng**, hàng N42 đòi 0 trên 20 lần cốc tự ngắt lời mình. Tài liệu nói bridge khai báo có khử vọng phần cứng, nhưng mã thật không khai (`crates/liva-cup-bridge/src/upstream.rs:540–545`), nên ba bộ khử vọng đang chồng lên nhau: chip XVF3800, Chromium (`echoCancellation: true` ở `liva-ui/src/cup/cupMicCapture.ts:168`) và AEC3 trong lõi. Các số đẹp về ngắt lời (0 trên 20 lần tự ngắt, trung vị 333 ms) là từ mô phỏng với vòng vọng giả 30 ms. Về vật lý, một loa 3 W nằm trong cùng ống với mảng mic là trường hợp mà hướng dẫn thiết kế âm học của hãng chip coi là khó ([XMOS](https://www.xmos.com/documentation/XM-014888-PC/html/modules/fwk_xvf/doc/user_guide/06_acoustic_design_guidelines.html)), và chưa hề được đo. Lối ra: chọn một chủ khử vọng (đề xuất là chip, tắt hai tầng kia), 1–2 ngày mã cộng 1 ngày đo; nếu phải tinh chỉnh chip thì thêm 1–2 tuần.

Vấn đề thứ ba là **nơi thời gian chờ thật sự nằm**. Trong phép đo duy nhất (trung vị 1.727 ms, phân vị 95 là 2.255 ms), nhận giọng xong ở 286 ms, từ đầu tiên của mô hình ở 380 ms, còn quãng từ từ đầu tiên tới khung âm thanh đầu tiên là **1.352 ms**, vì bộ đọc VieNeu chưa phát theo từng khung ([đính chính A5](#02-đính-chính)). Việc dò hết câu chỉ góp 192–448 ms. Phép đo này bắt đầu sau khoảng lặng chờ (`pipeline.rs:1176`) và dừng khi khung âm thanh đầu được xếp hàng (`pipeline.rs:720`), nên theo phép cộng của người nghiên cứu, người dùng thật nghe tiếng đầu tiên sau khoảng 2,0–2,3 giây; con số đó chưa được đo, và chưa có phép đo nào với Pi 5, XVF3800 và Wi-Fi. Lối ra rẻ là một câu đệm làm sẵn (2–3 ngày); lối ra gốc là chuyển VieNeu sang phát luồng (1–2 tuần).

| Vấn đề còn lại, gom nhóm | Bằng chứng | Mức độ | Lối ra |
|---|---|---|---|
| Lệnh khi PC tắt (N44): mới có bộ phân tích, chưa có nhận giọng trên Pi | Nhánh K89 chưa nối | Chặn nếu giữ nguyên chữ | Hẹp: 1 tuần; đủ: nhận giọng Vosk tiếng Việt chạy riêng, 3–6 tuần |
| Dò hết câu: mô hình Smart Turn yếu với tiếng Việt, đúng 79,68 % ở ngưỡng 0,5 và chỉ bắt được 33,5 % số câu đã xong ở ngưỡng 0,90 ([Smart Turn](https://github.com/pipecat-ai/smart-turn)); chưa có tập thử tiếng Việt | Số của tác giả mô hình | Vừa | Thu 150–300 đoạn của 5–10 người đồng ý, 1–2 tuần lịch; đòn bẩy cao nhất của nhóm này |
| Thu mic ở trang cốc dùng `ScriptProcessorNode` đã lỗi thời trên luồng chính ([MDN](https://developer.mozilla.org/en/docs/Web/API/ScriptProcessorNode)), lấy mẫu lại không lọc | `cupMicCapture.ts:204` | Vừa | 2–4 ngày |
| Bộ tách câu cắt ở mọi dấu chấm, làm hỏng "2.500.000 đồng", "3.5", "TP." | `liva-native-core/src/tts/mod.rs:84` | Vừa, nghe thấy ngay | 0,5–1 ngày |
| Nhận giọng: sai khoảng 11–12 % số từ, nhưng chỉ đo trên giọng đọc; mô hình 2,48 GB, bộ cài không tải; nguội sau 5 phút nghỉ thì lượt đầu mất 7–10 giây ([đính chính A6](#02-đính-chính)) | Đã đo một phần | Vừa | 1–2 ngày cho lượt nguội |
| Giọng Piper mặc định chưa ai nghe và chấm; không điều khiển được cảm xúc giọng | Suy luận | Nhẹ | Sau cổng |
| Tải CPU của từ đánh thức trên Pi thật chưa đo (4,89 % là đo trong container) | Chưa đo trên máy thật | Vừa | Đo khi có mic |

Cộng lại, phần giọng nói cần **khoảng 2–3 tuần nếu thu hẹp, và 2–3 tháng nếu giữ đúng chữ của lộ trình**. Có một điểm cần chủ dự án để ý trong phương án hẹp của N44: ghi chú giọng nói gợi ý cho xem giờ, chỉnh âm lượng và hẹn giờ "bằng thao tác trên màn" khi PC tắt, nhưng màn của cốc không cảm ứng, nên phương án này chỉ còn nghĩa nếu đi qua nút cứng hoặc bị lùi hẳn. Ba điều chưa ai quyết đang giữ chân cả phần này: ai giữ micro trên Pi (trang Chromium hay một tiến trình riêng), ai chịu trách nhiệm khử vọng, và v1 có bắt buộc từ đánh thức và lệnh giọng nói chạy ngay trên Pi hay không. Nhãn "chờ Pi" cũng đang che nhiều việc làm được ngay trên PC: khai báo khử vọng, thay cách thu mic, sửa bộ tách câu, sửa cấu hình huấn luyện từ đánh thức, rút ngắn lượt nguội, và thu tập thử dò hết câu.

## Bộ nhớ, an ninh và điều khiển máy tính: ở cốc, mọi giọng nói đều là "chủ"

Vấn đề nặng nhất của phần này xuất hiện đúng lúc Lyra rời bàn làm việc để ra phòng khách: **cốc coi mọi người nói là chủ**. Đường giọng gán vai chủ cho bất kỳ tiếng nói nào (`liva-native-core/src/webrtc/pipeline.rs:1391`, `agent/graph/memory_scope.rs:393`), nên lời của khách, của người nhà hay của tivi đều được ghi vào bộ nhớ của chủ và đều ra lệnh được. Đây vừa là lỗ hổng an ninh, vì kênh chèn lệnh dễ nhất vào một trợ lý luôn nghe chính là không khí, vừa là vấn đề riêng tư của người thứ ba. Luật Bảo vệ dữ liệu cá nhân 91/2025/QH15 có hiệu lực từ 01/01/2026 áp dụng cho cả cá nhân, và trong các phần đã đọc không thấy ngoại lệ cho việc dùng trong gia đình ([Luật 91/2025](https://thuvienphapluat.vn/van-ban/Bo-may-hanh-chinh/Luat-Bao-ve-du-lieu-ca-nhan-2025-so-91-2025-QH15-625628.aspx)); Nghị định 356/2025 không cho phép đồng ý mặc định và xếp sinh trắc học, sức khoẻ, đời tư vào loại nhạy cảm, tuy không gọi tên "giọng nói" ([Nghị định 356/2025](https://vbpl.moj.gov.vn/TW/Lists/vbpq/Attachments/187276/ND.356.2025.doc)). Nhận diện người nói sẽ giải gốc vấn đề nhưng mất 3–6 tuần và tự nó là xử lý sinh trắc. Lối ra thực tế là **chế độ khách mặc định**: cốc không ghi nhớ gì từ giọng nói trừ khi chủ bật, kèm một trang đồng ý cho người trong nhà; 3–5 ngày cộng 2–3 ngày giấy tờ.

Vấn đề thứ hai là **bộ ghi nhớ bằng biểu thức chính quy bắt nhầm cả hai chiều** (`cognitive/deterministic_writer.rs:31–39`, `:446`, `:1654`). Người nghiên cứu thử lô-gic bằng thư viện `re` của Python, không phải mã Rust: câu "Em nhớ anh quá" làm hệ thống ghi nhớ "anh quá"; "Tôi bỏ thuốc lá được ba tháng" bị hiểu là lệnh quên; "Tôi quên mất mật khẩu wifi nhà ở Hà Nội" làm mất hiệu lực một điều đã nhớ có chữ "Hà Nội"; câu không dấu thì bị bỏ qua. Sửa mất 2–4 ngày và nên làm trước mọi thứ khác về bộ nhớ, vì mỗi ngày dùng là một ngày bộ nhớ bị bẩn thêm. Vấn đề thứ ba: **"quên" và "xoá" chưa phải là xoá thật**. Lệnh quên không xoá hẳn dữ liệu (`commands/memory.rs:791`), hàm `reset_memory` chưa được viết (`commands/memory.rs:1069–1084`) trong khi giao diện đã có nút "xoá toàn bộ bộ nhớ", và dữ liệu nhớ trải trên 17 bảng ([đính chính A3](#02-đính-chính)). Sửa mất 2–3 ngày cho lệnh quên và 3–5 ngày cho xoá toàn bộ. Có một nghịch lý đi kèm: các điều đã nhớ về người dùng hiện **không bao giờ được đưa vào lời nhắc** của mô hình (`llm/prompt/chat_prompt.rs:143–156`, `lib.rs:667`) ([đính chính A2](#02-đính-chính)), nên Lyra chịu rủi ro của việc ghi nhớ mà chưa hưởng lợi ích của nó; nối vào mất 2–4 ngày nhưng chỉ nên làm sau khi đã sửa bộ ghi và có chế độ khách.

Vấn đề thứ tư là **quyền hành động**. Mức "hỏi trước khi làm" tồn tại trên giấy nhưng không có đường nào để người dùng đồng ý hay từ chối (`tool_calling.rs:1323`, `agent/graph/pipeline.rs:98–127`), điều mà hướng dẫn an ninh cho giao thức MCP khuyến nghị phải có ([OWASP](https://cheatsheetseries.owasp.org/cheatsheets/MCP_Security_Cheat_Sheet)). Tiến trình MCP con thừa hưởng toàn bộ biến môi trường của Lyra (`mcp/client.rs:198–206`), các gói được gọi bằng `npx -y` không ghim phiên bản, mô tả công cụ đi nguyên văn vào lời nhắc, và hàm làm sạch nội dung lạ chỉ chặn 14 chuỗi cố định. Màn hình đồng ý hiện có chỉ nói về quan sát màn hình (`consent.rs`), không nói gì về micro, bộ nhớ giọng nói hay người thứ ba. Xây đường phê duyệt đầy đủ mất 2–2,5 tuần; cách rẻ bằng 0 ngày là **giới hạn cốc v1 chỉ được dùng nhóm công cụ tự chạy an toàn và hẹn giờ**, không có công cụ ghi, không MCP ngoài, không điều khiển máy tính.

| Vấn đề còn lại, gom nhóm | Bằng chứng | Mức độ | Lối ra |
|---|---|---|---|
| Công tắc cắt mic là phần mềm, bí mật của cốc nằm trong tệp, N41 chưa thử trên phần cứng | Đã kiểm trong mã | Chặn cổng (N41) | 2–4 ngày khi có linh kiện |
| Lưu mọi lượt, kể cả câu trả lời của trợ lý; trí nhớ được củng cố mỗi lần truy xuất, mở đường cho đầu độc bộ nhớ ([MINJA](https://arxiv.org/html/2503.03704v5)) | Đã kiểm trong mã | Vừa | 3–5 ngày |
| Đổi mô hình nhúng là mất âm thầm ký ức cũ; ngưỡng truy xuất 0,832 chỉnh trên 100 lượt, trong khi thẻ mô hình nói chỉ thứ tự tương đối mới có nghĩa ([thẻ mô hình E5](https://huggingface.co/maiyad/multilingual-e5-small)) | Đã kiểm trong mã | Vừa | 3–5 ngày |
| Điều khiển máy tính (`crates/liva-cua`): phanh rất kỹ (bộ điều tốc, danh sách cho phép, công tắc dừng, 374 bài kiểm thử) ([đính chính A12](#02-đính-chính)) nhưng "mắt" dùng `EnumChildWindows`, mù với ứng dụng hiện đại; không có số hoàn thành nhiệm vụ | Đã kiểm trong mã; nhận định "gần như không làm được gì trên Windows 11" là suy luận, cần 30 phút thử tay | Không thuộc cổng | 2–3 tuần để chuyển sang UIA, sau cổng; giữ ngoài đường giọng của cốc |
| Tài liệu lệch: phiên bản lược đồ (tài liệu ghi 15 hoặc 18, mã là 19); chú thích "bán rã 30 ngày" sai, thực tế khoảng 21 ngày và còn 0,37 ở ngày 30; SECURITY.md chưa nói tới cốc | Đã kiểm | Nhẹ | Vài giờ |

Tổng công để phần này đủ an toàn cho cổng là **khoảng 3–4 tuần**. Đường rẻ nhất mà vẫn an toàn là thu hẹp cốc v1 thành: trò chuyện, hẹn giờ, nhà thông minh và biểu cảm của cốc; bộ nhớ ở chế độ khách theo mặc định; không có hành động điều khiển máy tính, không MCP ngoài, không công cụ ghi. Cốc hôm nay vi phạm "quy tắc hai trong ba" của an ninh tác tử, tức không nên cùng lúc vừa nhận đầu vào không tin cậy, vừa chạm dữ liệu riêng tư, vừa hành động được ra ngoài ([Meta](https://ai.meta.com/blog/practical-ai-agent-security/)); phương án thu hẹp bỏ đi vế thứ ba.

## Phần cứng cốc và phần mềm trên Pi: chuỗi nguồn mới có trên bản vẽ, quạt hút chưa có trong bản vẽ, và trên cốc thật chưa có cách bắt đầu nói

So với nghiên cứu ngày 11/12 có ba điều mới. Bản vẽ Rev 6.2.1 (tệp `LyraCup_Rev6_2_1_A3_FullDrawings.pdf`, ba tờ A3, ngày 10/12/2026, không nằm trong repo) đã được đọc. Pi 5 đã được đo thật ngày 09/12 nhưng kết quả nằm trên hai nhánh chưa gộp. Và báo cáo nhiệt ngày 12/12 kết luận cần quạt hút trong khi bản vẽ không có quạt. Ghi chú phần cứng xếp năm vấn đề vào mức chặn cổng.

Thứ nhất, **chuỗi nguồn chỉ tồn tại trên giấy**. Bản vẽ đi từ sạc PD qua bo kích ZY12PDN, cầu chì tự phục hồi, mạch hạ áp chỉnh về 5,1 V rồi chia cho năm tải; tài liệu trong repo lại mô tả bộ nguồn 27 W chính hãng. Chuỗi mới có ba điểm nguy hiểm với một người hàn lần đầu: nút trên bo kích có thể chuyển điện áp lên 20 V; bus 5 V không có bảo vệ quá áp, nên một lần chỉnh sai biến trở có thể làm hỏng cùng lúc Pi, màn 199 đô la và bo mic, là ba món không có cái dự phòng; và sạc 30 W chỉ dư khoảng 7 % (24,0 W chia hiệu suất 86 % là 27,9 W, theo tính của người nghiên cứu). Không tài liệu nào của dự án có quy trình kiểm điện trước khi cấp nguồn. Lối ra là cấp điện theo tám tầng, mỗi tầng chỉ đi tiếp khi đo đạt: bo kích một mình, thêm mạch hạ áp không tải và khoá biến trở, tải giả 30 phút, tải rẻ trước (LED), Pi một mình, thêm mic và loa, màn sau cùng, rồi cả hệ chạy hở hai giờ; tổng khoảng ba buổi cộng thời gian ngâm, kèm diode TVS và cầu chì ở phía 5 V. Phương án lùi luôn sẵn: giữ bộ nguồn 27 W chính hãng cho v1, tổng dòng tính được là 4,70 A trên mức 5 A.

Thứ hai, **nhiệt trong ống kín chưa ai đo và ba con số hiện có cách nhau rất xa**: 38–41 °C đo hở trong ba phút; 60–65 °C tới 74 °C là kỳ vọng ghi trong bảng kiểm; và 86–93 °C là kết quả mô hình tính khi không có quạt ở phòng 35 °C. Quạt hút 40 mm chưa có trong bản vẽ, danh mục linh kiện hay ngân sách dòng điện, trong khi mạch hạ áp tự toả khoảng 4 W ngay trong đế. Việc phóng to nhân vật ở phần hiển thị sẽ tăng tải đồ hoạ, nên hai phần này phải đo cùng nhau. Lối ra: tuần này làm một hộp giấy kín cỡ ống để đo có và không có quạt (một buổi), và phải chốt quạt vào bản vẽ Rev 6.3 trước khi in đế.

Thứ ba, **trên cốc thật không có cách nào bắt đầu nói**, như đã nêu ở phần giọng nói. Lối ra rẻ nhất nằm ở phần cứng: cho nút cứng PBS-11B hai chức năng, bấm ngắn là bật tắt nói, giữ lâu là tắt mic, và bridge chuyển sự kiện xuống trang; nửa buổi tới một buổi, thử được ngay với một nút bất kỳ. Có nút này thì cốc qua được cổng kể cả khi từ đánh thức trễ. Thứ tư là màn chưa từng sáng và chiều lắp chưa rõ trong khi script kiosk viết cứng xoay 180 độ (`deploy/cup/kiosk-autostart.sh`). Thứ năm là khử vọng, đã nêu.

Ngay sau năm vấn đề đó là một nhóm sẽ chặn trong thực tế nếu không sửa, và tất cả sửa được hôm nay chỉ với chiếc Pi. Kiosk không tự hồi: Chromium chết thì cốc trơ ra màn hình nền cho tới khi khởi động lại, và nếu router lên chậm hơn 30 giây thì kiosk thoát luôn ([đính chính A14](#02-đính-chính)); sửa bằng một dịch vụ systemd tự khởi động lại, nửa buổi cộng một giờ thử 20 lần cấp điện. Hộp thoại xin quyền micro và camera không ai bấm được trên màn không cảm ứng; cấp sẵn quyền bằng chính sách của Chromium, 1–2 giờ. Ghép đôi đòi gõ địa chỉ IP của PC và nhập mã qua SSH, và PC khởi động lại theo cách thường thì máy chủ cốc không bật vì biến môi trường mất; đặt địa chỉ cố định trên router (10 phút) và lưu công tắc vào cấu hình ứng dụng (nửa buổi tới một buổi). Cách duy nhất để tắt cốc là rút điện khi thẻ nhớ đang ghi; cần hệ tệp phủ chỉ đọc và một phân vùng ghi riêng cho trạng thái ghép đôi (một buổi). Và khi vỏ đóng lại thì thẻ nhớ, cổng USB, biến trở của mạch hạ áp và nút làm mới của màn đều nằm bên trong; mỗi lần tháo là một lần rủi ro cho cáp dẹt của màn, nên cần một cửa dịch vụ ở tấm đáy và một mạng Wi-Fi dự phòng cấu hình sẵn là điểm phát của điện thoại (10 phút).

| Vấn đề còn lại, gom nhóm | Trạng thái bằng chứng | Mức độ | Lối ra |
|---|---|---|---|
| Pi và ESP32 điều khiển LED nói chuyện qua Wi-Fi và router dù cách nhau vài centimét; đèn báo trạng thái mic đi qua đường kém tin cậy nhất | Đã kiểm | Vừa | JSON qua cổng nối tiếp USB, 1–2 buổi; đèn báo mic nối thẳng chân GPIO của Pi |
| Tài liệu lắp trong repo thiếu mạch đổi mức 74AHCT125 mà bản vẽ yêu cầu; hai tài liệu khởi động thiếu 12 mục (kiểm điện, hai thiết lập nguồn bắt buộc, bật màn lần đầu, firmware mic, quạt, chống tĩnh điện...) | Đã kiểm | Nặng với người hàn lần đầu | Viết lại bảng kiểm, một buổi |
| Âm học của ống: loa ở đế, mic ở nắp, cộng hưởng cột khí khoảng 860 Hz theo tính toán; bộ khuếch đại có thể hút gấp đôi ngân sách dòng; tiếng quạt | Tự tính, chưa đo | Vừa | Thử trong vỏ khi có mic |
| Sáu sợi cáp qua một kênh 35×12 mm, dây loa không lọc chạy song song cáp camera và cáp màn | Đã kiểm bản vẽ; nhiễu chưa đo | Vừa, thành chặn nếu đầu nối không lọt | Thử trên bàn với đúng chiều dài, in một đoạn kênh thử; một buổi |
| Dung sai ống đùn và co ngót nhựa in; chưa biết in ở đâu, bằng nhựa gì; dán phim lên mặt trụ; chưa có trình tự lắp | Suy luận | Vừa | In ba vòng thử trước khi in đế; tính hai vòng in; tập lắp khô với dây giả |
| Số chi tiết tự chế nhiều: giếng gương vô cực và kính chống phản xạ là trang trí | Đã kiểm danh mục | Vừa | Tách "vỏ v1 tối thiểu" (đế, ống, nắp, giữ màn, quạt) và in phần đó trước |
| Mỗi món chỉ có một: màn, bo mic, Pi, mạch hạ áp, bo kích; chưa có đơn cho quạt, TVS, cầu chì, tải giả, pin đồng hồ thời gian thực | Đã kiểm danh mục | Nặng | Mua dự phòng các món rẻ và các món thiếu ngay tuần này; giữ nguồn 27 W và màn HDMI làm phương án lùi cho buổi nghiệm thu |
| Cập nhật: script chỉ lo bridge và trang; hệ điều hành và Chromium không có chiến lược; nối lại sau khi PC thức mất tới 30 giây | Đã kiểm | Vừa | Đóng băng phiên bản hệ điều hành sau nghiệm thu; sửa tham số nối lại |

Lịch thật ngắn hơn lịch trên giấy. Tết Nguyên đán 2027 rơi vào khoảng 06/02 (theo hiểu biết chung, ghi chú không dẫn nguồn) và các kho hàng thường nghỉ một đến hai tuần quanh đó, nên một linh kiện nhập khẩu hỏng sau giữa tháng 1 gần như chắc chắn không có hàng thay kịp cổng. Kinh nghiệm ngày 09/12 cho thấy chỉ với Pi và một màn HDMI thường đã lộ sáu lỗi trong một ngày; mỗi món mới (màn AMOLED, bo mic, vòng LED) nên được dự trù hai đến ba ngày sửa lỗi sau lần chạy đầu. Thời gian làm việc thật với đủ linh kiện có thể chỉ còn năm đến sáu tuần. Ghi chú không đưa tổng công; người viết báo cáo cộng các buổi được khoảng **12–18 ngày công có mặt bên bàn**, chưa kể thời gian chờ in và chờ hàng. Bảng dưới là thứ tự gỡ rủi ro theo thứ đang có trong tay.

| Có trong tay | Việc gỡ được rủi ro |
|---|---|
| Ngay bây giờ: Pi 5, nguồn 27 W, màn HDMI | Gộp nhánh và sửa tài liệu; kiosk tự hồi; cấp sẵn quyền micro; biến góc xoay thành tham số; nút bấm để nói; thử rút điện 20 lần; hệ tệp phủ; lưu cấu hình bật máy chủ trên PC; hộp kín đo nhiệt có và không quạt |
| Linh kiện nhỏ (13–14/12) | Nghiệm thu chuỗi nguồn với tải giả; nhánh LED, ESP32 và mạch đổi mức; thử JSON qua cổng nối tiếp; buổi hàn đầu tiên trên dây thừa và nhánh LED, không phải dây nguồn của Pi |
| Màn AMOLED | Bật lần đầu trên PC rồi trên Pi; chiều xoay; nhìn qua mẫu phim; đo bo điều khiển để chốt giá giữ màn |
| XVF3800 | Firmware, kênh, mixer; chốt khử vọng và 20 lượt thử; từ đánh thức với mic thật; hướng tiếng cho ánh nhìn |
| Vỏ in | Vòng thử dung sai; lắp khô; ngâm kín từ 2 giờ; thử âm học trong vỏ |

## Vòng tay: 37 vấn đề, nhưng chỉ đụng tới cổng nếu bị làm trước cổng

Vòng tay Lyra là ý tưởng đeo cổ tay đo điện cơ bề mặt (sEMG) và chuyển động, vừa để ra lệnh bằng cử chỉ, vừa để kiểm rằng người đang bấm chuột đúng là chủ máy. Trong repo Lyra hôm nay **không có dòng mã nào** về nó: quét cả 235 nhánh chỉ thấy hai tệp tài liệu, trong đó backlog ghi quyết định tách vòng tay thành dự án riêng (`docs/04-ke-hoach/14-de-xuat-backlog-lyra.md:270`). Theo tài liệu 16 trên nhánh `origin/lead/nghien-cuu-toan-bo-lyra`, một repo riêng đã được tạo ngày 11/12 và đã chốt vi điều khiển nRF52840 cùng cảm biến chuyển động LSM6DSO. Dự án có luật "chưa qua cổng thì chưa mua đồ", và theo những gì đọc được luật này chưa bị phá.

Vấn đề nặng nhất của vòng tay với phần còn lại của Lyra là **chi phí cơ hội**. Bản nhỏ nhất còn giá trị nghiên cứu (một kênh sEMG, một người đeo, đồng bộ thời gian đã đo) cần 3–6 tuần sau khi hàng về, bằng 27–55 % quỹ thời gian tới cổng nếu làm nối tiếp, và nó đòi đúng loại thời gian mà cốc cũng đòi: thời gian chủ dự án ngồi bên bàn đo. Nguy hiểm hơn nữa là đưa vòng tay vào Body Link: giao thức hiện chỉ cho một cốc một phiên, không có trường loại thiết bị hay mã lệnh cho luồng cảm biến (`crates/liva-body-link/src/frame.rs:34–51`), và thêm một mã lệnh sẽ kéo theo sửa đặc tả, ba crate dài tổng cộng khoảng 19.000 dòng ([đính chính A13](#02-đính-chính)), bộ giả lập, kiểm thử trên ba hệ điều hành và hai lượt duyệt an ninh, ước 2–4 tuần ngay trên các tệp mà năm hàng còn mở của Mốc 4 đang dùng. Lối ra là giữ nguyên ba luật đã có (cốc trước; tuần nào cốc chậm thì dừng vòng tay; chưa qua cổng chưa mua) và thêm một trần cứng, ví dụ nửa ngày mỗi tuần, chỉ cho việc không cần phần cứng và không đụng Body Link.

Vấn đề nặng nhất của riêng vòng tay là **chưa ai biết tín hiệu cần đo có tồn tại hay không**. Hướng xác thực dựa trên việc một đợt sEMG ở cổ tay xuất hiện ngay trước mỗi cú nhấp chuột; không tìm thấy nghiên cứu nào đo điều này với 1–2 kênh giá rẻ, và về giải phẫu thì cơ gấp ngón nằm ở cẳng tay, ở cổ tay chủ yếu là gân. Câu hỏi này chỉ trả lời được bằng phần cứng thật trên chính tay chủ dự án, 1–2 tuần sau khi có bo. Bao quanh nó là các khó khăn cố hữu của cả ngành, tóm trong bảng.

| Nhóm vấn đề | Bằng chứng chính | Mức độ với vòng tay | Lối ra |
|---|---|---|---|
| Phần cứng mua ở Việt Nam: mạch khuếch đại sEMG là nút thắt | Mô-đun SEN0240 giá 1.458.000 đồng mỗi kênh ([Hshop](https://hshop.vn/sinh-hoc-moi-truong)), tức khoảng 5,8 triệu cho 4 kênh; AD8232 giá 210.000 đồng nhưng là chip điện tim; MyoWare 2.0 là 42,95 đô la, phải nhập ([SparkFun](https://www.sparkfun.com/myoware-2-muscle-sensor.html)); LSM6DSO không thấy ở 9 cửa hàng đã tra | Vừa; Nặng nếu cần nhiều kênh | Một kênh nhập khẩu cộng điện cực gel trước; dùng BMI160 có sẵn thay tạm |
| Điện cực khô, mồ hôi, nhiễu 50 Hz, lặp lại vị trí đeo | Điện cực khô cho tỉ số tín hiệu trên nhiễu 28,5 dB so với 35,2 dB của gel (đo ở bắp tay, không phải cổ tay); xoay vòng 45 độ làm độ chính xác rơi từ 87,78 % xuống 48,32 % ([JNER 2024](https://link.springer.com/article/10.1186/s12984-024-01355-4)) | Nặng, cố hữu | Dùng gel cho giai đoạn đo; hiệu chỉnh 30–60 giây mỗi lần đeo |
| Dữ liệu: mô hình dùng ngay cho người lạ cần hàng nghìn người | Meta dùng 4.900 người cho cử chỉ ([bài Nature, bản lưu CSHL](https://repository.cshl.edu/id/eprint/42049/1/10.1038.s41586-025-09255-w.pdf)) | Nặng nếu nhắm người lạ | Đóng khung là "vòng của một người" |
| Ít kênh thì cảm biến chuyển động thắng sEMG | Với 4 cảm biến cổ tay: 63 % cho sEMG so với 83 % cho cảm biến chuyển động ([arXiv 2512.07997](https://arxiv.org/html/2512.07997)) | Vừa; Nặng cho tính mới | Luôn có mốc so "chỉ cảm biến chuyển động" |
| Xác thực: số đẹp chỉ có trong điều kiện thuận lợi | Vòng thương mại 8 kênh: nhận nhầm 7,43 %, từ chối nhầm 8,29 %, không thử khác ngày, không có kẻ tấn công ([EmgAuth, PerCom 2020](https://staff.itee.uq.edu.au/jaga/proceedings/percom2020/papers/p89-fan.pdf)) | Nặng | Đặt mục tiêu là đo phân bố, không hứa tỉ lệ lỗi |
| Đồng bộ thời gian qua Bluetooth tới Windows chưa ai đo; an toàn pin sát da | Bluetooth có thể thêm vài chục mili giây ([Kothe và cộng sự, 2025](https://pmc.ncbi.nlm.nih.gov/articles/PMC12434378/)); đợt thu hồi đồng hồ Fitbit Ionic có 78 báo cáo bỏng ở Mỹ ([CPSC](https://www.cpsc.gov/Recalls/2022/Fitbit-Recalls-Ionic-Smartwatches-Due+to-Burn-Hazard-One-Million-Sold-in-the-U-S)) | Nặng cho xác thực; Nặng về hậu quả | Đo bằng xung phần cứng; chỉ mua pin có mạch bảo vệ, không sạc khi đeo, giai đoạn đầu chỉ chủ dự án đeo |
| Thu dữ liệu của người khác là xử lý dữ liệu sinh trắc nhạy cảm | Danh mục nhạy cảm có "dữ liệu sinh trắc học" ([Thư Viện Pháp Luật](https://thuvienphapluat.vn/hoi-dap-phap-luat/danh-muc-du-lieu-ca-nhan-nhay-cam-tu-ngay-01012026-gom-co-nhung-du-lieu-nao-138076092.html)); Nghị định 330/2026 có hiệu lực 19/08/2026 phạt 30–70 triệu đồng cho các lỗi về đồng ý ([VOV](https://vov.vn/chinh-tri/tu-1982026-tu-y-thu-thap-xu-ly-du-lieu-ca-nhan-bi-phat-toi-70-trieu-dong-post1326424.vov)); không thấy ngoại lệ cho nghiên cứu | Nặng nếu thu của người khác; không áp dụng nếu chỉ chủ dự án đeo | Năm 2027 chỉ dùng dữ liệu của mình và dữ liệu mở; dữ liệu thô không vào Git hay ngữ cảnh của tác tử |

Ghi chú vòng tay sửa ba điều của nghiên cứu trước. Bằng sáng chế của Pison (US12216822B2) không nói về "ghép cú nhấp đoán trước với cú nhấp thật" như đã tả; yêu cầu bảo hộ thứ nhất của nó phủ việc dùng dữ liệu từ một thiết bị thứ hai để **tự gắn nhãn các cửa sổ tín hiệu điện sinh học rồi huấn luyện mô hình** ([USPTO](https://patentsgazette.uspto.gov/week05/OG/html/1531-1/US12216822-20250204.html)). Ý "dùng chính cú nhấp chuột làm nhãn" mà nghiên cứu trước gợi ý cho Lyra nằm rất sát yêu cầu đó, nên không được trình bày như một đóng góp mới; với một đồ án phi thương mại đây là chuyện trích dẫn, chưa phải rủi ro pháp lý trước mắt. Bằng của Meta (US10970374B2) thì nói về so khớp "chữ ký" thần kinh cơ trên cử chỉ và không nhắc tới chuột hay quan hệ thời gian với cú nhấp ([uspto.report](https://uspto.report/patent/grant/10,970,374)). Cả hai mới được đọc ở mức tóm tắt yêu cầu bảo hộ. Con số "18,1 % khi khác ngày" của một bài năm 2023 vẫn không kiểm được sau hai lượt tra và nên bỏ khỏi mọi tài liệu; luận án của chính tác giả đó cho tỉ lệ lỗi cân bằng trung vị khác ngày là 3,9 % và 6,8 % ([UWSpace](https://uwspace.uwaterloo.ca/items/1639f322-4c91-40c0-bea1-6b63ebc85f55)). Cuối cùng, các hạn hội nghị năm 2027 nay đã có ngày và không hạn nào khớp: áp phích CHI ngày 21/01/2027 ([CHI 2027](https://chi2027.acm.org/authors/posters/)), bài đầy đủ EMBC ngày 24/01/2027 và IJCB ngày 09/04/2027 (hai hạn sau lấy từ trang tổng hợp, chưa đối chiếu trang chính thức); hai hạn đầu rơi trước cổng và trước khi có phần cứng, hạn thứ ba chỉ sau cổng 40 ngày.

Kết luận thực tế của ghi chú: vòng tay nên là mục "hướng phát triển" của đồ án cốc. Làm vòng tay thành đồ án chính là lựa chọn rủi ro nhất trong ba lựa chọn (cốc, vòng tay, cả Lyra), vì nó là lựa chọn duy nhất chưa có dòng mã, chưa có phần cứng, phụ thuộc một kết quả chưa ai đo và vướng luật dữ liệu sinh trắc khi mở rộng. Nếu tuần nào cốc đúng lịch, có một gói chuẩn bị không cần phần cứng, tổng khoảng 2–3 tuần rải ra: một trang câu hỏi nghiên cứu đã sửa theo các đính chính trên (nửa ngày), thư hỏi thầy và trường về hạn và cơ chế duyệt (một giờ), giao thức đánh giá viết trước và chạy thử trên bộ dữ liệu mở GRABMyo ([PhysioNet](https://www.physionet.org/content/grabmyo/1.1.0/)) rút còn 1–4 kênh (một tuần, và là kết quả báo cáo được kể cả khi vòng tay không bao giờ được làm), mốc so chỉ dùng chuột trên dữ liệu mở (3–5 ngày), và bộ giả lập tín hiệu cùng đồng bộ (4–6 ngày).

## Kỹ thuật, CI và quy trình: tốc độ viết mã đã vượt xa tốc độ gộp của một người

Đây là nhóm vấn đề có ảnh hưởng dây chuyền lớn nhất, vì nó làm chậm mọi phần khác. Ba máy chạy tác tử cùng nhánh điều phối đã tạo **235 nhánh và khoảng 268 PR trong hai tuần**, nhưng tất cả đi qua một người duyệt. Từ 08/12 `main` đứng yên trong khi ít nhất 22–26 nhánh có việc chưa gộp (con số là cận dưới, ước bằng cách so tệp), và nhiều nhánh sửa cùng tệp: `liva-ui/src/cup/CupApp.vue` bị ba nhánh cùng chạm, `cupRenderProfile.ts` hai nhánh, một tài liệu thành phần bốn nhánh. Nghiên cứu trên 33.596 PR do tác tử viết cho thấy xung đột văn bản giữa hai PR của hai tác tử khác nhau xảy ra ở 41,7 % số cặp ([arXiv 2607.04697](https://arxiv.org/pdf/2607.04697)), nên càng để lâu càng khó gộp. Nguyên nhân gốc là tốc độ sinh PR vượt xa tốc độ một người đọc, không có hàng đợi gộp, và các PR an ninh cần hai lượt duyệt của hai máy trong khi một máy có ngày nghỉ. Hệ quả cho cổng rất trực tiếp: toàn bộ việc mới nhất của phần mềm cốc (hồ sơ dựng cho Pi, 60 khung hình, giao diện không viền, chuyển động nhân vật) nằm ngoài `main`. Lối ra theo ghi chú: giới hạn số PR mở (ví dụ 5) và không phát thẻ mới khi hàng chờ đầy; gộp theo thứ tự cố định mỗi ngày, PR nào chạm `CupApp.vue` thì nối đuôi nhau; cho tự gộp nhóm rủi ro thấp khi CI xanh. Thiết lập mất nửa ngày; dọn hàng chờ hiện tại mất **2–4 ngày của chính chủ dự án**. Ghi chú đề xuất hẳn một "tuần tích hợp" và nhận định nó lợi hơn một tuần tính năng, tuy chưa có số đo cho nhận định này.

Vấn đề thứ hai là **CI chỉ báo chứ không chặn**. Nhánh `main` không có luật bảo vệ, và đã đỏ ít nhất 22 lần trong chín ngày từ 30/11 tới 08/12. Con số này đếm từ tiêu đề và ngày của các thư thông báo thất bại của GitHub Actions, vì trong lượt nghiên cứu không đọc được trang Actions; cũng theo nguồn đó, ít nhất khoảng một phần ba số PR từng đỏ một lần. Nguyên nhân lặp lại gồm ba nhóm. Một là các bài kiểm thử khẳng định "xong trong dưới N mili giây" chạy trên máy ảo dùng chung, ví dụ ngưỡng 20 ms ở `fast_voice_sla_tests.rs:206–210`; trên loại máy này thời gian chạy dao động đủ để một cổng 2 % báo động giả khoảng 45 % số lần ([CodSpeed](https://codspeed.io/blog/benchmarks-in-ci-without-noise)). Hai là bộ công cụ Rust không được ghim phiên bản nên mỗi bản mới có thể làm đỏ mọi PR; nhánh sửa `origin/liva-mac/k102-ci-on-dinh` (12/12) ghim được một phần, chưa gộp, và còn thêm vào CI một crate có ngưỡng thời gian cứng. Ba là cổng tài liệu gắn với mã băm commit và số dòng, khiến 60 trên 235 đầu nhánh chỉ là commit đóng dấu tài liệu. Thứ tự sửa phải đúng: gác các ngưỡng thời gian sau một hàm chung và tắt trên CI (1–2 ngày), rồi gộp K102 đã chỉnh (0,5–1 ngày), rồi mới bật luật bảo vệ nhánh (nửa ngày); làm ngược sẽ kẹt mọi PR.

Vấn đề thứ ba: **CI không chạy cấu hình mà sản phẩm thật dùng**. Nó dựng bản không có GPU, không có mô hình, và với kiến trúc của Pi chỉ kiểm biên dịch chứ không chạy kiểm thử; bản GPU được dựng tay trên một máy. "CI xanh" vì thế chưa nói gì về việc cốc chạy được, và phía Pi không có bản dựng tự động hay số phiên bản để biết cốc đang chạy mã nào so với PC. Lối ra: chạy bộ tự kiểm và ngâm ngay trên Pi rồi lưu kết quả vào repo (1–2 ngày), thêm việc dựng `liva-cup-bridge` cho arm64 có mã băm (1 ngày). Vấn đề thứ tư: **công cụ điều phối và kho bằng chứng nằm ngoài repo**. Thư mục `scripts/orch/` không có trong git; các hàng lộ trình dẫn bằng chứng tới `test_runs/`, `verdicts/` và `DECISIONS.md` ở một nơi khác. Hỏng một máy là mất cả quy trình lẫn lịch sử quyết định, và với một đồ án đây là lỗ hổng về khả năng tái lập; đưa chúng vào một repo có sao lưu chỉ mất nửa ngày.

| Vấn đề còn lại, gom nhóm | Bằng chứng | Mức độ | Lối ra |
|---|---|---|---|
| Chưa từng phát hành: phiên bản ghi 1.0.0 nhưng chỉ có một thẻ demo; bản cài chưa ký, chưa có cập nhật tự động; chưa ai cài thử trên một máy Windows sạch | Đã kiểm cấu hình | Không chặn buổi trình diễn; chặn Mốc 5 | Trước cổng chỉ nhắm "bản thử nội bộ có mã kiểm, chưa ký"; cài thử máy sạch là một buổi 2–4 giờ của chủ dự án, nên làm sớm |
| Tài sản bên thứ ba trong repo công khai: 6 tệp Mixamo, mô hình Live2D `pio` kèm `live2d.min.js`, tệp Tripo, giọng đọc và mô hình đánh thức phi thương mại; bản kê còn 21 chỗ "chưa rõ" | Đã kiểm sự hiện diện; quyền chưa đọc lại trong lượt này | Rủi ro uy tín, không chặn trình diễn | Gộp PR #269 gỡ Mixamo (vài phút); gỡ Live2D nếu không dùng (nửa ngày); xoá nhánh đã gộp; gỡ ở đầu nhánh không xoá khỏi lịch sử, viết lại lịch sử chỉ nên làm một lần khi số nhánh mở gần bằng không |
| Cổng giấy phép của Rust chỉ soi Windows, bỏ qua các gói chỉ dùng trên Pi ([cargo-deny](https://embarkstudios.github.io/cargo-deny/checks/cfg.html)); không có Dependabot; 11 cảnh báo bị bỏ qua | Đã kiểm cấu hình | Vừa | 0,5–1 ngày mỗi việc |
| Hai tên sống chung: "LIVA" 1.841 lần trong 470 tệp, "Lyra" 669 lần trong 149 tệp; 242 biến môi trường `LIVA_*`; định danh ứng dụng `com.liva.cognitive-os` | Đã kiểm | Vừa | Không đổi sâu trước cổng; viết một trang quy ước (một giờ); chốt định danh trước bản công khai đầu vì nó quyết định thư mục dữ liệu |
| Tệp chỉ dẫn cho tác tử sai: `AGENTS.md` cấm chạy song song và cấm tự commit trong khi thực tế là ba máy song song; README có khẳng định sai | Đã kiểm | Vừa, vì tác tử đọc và làm theo | Viết lại theo quy trình thật, 1–2 giờ; gộp nhánh sửa README |
| Lộ trình vừa là bảng trạng thái vừa là sổ kiểm toán, phải đếm lại ba lần mới chốt được tỉ lệ; nghiên cứu không chảy vào kế hoạch | Đã kiểm | Vừa | Tách bảng trạng thái mỗi hàng một dòng, sinh tỉ lệ bằng script; một ngày |
| Tác tử duyệt tác tử trên nền kiểm thử chập chờn; từng có ba cổng "xanh giả" | Đã kiểm dữ kiện | Vừa | Mỗi tuần chủ dự án rút ngẫu nhiên vài thẻ đã duyệt để kiểm tay, 1–2 giờ |
| Đánh giá chất lượng: mẫu nhỏ, không khoảng tin cậy, không lưu kết quả và hạt giống trong repo; bản 102 bài chỉ có 30 bài thử, 7 bài trong đó đã bị dùng làm mốc | Đã kiểm | Nặng cho giá trị khoa học của đồ án | In khoảng Wilson theo bài (nửa ngày); lưu kết quả kèm mã băm mô hình (nửa ngày); rà tay 30 lượt "đạt" (2–3 giờ) |
| Rác và dự án phụ trong repo, kể cả một ứng dụng di động vẫn được dựng trong CI | Đã kiểm | Nhẹ đến Vừa | Một PR chuyển ra repo lưu trữ, nửa ngày |

Về phạm vi, lộ trình có 173 hàng trên sáu mốc và công sức đang chảy về nơi không bị chặn: Mốc 5 chưa có hạn đã đóng 24 trên 32 hàng, trong khi Mốc 4 có hạn mới đóng 3 trên 8. Sáu nhánh ngày 12/12 là CI, đánh giá, README, tài liệu từ đánh thức, thị sai và bộ phân tích lệnh ngoại tuyến; hai cái sau là mã cốc chưa từng chạy trên Pi, tức dồn rủi ro tích hợp về sát hạn. Người viết báo cáo cộng các việc đáng làm trước cổng của nhóm này được khoảng **8–14 ngày công**, phần lớn tác tử làm được nhưng mỗi việc đều cần chủ dự án duyệt.

## Phép cộng: khoảng 145–215 ngày công cho chừng 9 tuần của một người

Mỗi ghi chú ước lượng công sức cho phần của mình một cách hợp lý. Đặt cạnh nhau, chúng không vừa với lịch. Bảng dưới lấy phương án hẹp ở mọi nơi có hai phương án.

| Phần | Công ước lượng tới cổng | Nguồn con số |
|---|---|---|
| Lõi AI | 16–26 ngày công | Ghi chú tự cộng |
| Giọng nói | 10–15 ngày công (2–3 tuần, phương án hẹp); 2–3 tháng nếu giữ đúng chữ lộ trình | Ghi chú |
| Bộ nhớ, an ninh | 15–20 ngày công (3–4 tuần) | Ghi chú |
| Phần cứng cốc và phần mềm trên Pi | Khoảng 12–18 ngày công bên bàn, chưa kể chờ in và chờ hàng | Người viết báo cáo cộng các buổi |
| Vòng tay | 0 nếu giữ luật; 3–6 tuần nếu làm bản tối thiểu | Ghi chú |
| Kỹ thuật, CI, quy trình | Khoảng 8–14 ngày công | Người viết báo cáo cộng |
| Giao diện cốc và màn hình | 12–18 ngày công | Ghi chú |
| Mô hình 3D | Khoảng 15–25 ngày công | Người viết báo cáo cộng; ghi chú tính cho người làm buổi tối nên quy ra ngày trọn có thể ít hơn |
| Hoạt ảnh | 55–80 ngày công | Ghi chú tự cộng |
| **Tổng** | **Khoảng 145–215 ngày công** | Có vài chỗ trùng nhỏ giữa các phần, không đổi kết luận |

Phía cung: 78 ngày lịch, trừ khoảng một tuần Tết và thời gian thi cử chưa biết, còn chừng 9 tuần làm việc. Nếu chủ dự án làm trọn 5 ngày mỗi tuần thì có khoảng 45 ngày công; nếu chỉ có buổi tối và cuối tuần thì chừng một nửa số đó. Chưa có số đo nào về số giờ mỗi tuần chủ dự án thật sự có, và đó là ẩn số quan trọng nhất của cả kế hoạch. Dù lấy giả định nào, **khối lượng việc lớn gấp ba tới năm lần thời gian có, và gấp sáu tới mười lần nếu chỉ làm bán thời gian**. Ngay cả khi thay ba phần hình ảnh bằng công thức 18 bước đã gộp và thu hẹp ở trên (51–78 ngày công) thì tổng vẫn vào khoảng 110–170 ngày công.

Tác tử lập trình không xoá được khoảng cách này theo cách đơn giản. Chúng viết mã rất nhanh, nhưng bằng chứng của hai tuần qua cho thấy nghẽn không nằm ở viết mã: nó nằm ở việc gộp, việc đo trên bàn, việc nhìn bằng mắt và việc quyết định, bốn thứ chỉ chủ dự án làm được. Thêm tác tử lúc này làm dài hàng chờ chứ không làm tăng lượng việc vào `main`. Vì vậy kế hoạch phải được lập theo **số ngày của chủ dự án**, còn tác tử lấp phần mã bên dưới trần đó. Các bảng sau là đề xuất của người viết báo cáo, dựng từ thứ tự cắt mà từng ghi chú đã nêu.

| Làm trước, trong tuần 12–18/12 | Vì sao |
|---|---|
| Một tuần tích hợp: dọn hàng chờ gộp, nhánh cốc đi trước; gác các ngưỡng thời gian trong kiểm thử; giới hạn số PR mở; cắt chuỗi PR #41 và #55 thành PR nhỏ | Mọi phần khác đang kẹt sau hàng chờ này; càng để lâu càng xung đột |
| Các việc gỡ rủi ro chỉ cần Pi: kiosk tự hồi, cấp sẵn quyền micro, nút cứng bấm để nói, địa chỉ cố định, hộp kín đo nhiệt, thử rút điện | Rẻ (tính bằng giờ), không cần chờ hàng, và mỗi việc gỡ một thứ sẽ chặn cổng |
| Lyra v0 bằng VRoid, lần nhìn đầu tiên, khung nửa người | Một ngày rưỡi, trả lời câu hỏi lớn nhất về vẻ đẹp, và tháng 12 là lúc tay chủ dự án còn rảnh vì màn và mic chưa về |
| Đặt mua quạt, TVS, cầu chì, tải giả và các món dự phòng rẻ; nghiệm thu chuỗi nguồn với tải giả khi linh kiện nhỏ về | Nguồn là thứ có thể phá hỏng mọi thứ khác; hàng nội địa nên đặt trước Tết |
| Một buổi dọn quyết định với danh sách ở mục sau | Mỗi quyết định tốn vài giờ nhưng đang giữ chân nhiều tuần việc |

| Thu hẹp | Từ | Thành |
|---|---|---|
| N40, từ đánh thức | Mô hình "Lyra ơi" chạy trên Pi, dữ liệu sạch giấy phép | Nút cứng bấm để nói là đường chắc chắn; nếu kịp thì cốc truyền mic về PC và dùng bộ gác có sẵn trong lõi |
| N43, mặt nhìn theo người | Camera, dò khuôn mặt, thị sai | Đầu và mắt quay theo hướng tiếng nói của XVF3800 |
| N44, lệnh khi PC tắt | Nhận giọng tiếng Việt chạy trên Pi | Lùi sau cổng, hoặc chỉ giữ giờ và hẹn giờ qua nút cứng |
| Quyền của cốc | Mọi công cụ, điều khiển máy tính, MCP ngoài | Chỉ nhóm công cụ tự chạy an toàn và hẹn giờ; bộ nhớ ở chế độ khách theo mặc định |
| Hoạt ảnh | Bốn pha, 8–12 cử chỉ, mô hình sinh mặt từ âm thanh | Pha 0, hơi thở luôn bật, 3–5 dáng đứng tự quay, tối đa 4–6 cử chỉ |
| Mô hình | 22 nhân vật, PBR 2K | Một Lyra trên nền VRoid; chất liệu theo kết quả chọn mù |
| Nguồn | Chuỗi sạc PD và mạch hạ áp tự hàn | Giữ bộ nguồn 27 W chính hãng nếu chuỗi mới chưa qua nghiệm thu tải giả trước một ngày chốt do chủ dự án đặt |
| Vỏ | Đủ giếng gương vô cực và kính chống phản xạ | Vỏ tối thiểu: đế, ống, nắp, giá giữ màn, quạt |
| Phát hành | Beta công khai có ký số và cập nhật tự động | Bản thử nội bộ có mã kiểm |

| Lùi sau cổng | Lý do |
|---|---|
| Phần cứng vòng tay và mọi thay đổi Body Link cho vòng tay | Lấy đúng loại thời gian mà cốc cần; chưa có gì phụ thuộc vào nó |
| Từ đánh thức trên Pi với dữ liệu sạch; nhận giọng ngoại tuyến trên Pi | 4–8 tuần lịch và 3–6 tuần, không kịp; có thể bắt đầu thu âm có đồng ý ở nền |
| Nhận diện người nói; gọi công cụ bằng mô hình; điều khiển máy tính trên cốc và việc đổi "mắt" sang UIA | Mỗi thứ 2–6 tuần và mở thêm rủi ro an ninh hoặc sinh trắc |
| Chuyển bộ đọc VieNeu sang phát luồng | 1–2 tuần; câu đệm 2–3 ngày đạt phần lớn lợi ích |
| Thị sai theo đầu người xem; ánh nhìn theo camera; 21 nhân vật còn lại | Lợi ích nhỏ trên nền đen, hoặc không ai thấy trong buổi trình diễn |
| Ký số, cập nhật tự động, đổi tên sâu LIVA thành Lyra, tách các tệp khổng lồ, ứng viên mô hình SEA-LION | Thuộc Mốc 5 trở đi |

Lập luận chung cho thứ tự này có bốn ý. Việc nào mở khoá việc khác thì đi trước, nên tích hợp đứng đầu. Việc nào có thể phá hỏng thứ không có cái thay thế thì phải được kiểm trước khi chạm vào linh kiện đắt, nên nguồn và nhiệt đi sớm. Lịch linh kiện tạo ra một cửa sổ tự nhiên: tháng 12 chưa có màn AMOLED và mic, nên là lúc dành cho phần nhìn của Lyra và cho các sửa lỗi chỉ cần Pi; tháng 1 khi hàng về thì bàn đo chiếm hết thời gian; tháng 2 có Tết nên chỉ nên là dự phòng. Và cổng nên được viết lại thành những điều kiểm được trong một buổi: cốc tự khởi động, nghe khi được gọi, trả lời, không tự ngắt lời, không quá nhiệt sau hai giờ trong vỏ kín, có công tắc cắt mic thật, không nhớ lời của khách, và Lyra trông sống. Thu hẹp như vậy không hạ chuẩn; nó biến câu "dùng được cả ngày trong nhà" thành thứ đo được.

| Giai đoạn | Trọng tâm của chủ dự án | Tác tử làm song song |
|---|---|---|
| 12–18/12 | Dọn hàng chờ gộp; Lyra v0 và lần nhìn đầu; hộp kín đo nhiệt; buổi quyết định; đặt hàng | Kiosk tự hồi, quyền micro, nút bấm nói; bộ đo khung hình; môi theo âm vị; bộ trộn biểu cảm |
| 19–26/12 | Lyra v0.5; nghiệm thu chuỗi nguồn với tải giả; ngày 26/12 chọn mù chất liệu và mô hình | Hành vi theo trạng thái, đầu mang ánh nhìn; tập câu thử và siết bộ định tuyến từ khoá; ngày giờ và hẹn giờ; sửa bộ ghi nhớ; bộ tách câu |
| 27/12–10/01 | Màn và mic về: lần sáng đầu, chiều xoay, chọn phim; chốt một chủ khử vọng và 20 lượt thử; đo độ trễ đầu-cuối; bản vẽ Rev 6.3 | Chế độ khách; trần độ dài câu trả lời; lớp hơi thở; bảng màu trạng thái chung; lớp chữ |
| 11–31/01 | In và lắp vỏ tối thiểu; ngâm kín và thử âm học; tự quay dáng đứng; Lyra 1.0-rc đóng băng 31/01; công tắc cắt mic; bảng kiểm 12 điểm | Bộ xếp lịch dáng đứng; sân khấu tối thiểu; đưa đường giọng vào bộ đánh giá; bản dựng arm64 |
| 01–28/02 | Dự phòng quanh Tết; chỉ sửa lỗi chặn; diễn tập; cài thử máy sạch; video và phần viết | Không nhận tính năng mới |

## Hai mươi quyết định chỉ chủ dự án làm được

Nhiều tuần việc đang đứng chờ những câu trả lời chỉ mất vài giờ. Bảng dưới gom các quyết định mà chín ghi chú nêu là còn mở, kèm phương án mặc định mà báo cáo đề nghị nếu chủ dự án không có lý do khác.

| # | Quyết định | Phương án mặc định đề nghị | Cần trước |
|---|---|---|---|
| 1 | Hạn nộp và ngày bảo vệ thật của trường; đồ án nhóm hay cá nhân; đề tài đồ án (mã `QD-DO-AN`) | Coi "Cốc Lyra v1" là đồ án cho tới khi trường trả lời; nếu hạn của trường sớm hơn 28/02 thì cổng phải dời theo | Ngay |
| 2 | Số giờ mỗi tuần thật sự dành được cho Lyra tới cổng | Ghi ra một con số và lập kế hoạch theo nó | Ngay |
| 3 | Định nghĩa cổng: N40 và N44 theo nghĩa hẹp hay đúng chữ; N43 có lùi không; bộ định tuyến từ khoá và việc thiếu số đo có tính là chặn cổng không | Theo bảng "Thu hẹp" ở trên | 18/12 |
| 4 | Ai giữ micro trên Pi và ai khử vọng | Chip XVF3800 khử vọng, tắt hai tầng còn lại; trang Chromium giữ mic cho v1 | Trước khi mic về |
| 5 | Nguồn: chuỗi PD tự hàn hay bộ 27 W chính hãng | Bộ 27 W cho v1, chuỗi PD chỉ khi qua nghiệm thu tải giả đúng hạn | Khi linh kiện nhỏ về |
| 6 | Thêm quạt hút 40 mm, cửa dịch vụ và lối tới nút làm mới của màn vào bản vẽ Rev 6.3 | Có, trước khi in đế | Đầu tháng 1 |
| 7 | Mua dự phòng: các món rẻ, và có mua màn thứ hai không | Mua ngay các món rẻ; màn thứ hai tuỳ ngân sách | Tuần này |
| 8 | Vỏ tối thiểu trước hay đủ trang trí; giếng gương có sáng khi đang trò chuyện không | Vỏ tối thiểu trước; LED 10–30 trên 255 khi màn hiển thị | Trước khi in |
| 9 | Độ đậm của phim khói | Giữ 35 % cho tới khi nhìn màn thật qua mẫu phim | Khi màn về |
| 10 | Tỉ lệ đầu, bảng màu, ba dấu nhận diện của Lyra; tự tay dựng trong VRoid | 5–5,5 đầu; không có mảng lớn màu tối; chủ dự án tự làm | Cuối tuần này |
| 11 | Lyra "đứng" hay "lơ lửng" | Chọn một và giữ; không làm đi lại | Trước bước sân khấu |
| 12 | Chất liệu: MToon nướng khối hay PBR | Theo kết quả chọn mù qua phim | 26/12 |
| 13 | Tự làm tiếp mô hình hay thuê người, và ngân sách | Thuê nếu bản v0.5 vẫn "trông như VRoid"; nhận hàng trước 20/01 | 26/12 |
| 14 | Tốc độ khung hình đích | 50 nếu đạt dưới 1 % khung lỡ ở khung nửa người, nếu không thì khoá 25 | Sau bước đo |
| 15 | Gói Tripo đã dùng; xử lý tệp Tripo, Mixamo và Live2D trong repo công khai; có viết lại lịch sử git không | Xem tài khoản (30 phút); gộp PR gỡ Mixamo; gỡ Live2D; viết lại lịch sử một lần khi đóng băng | Tuần này |
| 16 | Cốc được nhớ gì từ giọng nói; có làm nhận diện người nói không | Chế độ khách mặc định; không nhận diện người nói trước cổng | Trước khi cốc ra phòng chung |
| 17 | Cốc được dùng công cụ nào | Chỉ nhóm tự chạy an toàn và hẹn giờ | 18/12 |
| 18 | Vòng tay trước cổng | Trần nửa ngày mỗi tuần, không phần cứng, không đụng Body Link, không chạy theo hạn hội nghị tháng 1 | Ngay |
| 19 | Luật quy trình: giới hạn PR mở, thứ tự gộp, tự gộp nhóm rủi ro thấp, đưa kho bằng chứng vào repo | Có, bắt đầu bằng tuần tích hợp | Ngay |
| 20 | Thu âm người khác cho từ đánh thức và tập thử dò hết câu | Chỉ người trưởng thành, đồng ý bằng văn bản cho từng mục đích, dữ liệu thô không vào Git | Trước khi thu |

## Những gì chưa từng được đo trên thiết bị thật

Danh sách này là lý do các con số trong báo cáo nên được đọc như giả thuyết làm việc. Mỗi dòng là một phép đo chưa ai làm trên đúng thiết bị, đúng điều kiện.

| Thứ chưa đo | Hiện chỉ có | Thuộc phần |
|---|---|---|
| Hình trên màn DFR1262 sau phim khói, trong ống | Hình trên màn HDMI ngoài vỏ; độ sáng và tương phản tự tính | Hiển thị |
| Tốc độ khung và thời gian GPU khi nhân vật ở khung nửa người, có khử răng cưa | 46 khung hình mỗi giây khi nhân vật phủ khoảng 5 % màn | Hiển thị |
| Ánh sáng mới, chất liệu PBR 2K, mô hình Bellatrix trên Pi | Số đo và ảnh trên PC | Hiển thị, mô hình |
| Nhiệt trong ống kín với tải đầy đủ | 38–41 °C đo hở ba phút; 86–93 °C theo mô hình tính | Phần cứng |
| Chuỗi nguồn PD và mạch hạ áp, sụt áp trên dây | Bản vẽ | Phần cứng |
| Khử vọng và tự ngắt lời với loa và mic thật trong ống | Mô phỏng với vòng vọng 30 ms | Giọng nói |
| Từ đánh thức trên Pi: tải CPU, tỉ lệ nhầm trong nhà thật | Đo trong container; 0 lần nhầm trong 10,16 giờ trên PC | Giọng nói |
| Độ trễ đầu-cuối với Pi, XVF3800 và Wi-Fi; và trên máy chỉ có CPU | 23 mẫu trên một máy có GPU | Giọng nói, lõi AI |
| Bộ định tuyến từ khoá và bộ ghi nhớ trên câu nói thường, bằng chương trình thật | Mô phỏng bằng Python | Lõi AI, bộ nhớ |
| Chất lượng trả lời trên đường giọng | 36 bài trên đường chữ | Lõi AI |
| Điều khiển máy tính trên ứng dụng Windows 11 thật | 374 bài kiểm thử của phần phanh | An ninh |
| Cài trên một máy Windows sạch; tỉ lệ kiểm thử chập chờn thật | Windows Sandbox; số lần đỏ đếm gián tiếp | Kỹ thuật |
| Vẻ tự nhiên của chuyển động với người xem | Xếp hạng của người nghiên cứu; nhận xét của chủ dự án | Hoạt ảnh |
| Mọi thứ về vòng tay | Chưa có phần cứng | Vòng tay |

## Bảy chỗ tài liệu trước nói sai, và bản đã sửa

| Điều đã nói | Bản đúng theo các ghi chú ngày 12/12 |
|---|---|
| 88 đô la trong tài liệu 15 là tiền credit Tripo | Là chi phí API của các tác tử Claude dựng nhân vật, khoảng 24 đô la trong đó cho kết quả bị bỏ; câu hỏi về quyền phải hỏi theo gói Tripo lúc sinh mô hình |
| "Paid Content" của Tripo được hiểu hẹp, chỉ theo gói thuê bao | Điều khoản 13/11/2026 tính cả nội dung sinh bằng quyền lợi trả phí đã mua; kết quả miễn phí không tự thành trả phí khi nâng gói sau |
| Bằng Pison nói về ghép cú nhấp đoán trước với cú nhấp thật | Yêu cầu bảo hộ thứ nhất phủ việc tự gắn nhãn tín hiệu bằng thiết bị thứ hai để huấn luyện mô hình; không được nhận ý này là mới |
| Con số "18,1 % khi khác ngày" trích từ một bài sinh trắc sEMG năm 2023 | Không kiểm được nguồn; bỏ con số này |
| Lộ trình: từ đánh thức đã nằm trong bridge của cốc | Mã nằm trong lõi trên PC; bridge không thu âm |
| Tài liệu: bridge khai báo có khử vọng phần cứng | Mã thật không khai, nên ba bộ khử vọng chồng nhau |
| Nhân vật toàn thân cao khoảng 1.600 điểm ảnh, đầu khoảng 246 điểm ảnh; "tỉ lệ dựng 1,0" | Theo mã, nhân vật cao khoảng 36 % màn, mặt rộng khoảng 5 mm; "1,0" thật ra là 0,894 |

Ngoài bảy điều trên còn vài lệch nhỏ đã nêu ở từng phần: chú thích "bán rã 30 ngày" của bộ nhớ (thực tế khoảng 21 ngày), con số "+1015,7 ms" không khớp phép trừ, tài liệu giấy phép dữ liệu từ đánh thức trên `main`, và ngày Pi về là 08/12 chứ không phải 10/12.

## Kết luận

Đọc chín phần cạnh nhau cho thấy một điều mà không ghi chú riêng lẻ nào nói ra: thứ khan hiếm của Lyra không phải là mã mà là mắt, tay và quyết định của một người. Hầu hết bước tiếp theo quan trọng nhất ở mọi phần đều thuộc loại tác tử không làm thay được: nhìn hình thật qua lớp phim, chọn dáng và màu cho Lyra, hàn và đo chuỗi nguồn, nghe xem cốc có tự ngắt lời không, gộp hàng chờ, và trả lời hai mươi câu hỏi còn treo. Vì vậy cách lập kế hoạch đúng là bắt đầu từ số ngày của chủ dự án rồi mới xếp việc vào, và coi mỗi nhánh chưa gộp, mỗi con số chưa đo là hàng tồn kho chứ chưa phải tiến độ.

Với riêng mong muốn làm Lyra trong cốc đẹp nhất có thể, tin tốt là thứ tự sửa trùng với thứ tự chi phí: phóng to nhân vật gần như miễn phí, một Lyra có mắt biết động chỉ cách một cuối tuần với VRoid, hành vi nghe và nghĩ là việc mã mà tác tử làm được trong hai tuần, còn những thứ đắt và ít người thấy (thị sai, chất liệu vật lý, lỗ kim trên lưới) thì để sau. Lịch linh kiện còn tặng thêm một cửa sổ: tháng 12, khi bàn đo chưa có gì để đo, là lúc hợp nhất để làm phần nhìn. Điều chưa chắc chắn vẫn nhiều và cần nói thẳng: mọi ước lượng công sức là suy luận, số giờ thật của chủ dự án và hạn của trường chưa biết, ngày hàng về chưa chắc, và lựa chọn MToon hay PBR, 50 hay 25 khung hình mỗi giây, phim 35 % hay khác đều phải chờ lần nhìn đầu tiên trên màn thật. Nếu sau lần nhìn đó kết quả ngược với các phép tính trong báo cáo này thì phép đo thắng.
