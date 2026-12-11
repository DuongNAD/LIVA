---
title: "Tổng kết nhân vật 3D Bellatrix 0.2.0: đã làm, chưa làm, cần nghiên cứu"
updated: 2026-12-11
commit: c5cc194f
status: living
covers:
  - liva-ui/src/composables/mixamoRetarget.ts
  - liva-ui/src/composables/vrmaClipLoader.ts
---

# Tổng kết nhân vật 3D Bellatrix 0.2.0: đã làm, chưa làm, cần nghiên cứu

Tài liệu này tổng kết đợt làm "mốc 1" ngày 10–11/12/2026: một nhân vật 3D đẹp, cử động tốt. Nhân vật được chọn là **Bellatrix**, nâng từ bản 0.1.0 lên 0.2.0. Tài liệu có bốn phần:

- Mục 1: tóm tắt một bảng.
- Mục 2: những gì đã làm, kèm số đo.
- Mục 3: những gì chưa làm hoặc làm chưa đạt, và vì sao.
- Mục 4: những gì cần nghiên cứu thêm trước khi làm tiếp.

Đây là tài liệu kế hoạch, không phải mô tả as-built. Bellatrix 0.2.0 **chưa vào app**: chưa có commit nào trong repo này dùng nó.

**Nguồn và giới hạn.**

- Mọi con số lấy từ nhật ký làm việc `~/Documents/project/lyra-hoan-thien/NHAT-KY.md` và các báo cáo trong thư mục làm. Số đo trên máy Mac làm việc, ngày 11/12/2026. Commit này không đo lại.
- Mô hình, ảnh và script **nằm ngoài repo**, trong `~/Documents/project/nhan-vat-hoan-thien/` (git cục bộ, không có remote). Lý do:
  - `.gitignore` của repo đã loại `*.vrm`;
  - mô hình dựng từ Tripo, chưa kiểm được có được phát tán công khai không (mục 4.6);
  - clip làm từ Mixamo không được đưa vào repo công khai (mục 4.5).
- Đối chiếu mã app ở `origin/main` `c5cc194f`.
- Cách làm: phiên Claude Code chính ("phiên lead") giao từng bước cho tác nhân Claude chạy qua API, rồi tự kiểm lại mọi kết quả. Khi hết tiền API, phiên lead tự làm (mục 2.9).

## 1. Tóm tắt

| Hạng mục | Kết quả | Chi tiết |
|---|---|---|
| Khám bản 0.1.0 (B0) | Xong | Mục 2.1 |
| Kiểu vẽ và đèn (C0, T1) | Xong, chọn PBR 2K | Mục 2.2 |
| Khung xương: tóc lò xo, 30 xương ngón (B4B5) | Xong | Mục 2.3 |
| Áo bó xuyên áo khoác (J2, W1, L1) | Xong; còn lỗ kim ở nách | Mục 2.4 |
| Vẽ lại huy hiệu và sọc tay áo (T2) | Xong; còn răng cưa ở ảnh pháp tuyến | Mục 2.4 |
| Miệng to hơn (M1) | Xong, 3 mức | Mục 2.5 |
| Mắt và mí (V4b, L11, E1–E4) | Đạt ở cỡ app; còn lỗi nhỏ khi phóng to | Mục 2.6 |
| Tai nghe (H1) | Đạt; còn vài mảnh nhỏ | Mục 2.7 |
| Clip chuyển động | 4 clip Mixamo đạt (P3b–P3d); 24 clip chưa làm | Mục 2.8, 3.2 |
| Đưa Bellatrix 0.2.0 vào app | Chưa làm | Mục 3.1 |
| Đo trên Pi 5 | Chưa làm | Mục 3.1 |
| Mí mắt thật (hình khối), mắt đảo | Chưa làm; cần nghiên cứu | Mục 4.1, 4.3 |
| Thân gốc và quần áo rời | Chưa làm; cần nghiên cứu | Mục 4.2 |

## 2. Đã làm

### 2.1. Khám bản 0.1.0 (B0)

Bellatrix 0.1.0 dựng bằng Tripo từ **một ảnh**, ra **một vỏ liền** 195 802 tam giác: thân, áo, đầu và tóc dính nhau. Dây chuyền cũ giảm còn khoảng 100 000 tam giác cho lưới `Body` và gắn 20 xương humanoid (`13-de-xuat-avatar-trang-phuc-va-loi-hoat-anh.md`, mục 1).

B0 tìm ra:

- **Vệt hồng ở cằm và cổ** là lỗi trọng số, không phải lỗi ảnh. Da cằm bị gán vào xương tóc lò xo (trọng số tới 1,0), nên tóc kéo da cằm đè lên cổ áo.
- **Chấm đen cạnh tai phải** là khe hở có sẵn trong lưới gốc Tripo.
- **Viền hồng áo khoác** là do thiết kế, không phải lỗi.
- **Bàn tay tách được ngón** từ khoảng 60–64 mm tính từ cổ tay. Tay trông dính là vì thiếu xương ngón, không phải vì lưới.

### 2.2. Kiểu vẽ và đèn (C0, T1)

- **C0** so 5 kiểu vẽ ở cỡ máy tính và cỡ cốc. Chủ dự án chọn **V4: PBR, ảnh màu và pháp tuyến 2K**, độ nhám 0,35, có mipmap. Mắt, mí và miệng giữ lớp riêng.
  - Bộ nhớ GPU ước tính 46,7 MiB cho V4, so với 256 MiB cho bản ảnh 4K.
  - Ở cỡ cốc vẫn thấy rõ MToon phẳng khác PBR.
- **T1** dò bộ đèn để app trông giống trang xem của Tripo. Đã thử 2 542 bộ thông số. Bộ khớp nhất:
  - tone mapping ACES Filmic, độ phơi sáng 1,3;
  - đèn môi trường trắng đều, cường độ 0,6;
  - một đèn chính trắng 1,3, chiếu từ phải, cao 5°;
  - bật MSAA.
  - Điểm lệch so với ảnh trang Tripo (thang 0–255): V4 giảm từ 44,8 xuống 5,7.
- **Cằm nhọn (B8):** làm 3 mức chỉnh cằm nhưng khác rất ít, nên không áp. Dưới đèn T1 cằm đã tròn và mềm. Nguyên nhân chính là bộ đèn cũ chiếu chéo từ trên.

### 2.3. Khung xương (B4B5)

- **Sửa trọng số cằm:** 779 đỉnh không phải tóc (cằm, cổ, cổ áo, phù hiệu tay áo) bị gán vào xương tóc. Đã tính lại từ các xương đầu, cổ, ngực trên. Sau 2 s chạy lò xo, vùng cằm dời 0 mm (trước là 9,8 mm).
- **Tóc:** thêm 5 chuỗi lò xo (17 xương) cho tóc mái và lọn trước vai, và 11 khối va chạm (tay, mặt). Tổng 10 chuỗi lò xo, 19 khối va chạm. Để yên thì tóc đứng yên sau 2 s.
- **Ngón tay:** thêm 30 xương ngón, humanoid từ 20 lên 50 xương. Có 5 dáng tay riêng.
- Phiên lead kiểm: hình nghỉ và UV khớp bản gốc tới 0,7 µm.

### 2.4. Áo và tay áo (J2, W1, L1, T2)

Thân và áo là một vỏ liền, nên áo bó bên trong đâm ra ngoài áo khoác khi tay hạ. Lỗi này có từ bản 0.1.0.

- **J1** (tác nhân API) thử đẩy áo bó vào trong theo pháp tuyến: **không đạt**, vì vỏ Tripo tự cắt nhau và pháp tuyến lộn xộn.
- **Phiên lead làm ba bước, theo đúng thứ tự này:**

  | Bước | Làm gì | Số |
  |---|---|---|
  | J2 | Bỏ các tam giác áo bó luôn bị áo khoác che. Giữ mọi tam giác nhìn thấy từ phía trước ở tư thế gốc | 3 285 tam giác |
  | W1 | Vạt áo trước đi theo cùng xương với áo bó bên dưới | 3 084 điểm |
  | L1 | Bỏ lớp lót bên trong áo khoác, trừ chỗ bỏ đi thì lộ nền | 3 543 tam giác |

  - Bỏ bằng cách biến tam giác thành suy biến. Số chỉ mục, UV, trọng số và ảnh giữ nguyên.
  - Đổi thứ tự (bỏ lót trước W1) làm xuyên tăng lên, nên thứ tự là bắt buộc.
- **Số đo xuyên:** số ô 2° × 3 mm có áo bó nằm ngoài áo khoác quá 0,8 mm, mỗi khung. Trước khi sửa, trung bình 34–548 tùy clip.

  | Clip | Sau J2 → W1 → L1 (trung bình / p90 / lớn nhất) |
  |---|---|
  | Đứng yên | 9 / 11 / 15 |
  | Đi bộ | 10 / 13 / 16 |
  | Vẫy (P3d) | 9 / 14 / 19 |
  | Suy nghĩ (P3d) | 16 / 24 / 34 |

  Ở các khung phiên lead đã xem, phần còn lại không thấy bằng mắt.
- **T2, tay áo:** màu loang ở tay áo có sẵn trong ảnh màu 4K gốc của Tripo, không phải lỗi lưới. Huy hiệu tràn viền và sọc lượn sóng là hình vẽ sai.
  - Làm sắc mép màu xanh và hồng.
  - Vẽ lại huy hiệu và sọc bằng hình sạch, trên mặt trải phẳng quanh trục tay. Đo kích thước hình gốc trước khi vẽ.
  - Đổi 42 456 điểm ảnh 4K ở tay trái, 21 339 ở tay phải.

### 2.5. Miệng (M1)

- Phóng to lưới miệng quanh tâm, theo mặt phẳng của mặt, giữ khoảng hở với da như cũ. Đổi cả 10 dáng miệng.
- 3 mức: ×1,2, ×1,35, ×1,5. Bản dựng mặc định dùng ×1,35.
- Miệng khép rộng 13,5 mm (0,39 bề rộng mắt). Ở ×1,35 rộng 18,2 mm (0,52 mắt), khoảng 30 px ở cỡ app.

### 2.6. Mắt và mí (V4b, L11, E1–E4)

Đây là phần tốn công nhất. Tripo sinh một tượng mắt mở, **không có hình khối mí**. Mí nhắm là các tấm phủ có vẽ màu da, đặt trước mắt.

| Bước | Ai làm | Kết quả |
|---|---|---|
| V4b | Tác nhân API | Tô vùng mắt bị mí che theo lớp gần nhất (da hoặc tóc). Ảnh mí 2048×1024, thêm 6 MiB GPU. Nhìn thẳng tốt hơn; ở 35° lộ thanh da chìa ra ngoài mặt |
| L11 | Tác nhân API | Áp tấm mí sát mặt, cách 0,3 mm. Khoảng hở từ tối đa 66 mm xuống P95 ≤ 1,5 mm |
| L12 | Tác nhân API | **Không đạt**: vệt lông mi tối nhiều hơn L11 |
| E1 | Tác nhân API | Mí khép nửa có đường lông mi; cười còn hở khoảng 24 % mắt; bậc sáng ở mép mí giảm từ 17–20 xuống 5–12 mức |
| E2, E3 | Tác nhân API | Dọn mắt phía xa (+25…+45°). Điểm tối ở mắt xa giảm từ 89 / 112 / 123 xuống 36 / 40 / 47 |
| E4 | Phiên lead | Mảnh phủ chiếu thẳng theo mặt, hai mặt. Vá một lỗ thật ở lớp mặt (7,8 × 6,8 mm, đuôi mắt phải) bằng một nắp da 972 tam giác, **luôn hiện** |

- Nắp da phải luôn hiện. Bản thử chỉ hiện nắp khi nhắm mắt thì thái dương nhấp nháy mỗi lần chớp.
- E4 kiểm bằng video 240 khung, xem cứ 2 khung 1, nhìn thẳng và 35°: không nhấp nháy, không mảng tối.

### 2.7. Tai nghe (H1)

- Tai nghe trong ảnh màu gốc có vệt xanh mảnh, dải xanh nhạt, và mảnh trắng lạc sang tóc.
- Tách tai nghe khỏi tóc trên lưới, rồi sửa màu theo trọng số mềm: tô vệt bằng màu sạch lân cận, làm trắng phần xanh nhạt, trả mảnh trắng ngoài vành về màu tóc.
- Đổi 47 774 điểm vệt và 35 959 điểm trắng lạc (ảnh 4K).
- Đã thử dựng vòng tai nghe bằng hình học: làm trắng cả tóc, nên bỏ.

### 2.8. Clip chuyển động (P3a–P3d)

- **P3a, chuyển động viết bằng hàm toán: bị loại.** Số đo đều tốt (0 khung xuyên đầu, chân trượt tối đa 0,85 mm mỗi khung), nhưng chủ dự án xem video và chê "cực tệ": think đứng yên, wave bẻ ngược tay, walk như con rối, idle như bị gió thổi. Phiên lead xem lại từng khung và xác nhận cả bốn.
- **P3b, Mixamo: đạt.** 4 clip (idle, walk, wave, think) dựng lại từ 4 file Mixamo app đang dùng.
  - 50 xương (có cổ, đầu, 30 xương ngón), có dịch chuyển hông, 30 khung/s.
  - Dựng lại đúng gốc (0,0° ở mọi đoạn tay, chân, ngón), rồi chỉ dọn lỗi thật: đẩy tay ra cho khỏi xuyên váy.
- **P3c, P3d:** sửa theo góp ý của chủ dự án. Vẫy: tay kia ra sau hông, hai tay buông sát người. Suy nghĩ: khuỷu hạ sát thân, nắm tay lên cằm, cẳng tay không xuyên ngực.
- File clip nằm ngoài repo (`~/Documents/project/nhan-vat-hoan-thien/clips-v2/`), vì làm từ Mixamo.
- PR #269 bỏ 6 file Mixamo FBX khỏi repo công khai (đang mở).

### 2.9. Bản dựng cuối, trang xem, chi phí

- **Bản dựng cuối:** một script `bellatrix-0.2.0/ASM/build-final.sh` chạy lần lượt: khung xương → J2 → W1 → L1 → T2 → miệng → V4b → E4 → H1.
  - File `bellatrix-0.2.0-final.vrm` (miệng ×1,35), 11 938 392 byte. Có thêm hai bản miệng ×1,2 và ×1,5 từ cùng script.
  - Hai bản dựng trước đó, cùng sáng 11/12, đã chạy hai lần và ra file trùng từng byte. Bản cuối chưa được chạy lại để kiểm điều này.
- **Trang xem** `nhan-vat-hoan-thien/xem/index.html`, chạy cục bộ ở 127.0.0.1:8790: xem bản 0.2.0 dưới đèn T1 cạnh bản 0.1.0, phát 4 clip, đổi biểu cảm và góc nhìn.
- **Tác nhân API:** chạy bằng Agent SDK trong sandbox (không mạng, chỉ ghi trong thư mục làm, không thấy khóa API), có trần tiền và trần lượt mỗi lần chạy. Blender sập trong sandbox khi dò GPU Metal, nên Blender và trình duyệt chụp ảnh chạy ngoài sandbox qua hai tệp bọc không mang khóa.
- **Chi phí API, theo số SDK báo:** tổng 88,09 US$.

  | Bước | US$ | Bước | US$ |
  |---|---|---|---|
  | Chạy thử | 0,47 | L12 (không đạt) | 6,01 |
  | B0 | 4,06 | M1 | 2,31 |
  | C0 | 3,39 | P3c | 4,75 |
  | P3a (bị loại) | 7,49 | J1 (không đạt) | 6,24 |
  | T1 | 3,33 | E1 | 7,35 |
  | B8 (không áp) | 4,25 | P3d | 3,24 |
  | B4B5 | 11,22 | E2 | 2,17 |
  | V4 | 5,88 | E3 | 2,89 |
  | V4b | 3,51 | P3b | 4,61 |
  | L11 | 4,89 | | |

  Khoảng 24 US$ (P3a, J1, L12, B8) cho kết quả không dùng. J2/W1/L1, T2, E4 và H1 do phiên lead tự làm, không tốn tiền API.

## 3. Chưa làm hoặc chưa đạt

### 3.1. Đưa vào app

- **Bellatrix 0.2.0 chưa vào app.** Chủ dự án chưa chọn nó là hình mặc định của Lyra trên cốc hay là một nhân vật để chọn.
- **Đèn PBR trong app [THIẾU].** App hiện vẽ VRM bằng đèn cho MToon (PR #266, đang mở, chỉnh đèn này). Dưới đèn đó file V4 tối hơn khoảng 40 mức. Cần một bộ đèn PBR theo thông số T1, chọn theo vật liệu của thân.
- **Clip trong app chỉ dùng 18 xương [MỘT PHẦN].**
  - `liva-ui/src/composables/mixamoRetarget.ts#CONTROLLED_BONES` gồm chân, vai, tay, bàn tay, hông và ba đốt sống. Không có ngón, cổ và đầu: cổ và đầu cố tình để lớp nhìn theo và nghiêng đầu điều khiển.
  - `liva-ui/src/composables/vrmaClipLoader.ts#vrmAnimationClipToRetargetedClip` chỉ đọc track `.quaternion`, nên bỏ dịch chuyển hông. Thiếu dịch chuyển hông thì clip đi bộ P3b lơ lửng 84 mm.
  - Vậy clip P3b–P3d mới hiện đủ khi sửa app: đọc dịch chuyển hông, phát 30 xương ngón, và quyết cách phát cổ và đầu.
- **Chưa đo trên Pi 5.** Mốc so sánh duy nhất: Lyra 0.3.1 (MToon, ảnh 2K, 116 522 tam giác) đạt p50 46 FPS trên Pi 5 (PR #265). Chi phí của PBR và đèn môi trường trên GPU của Pi 5 chưa biết.

### 3.2. Clip

- **24 clip còn lại chưa làm.** Cần chủ dự án tải 24 file FBX từ Mixamo bằng tài khoản Adobe. Danh sách tên gợi ý ở báo cáo P3b. Clip có hai tay chạm nhau (vỗ tay, chống hông) có thể phải chỉnh tay.
- **5 clip cử động đầu** (gật, lắc, nhìn quanh, buồn ngủ, lắng nghe) phụ thuộc quyết định cổ và đầu ở mục 3.1.
- Clip suy nghĩ đi vào dáng nghĩ rồi về dáng đứng trong 4,2 s. Muốn giữ dáng nghĩ lâu thì app phải dừng ở giữa clip.

### 3.3. Lỗi nhìn thấy còn lại

Ở cỡ app không thấy các lỗi này; chỉ thấy khi phóng to khoảng 3 lần.

| Chỗ | Lỗi | Nguyên nhân đã biết |
|---|---|---|
| Đuôi mí mắt xa | Khía chữ V | Một sợi tóc vắt qua; tóc cũng vắt qua mắt mở, nên để nguyên |
| Đầu mí phía ngoài | Hai vạch nhạt mảnh trong khối tối | Mảnh mí chép từ lớp mặt (tam giác 49986, 49988) |
| Chỗ vá lỗ đuôi mắt phải | Màu phẳng hơn da xung quanh | Nắp da E4 |
| Huy hiệu tay áo | Răng cưa ở mép khung | Ảnh pháp tuyến của Tripo vẫn mang gờ khung cũ; chưa sửa ảnh pháp tuyến |
| Tai nghe | Vài mảnh trắng của cổ áo sát chụp tai; một chấm xanh ở vành trái | Chưa xử lý |
| Nách áo bó | Lỗ kim, tổng 61 px trên 216 góc | Có từ lưới gốc |
| Dáng nắm tay, chỉ tay | Ngón lấn nhau tới 4,8 mm; màng ngón cái giãn tới 2,9 lần | Cần shape chỉnh hoặc xương màng |

### 3.4. Mắt không đảo được

- Tròng mắt vẽ thẳng lên da mặt, và 4 biểu cảm `lookUp/Down/Left/Right` để trống. Vì vậy mắt không đảo được.
- Điểm nhìn `lookAt` của bản gốc đặt sai (ngang cổ, sau đầu), nhưng hiện không ảnh hưởng gì, vì mắt không đảo.

### 3.5. Phạm vi chưa đụng

- 20 nhân vật còn lại giữ nguyên như bản cũ. Bellatrix là nhân vật thử đầu tiên.
- Lyra 0.7.0 và đường "thân gốc mặc đồ" (mục 4.2) chưa bắt đầu.
- 6 file Mixamo vẫn còn trong lịch sử git và trên các nhánh cũ. Muốn xóa hẳn phải viết lại lịch sử; việc đó do chủ dự án quyết.

## 4. Cần nghiên cứu thêm

### 4.1. Dựng lại đầu theo cách của Tripo, có mí thật

- **Vấn đề:** cách vẽ mí (E1–E4) tốn nhiều công nhất mà vẫn chỉ "gần sạch", vì không có hình khối mí.
- **Hướng thử**, theo hai bài hướng dẫn của Tripo (đọc ngày 11/12, chưa thử):
  - dựng đầu riêng, không tóc, bằng Smart Mesh P2 (lưới tứ giác, 500–25 000 mặt), mỗi lần 4 bản rồi chọn;
  - trong Blender: xóa mắt Tripo sinh ra, dựng lại vòng cạnh quanh mắt và miệng, làm morph chớp mắt và biểu cảm, rồi xuất VRM.
- Blender MCP đã nối được với Blender 5.2.1 LTS trên máy làm (kiểm 11/12), nên phiên Claude Code điều khiển Blender được mà không tốn tiền API.
- **Cần trả lời:**
  - lưới tứ giác P2 có cho vòng cạnh quanh mắt đủ sạch để làm morph không;
  - ghép đầu mới vào thân 0.2.0 thế nào (đường nối ở cổ, trọng số, màu da khớp);
  - tốn bao nhiêu credit Tripo (chưa tra).
- Bài của Tripo dùng kết xuất ngoại tuyến cho video và có cách "đổi cả cái đầu theo biểu cảm". Cả hai không dùng được cho VRM vẽ thời gian thực.

### 4.2. Thân gốc và quần áo rời

- **Vấn đề:** thân và áo dính nhau, nên J2/W1/L1 chỉ vá được cho một bộ đồ, không thay đồ được.
- **Hướng:** một thân làm kỹ một lần; mỗi bộ đồ là lưới riêng; bỏ phần thân nằm dưới đồ; khớp trọng số đồ theo thân (`13-de-xuat-avatar-trang-phuc-va-loi-hoat-anh.md`, mục 2).
- **Cần trả lời:** Tripo dựng thân không đồ và từng bộ đồ riêng tốt đến đâu; khớp trọng số đồ tự động được không; mỗi tổ hợp tốn bao nhiêu trên Pi 5.

### 4.3. Dựng từ nhiều góc (multiview)

- Bellatrix dựng từ một ảnh, nên Tripo phải đoán hai bên, sau lưng và đỉnh đầu. Các lỗi đã sửa tay (H1, E2/E3, J2/W1/L1) đều ở những chỗ ảnh thẳng không thấy rõ.
- Tripo có công cụ dựng từ 2–4 ảnh chiếu thẳng, và công cụ sinh tờ 4 góc từ một ảnh. Có tùy chọn tách sẵn từng phần, nhưng lưới tách ra không có màu.
- **Cần trả lời:** chất lượng thật so với dựng một ảnh. 4 ảnh lệch nhau thì lưới méo, nên phải kiểm chiều cao giữa các góc (đề xuất lệch dưới 1 %).

### 4.4. Hiệu năng PBR trên Pi 5

- Chưa biết chi phí của vật liệu PBR, đèn môi trường và MSAA trên GPU của Pi 5, và thời gian nạp ảnh.
- **Cần đo:** FPS p50/p10 và nhiệt độ như phép đo Lyra 0.3.1, với Bellatrix 0.2.0 dưới đèn T1.
- **Nếu không đạt, cần so:** nén ảnh GPU (KTX2), bỏ MSAA, hoặc bản lai (vải PBR, da MToon).

### 4.5. Điều khoản Mixamo

- Phiên lead đã đọc trang hỏi đáp của Adobe: được dùng chuyển động Mixamo miễn phí bản quyền trong sản phẩm. Theo một bài hỏi đáp do cộng đồng viết (không phải văn bản điều khoản), không được phát tán file chuyển động rời. Đây không phải ý kiến pháp lý.
- **Cần trả lời:** đóng gói file `.vrma` làm từ Mixamo vào bản cài app hoặc ảnh thẻ nhớ Pi có được coi là "nhúng trong sản phẩm" không; và cách phát hành (gói tài sản riêng tư, nạp lúc build).

### 4.6. Quyền dùng mô hình Tripo

- Chưa kiểm điều khoản Tripo cho gói đang dùng: mô hình dựng ra có được đưa vào repo công khai hoặc phát hành trong app không. Vì vậy chưa đưa file nào vào repo.

### 4.7. Sửa ảnh pháp tuyến và dáng tay

- **Ảnh pháp tuyến:** tạo lại vùng huy hiệu từ ảnh màu đã vẽ lại, hoặc nướng lại từ lưới. Chưa thử cách nào.
- **Dáng tay:** shape chỉnh theo góc khớp, hoặc xương màng ngón cái. Chưa thử cách nào.

### 4.8. Cách kiểm chuyển động

- P3a cho thấy số đo (xuyên, trượt chân, khép vòng lặp) đều đạt mà clip vẫn trông tệ.
- Hiện tại quy tắc là bắt buộc xem video ở tốc độ thật, cứ 2 khung xem 1, cả mặt trước và góc 3/4, trước khi gửi.
- **Cần trả lời:** có chỉ số tự động nào bắt được chuyển động "không giống người" (ví dụ so với chuyển động quay thật) để bớt phụ thuộc vào mắt người không.

## 5. Câu hỏi đang chờ chủ dự án

Các câu đánh số theo bảng câu hỏi trong `~/Documents/project/lyra-hoan-thien/README.md`.

| # | Câu hỏi |
|---|---|
| 20 | Bellatrix 0.2.0 thành hình mặc định của Lyra trên cốc, hay là một nhân vật để chọn |
| 22 | 5 clip cử động đầu: sửa app cho clip điều khiển cổ và đầu, hay để clip chỉ cử động thân trên |
| 24 | Làm tiếp 24 clip từ Mixamo (cần chủ dự án tải file) |
| 25 | Sửa app cho clip mới (dịch chuyển hông, 30 xương ngón, cổ và đầu) và đèn PBR |
| 27 | Chốt mức miệng (bản dựng đang dùng ×1,35) |
| 28 | Làm đường thân gốc và quần áo rời trước 29/12, hay sau mốc 1 |
| 30 | Thử dựng lại đầu theo cách của Tripo (mục 4.1) sau mốc 1 |

## Liên quan

- [13-de-xuat-avatar-trang-phuc-va-loi-hoat-anh.md](./13-de-xuat-avatar-trang-phuc-va-loi-hoat-anh.md) — cấu trúc bộ VRM hiện tại, đề xuất thay trang phục, lỗi hoạt ảnh đã biết
- [14-de-xuat-backlog-lyra.md](./14-de-xuat-backlog-lyra.md) — đề xuất backlog Lyra
- [01-lo-trinh.md](./01-lo-trinh.md) — việc còn mở
- [../02-thanh-phan/08-liva-ui.md](../02-thanh-phan/08-liva-ui.md) — giao diện Vue, nơi nạp VRM và clip
