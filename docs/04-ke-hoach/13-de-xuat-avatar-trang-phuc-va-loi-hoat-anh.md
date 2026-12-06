---
title: "Đề xuất: avatar thay được trang phục, và nghiên cứu lỗi mô hình và hoạt ảnh"
updated: 2026-12-06
commit: a835ece4
status: living
covers:
  - liva-ui/src/composables/mixamoRetarget.ts
  - liva-ui/src/composables/mixamoClipLoader.ts
  - liva-ui/src/composables/vrmaClipLoader.ts
  - liva-ui/src/composables/useAvatarAnimation.ts
  - liva-ui/src/composables/footPlantIK.ts
  - liva-ui/src/composables/fixedLocomotionStep.ts
  - liva-ui/src/workers/avatarWorker.ts
---

# Đề xuất: avatar thay được trang phục, và nghiên cứu lỗi mô hình và hoạt ảnh

Tài liệu này có ba phần:

- Mục 1 ghi cấu trúc hiện tại của bộ mô hình VRM.
- Mục 2 trả lời câu hỏi của chủ dự án ngày 05/12/2026: có dựng lại được mô hình 3D để thay quần áo và dùng lại thân người không.
- Mục 3 và 4 gom các lỗi mô hình, di chuyển và hoạt ảnh đã biết, kèm một prompt để giao việc nghiên cứu và sửa.

Cả hai phần đều là **đề xuất**, chưa vào [lộ trình](./01-lo-trinh.md). Mục 2 đi ngược quyết định ngày 02/12/2026 "21 nhân vật 3D là đủ, không dựng nhân vật mới", nên chỉ làm khi chủ dự án đồng ý.

**Nguồn và giới hạn.**

- Mã LIVA đối chiếu ở `origin/main` `a835ece4`.
- Số đo mô hình ở mục 1 lấy ngày 05/12/2026 trên máy Mac làm việc. Cách đo là đọc phần JSON của file `.vrm` (glTF nhị phân): đếm lưới, đỉnh, tam giác, xương humanoid, spring bone và expression. Mô hình chưa được nạp vào `liva-ui` trong đợt đo này.
- Mô hình và clip nằm **ngoài repo**, trong thư mục tài sản `~/Documents/project/LIVA-assets/3d/` (chưa commit vào đâu). Trong repo, `.gitignore` loại `*.vrm`. `liva-ui/public/models/vrm/Liva.vrm` là bản chép của `lyra/lyra.vrm`: hai file trùng sha256 `ab9c9488…`. 21 file `<Tên>.vrm` còn lại là liên kết mềm tới `LIVA-assets/3d/characters/<tên>/<tên>.vrm`. Vì vậy máy khác clone repo sẽ không có mô hình nào.
- Những câu dẫn từ README trong `LIVA-assets/3d/` là lời của README đó; đợt này không đo lại.

## 1. Hiện trạng bộ mô hình (đo 05/12/2026)

| Thuộc tính | Giá trị đo được |
|---|---|
| Số file | 22 VRM: 21 nhân vật cộng `Liva.vrm` (Lyra 0.3.1) |
| Định dạng | VRM 1.0 (`VRMC_vrm`), xuất bằng "VRM Add-on for Blender"; mỗi file khoảng 10–12,7 MB |
| Lưới | 3 lưới: `Body` gộp **thân, tóc và quần áo làm một** (khoảng 100 000 tam giác, một texture `<tên>_basecolor_2k.png` và một `_normal_2k.png`); `FaceEyes` (6 primitive lớp mí phủ, dùng `eyelids_atlas`); `FaceMouth` (225 đỉnh, 10 morph target) |
| Tổng tam giác | khoảng 116 000–124 000 mỗi mô hình |
| Topology | Khác nhau giữa các nhân vật: số đỉnh `Body` là 61 644 (Liva), 61 368 (Bellatrix), 59 990 (Taygeta) |
| Xương humanoid | 20 xương; **không có** `leftToes`/`rightToes`, `leftEye`/`rightEye`, `jaw`, không có xương ngón tay |
| Spring bone | Khác nhau theo mô hình: Liva 10 spring, 42 khớp, 13 collider, 62 khớp skin; Bellatrix 5 spring, 15 khớp, 8 collider, 35 khớp skin |
| Expression | 18 preset: `aa ih ee oh ou`, `blink blinkLeft blinkRight`, `happy angry sad relaxed surprised neutral`, `lookUp/Down/Left/Right`. Liva có thêm 3 expression tự đặt `rimListen rimThink rimSpeak` |
| Tư thế nghỉ | Khác nhau giữa các mô hình. Ví dụ, quaternion `leftUpperArm` là `[0,0004, 0,0043, −0,0903, 0,9959]` ở Liva (gần T-pose) và `[−0,2813, −0,0148, −0,0502, 0,9582]` ở Bellatrix |

Các nhân vật được dựng bằng dây chuyền Tripo GLB → VRM 1.0 (`LIVA-assets/3d/tools/auto_build.sh`, các bước `stage_a` đến `stage_f`). Tripo sinh ra **một khối lưới liền**, rồi dây chuyền tự gắn xương, chia trọng số, dựng mắt, miệng và tóc. Lyra casual và Lyra winter là hai mô hình riêng hoàn chỉnh, không phải Lyra thay đồ.

## 2. Thay trang phục để dùng lại mô hình

### 2.1 Vì sao bộ hiện tại không thay đồ được

- **Quần áo dính liền vào thân.** Quần áo nằm chung lưới `Body` và chung một texture với da và tóc. Không có ranh giới lưới để tách áo ra.
- **Không có thân người dưới lớp áo.** Tripo chỉ sinh bề mặt nhìn thấy được. Cắt áo đi thì lộ ra một lỗ, không có da bên dưới.
- **Mỗi nhân vật một topology.** Số đỉnh và cách chia lưới khác nhau, nên một bộ áo không ôm được thân của nhân vật khác.
- **Spring bone gắn với mô hình.** Tóc, váy và collider được đặt riêng cho từng mô hình. Clip không mang chúng theo (`LIVA-assets/3d/animations/README.md`, mục "Phần nào dùng chung").

Kết luận: với 22 file hiện có, không thay áo được mà không dựng lại.

### 2.2 Các phương án

| Phương án | Làm gì | Được gì | Mất gì |
|---|---|---|---|
| **A. Biến thể texture** | Tô lại `basecolor` (đổi màu, hoạ tiết) trên cùng lưới | Rẻ; giữ nguyên xương, trọng số, spring | Dáng áo không đổi: không biến váy thành quần, không thêm áo khoác |
| **B. Dựng lại dạng mô-đun** | Một thân gốc có đủ da, cộng các lưới quần áo riêng gắn vào **cùng bộ xương**. Lúc chạy, three-vrm gắn lưới áo vào xương theo tên xương | Thay đồ thật; dùng lại thân, mặt, tóc, clip; thêm đồ mới không phải dựng lại người | Phải dựng lại từ đầu; nhiều rủi ro (mục 2.3) |
| **C. Giữ cách hiện tại** | Mỗi bộ đồ là một mô hình riêng hoàn chỉnh, như Lyra casual và Lyra winter | Không tốn thêm công; dây chuyền đã chạy | Mỗi bộ đồ tốn một lượt Tripo và mọi bước chỉnh tay của một nhân vật mới |

Phương án B cần các bước:

1. Dựng thân gốc có da đầy đủ, chỉ mặc đồ lót, với topology cố định.
2. Tách quần áo: dùng phân đoạn của Tripo (`segment`) hoặc dựng áo riêng trong Blender, rồi chuyển trọng số từ thân sang áo (data transfer).
3. Xuất thân và từng bộ áo thành file riêng, cùng tên xương.
4. Trong `liva-ui`, nạp thân bằng `VRMLoaderPlugin`, nạp áo bằng `GLTFLoader`, rồi gắn từng `SkinnedMesh` của áo vào skeleton của thân theo tên xương. `liva-ui/src/workers/avatarWorker.ts#loadVRMModel` hiện chỉ nạp một file, nên phải sửa cả đường worker lẫn đường dự phòng `use3DModel.ts`.

### 2.3 Rủi ro của phương án B

- **Áo xuyên da** khi cử động mạnh (`run`, `jump`, `cheer`), nhất là ở vai, nách và háng. Cách giảm thông dụng: ẩn phần da nằm dưới áo bằng mask theo từng bộ áo.
- **Trọng số áo kém.** Theo `LIVA-assets/3d/characters/README.md`, dây chuyền tự động đã gặp lỗi "tay bẹt thành tấm", áo khoác phồng, giáp vai và bone heat thất bại khi dựng 12–18 nhân vật. Quần áo rời sẽ nhân số chỗ dễ hỏng lên.
- **Spring bone theo bộ áo.** Váy, áo khoác dài và mũ cần spring và collider riêng. Lyra đã thử spring cho váy và gặp lỗi khớp váy "xuyên hầm" khi nhảy (`LIVA-assets/3d/lyra/README.md`, mục "Việc còn lại").
- **Số tam giác.** Thân gốc cộng áo có thể vượt mức khoảng 120 000 hiện nay. U33 đòi khoảng khung p99 < 33 ms, mà lần đo gần nhất đã là 33,4 ms ([lộ trình](./01-lo-trinh.md), hàng U33).
- **Credit Tripo.** Mỗi lượt dựng khoảng 60 credit; số dư 1 700 (`LIVA-assets/3d/characters/README.md`). Phân đoạn và gắn xương lại có thể tốn thêm.

### 2.4 Ước tính công sức (**ước tính, chưa đo**)

- Thí điểm trên Lyra (một thân gốc và hai bộ đồ): khoảng 1–2 tuần cho phần 3D, cộng vài ngày cho phần nạp nhiều lưới trong `liva-ui`.
- Con số này dựa trên khối lượng các bước ở mục 2.2, chưa có lần chạy nào để đối chiếu. Phải đo lại sau thí điểm.

### 2.5 Điều kiện nghiệm thu nếu làm thí điểm

- Thân gốc Lyra và ít nhất hai bộ đồ nạp được cả trong worker lẫn đường dự phòng `use3DModel.ts`; đổi đồ không phải nạp lại thân.
- Chạy đủ 28 clip trên trang thử `LIVA-assets/3d/animations/test/anim.html` mà không có chỗ xuyên da nhìn thấy được ở góc trước, nghiêng 3/4 và sau. Bằng chứng là ảnh GIF đặt cạnh nhau.
- Tổng tam giác của thân và một bộ đồ không vượt mô hình Lyra hiện tại (đo bằng cách đọc glTF như mục 1).
- Khoảng khung p99 không tệ hơn Lyra hiện tại trên cùng máy và cùng lộ trình đo của U33.

### 2.6 Việc cần chủ dự án quyết

1. Có mở lại quyết định ngày 02/12/2026 cho riêng thí điểm phương án B trên Lyra không?
2. Nếu không: chọn phương án A (biến thể màu) hay giữ C?

## 3. Lỗi mô hình, di chuyển và hoạt ảnh đã biết

Bảng dưới gom những gì đã có bằng chứng trong repo hoặc trong README tài sản. Chủ dự án báo "di chuyển lỗi, hoạt ảnh lỗi, mô hình lỗi" nhưng chưa mô tả triệu chứng cụ thể. Vì vậy bước đầu của prompt ở mục 4 là ghi lại triệu chứng.

| # | Nhóm | Triệu chứng hoặc khoảng trống | Bằng chứng | Trạng thái |
|---|---|---|---|---|
| A1 | Di chuyển | Locomotion chưa đạt ngưỡng U33: khoảng khung `p99 = 33,4 ms` (cần < 33), chân trụ trượt `p95 = 4,884 px` (cần < 2 px/khung) | Hàng U33 trong [lộ trình](./01-lo-trinh.md); `test_runs/liva-dell_D39_report.md` trên hub | Mở; chưa có phép đo đủ 20 giây trên máy chuẩn và chưa kiểm vị trí kết thúc ở 30/60/120 Hz |
| A2 | Hoạt ảnh | Lúc chạy, 6 trạng thái vẫn dùng 6 clip Mixamo `.fbx`, retarget khi nạp. 28 clip VRMA có trong `liva-ui/public/animations/vrma/` nhưng chưa trạng thái nào trỏ tới | `liva-ui/src/composables/mixamoClipLoader.ts#DEFAULT_MIXAMO_CLIP_PATHS` chỉ chứa đường `.fbx`; trên trang thử, VRMA `walk` trượt ≤ 0,42 cm (`LIVA-assets/3d/animations/README.md`) | Mở; chưa so sánh hai bộ clip trong widget |
| A3 | Hoạt ảnh | Clip không điều khiển `neck` và `head`, nên clip dựa vào đầu (`nod`, `head_shake`, `listen`, `think`, `sleepy`, `bow`) sẽ mất phần đầu | `liva-ui/src/composables/mixamoRetarget.ts#CONTROLLED_BONES` (18 xương, không có `neck`/`head`) | Thiết kế có chủ ý (đầu do lớp thủ tục điều khiển); cần quyết khi nối VRMA |
| A4 | Hoạt ảnh | Tư thế nghỉ khác nhau giữa các mô hình (mục 1). Trước PR #63, clip Mixamo retarget theo tư thế đang chạy, nên cánh tay xoay 141° thay vì 75° và bàn tay úp phẳng khi chạy | `LIVA-assets/3d/characters/README.md`; đã sửa ở PR #63 (`lead/avatar-hand-clips`, đã vào `main`) và U32 (`liva-ui/src/workers/avatarWorker.ts#resetUpperBodyRestPose`) | Đã sửa trên Lyra; **chưa kiểm** trên đủ 21 mô hình có tư thế nghỉ khác |
| A5 | Hoạt ảnh | Tư thế tay của lớp thủ tục là hằng số chung (`ARM_DOWN_LEFT = −1,22`) cho mọi mô hình | `liva-ui/src/composables/useAvatarAnimation.ts#ARM_DOWN_LEFT` | Cần kiểm trên mô hình vai rộng hoặc áo dày, nơi tay có thể xuyên thân |
| M1 | Mô hình | Trọng số tự động của lưới Tripo: "tay bẹt thành tấm", áo khoác phồng, giáp vai, bone heat thất bại | `LIVA-assets/3d/characters/README.md`, `LIVA-assets/3d/tools/README.md` | Dây chuyền đã vá ngày 02/12/2026; Deneb, Lyra casual và Lyra winter được dựng lại nhưng vẫn theo luật trọng số cũ (không có `config.json`); chưa có phép kiểm tự động cho cả 21 mô hình |
| M2 | Mô hình | Váy Lyra không có vật lý; thử spring thì khớp váy "xuyên hầm" khi nhảy | `LIVA-assets/3d/lyra/README.md`, mục "Việc còn lại" | Mở |
| M3 | Mô hình | Không có xương ngón tay (ngón dính liền), xương mắt và xương hàm. Mắt nhìn theo chỉ bằng texture | Mục 1; `LIVA-assets/3d/lyra/README.md` | Mở; giới hạn của lưới Tripo |
| M4 | Mô hình | Lông mày Lyra nằm dưới tóc mái nên không cử động được; mắt `sad` và `angry` gần giống nhau | `LIVA-assets/3d/lyra/README.md` | Mở |
| M5 | Mặt | Mặt méo khi đổi biểu cảm, do mí mắt ở trọng số lẻ | `LIVA-assets/3d/characters/README.md`: đã vá cả 21 VRM và Lyra ngày 02/12/2026 (mí bật/tắt, cảm xúc chặn chớp mắt, `tools/patch_lid_binary.py`) | Đã sửa trong file mô hình; chưa kiểm lại trong widget sau khi vá |
| M6 | Mô hình | Spring bone khác nhau giữa các mô hình (5–10 spring); tóc mái không có spring từ bản dây chuyền 0.1.1 | Mục 1; `LIVA-assets/3d/tools/README.md` | Cần kiểm tóc xuyên đầu hoặc vai trên các clip mạnh |
| R1 | Nạp | Worker chỉ có đường nạp VRM; mô hình FBX khi worker chạy sẽ nạp hỏng; mô hình mặc định không có trong repo và không có dự phòng | [liva-ui, mục 4.1, 4.2 và 8](../02-thanh-phan/08-liva-ui.md) | Mở |

## 4. Prompt nghiên cứu và sửa lỗi

Prompt dưới đây dùng để giao việc cho một agent (Claude Code, hoặc máy liva-mac qua hub). Nó tự đứng được, không cần đọc cuộc trò chuyện. Chỗ trong ngoặc vuông là để chủ dự án điền trước khi giao.

```text
NHIỆM VỤ: Nghiên cứu và đề xuất cách sửa lỗi mô hình 3D, di chuyển và hoạt ảnh của avatar LIVA (Lyra)

BỐI CẢNH
- Repo LIVA (Vue 3 + three.js + @pixiv/three-vrm trong liva-ui). Avatar vẽ trong Web Worker
  (liva-ui/src/workers/avatarWorker.ts, OffscreenCanvas); nếu không có worker thì vẽ trên luồng
  chính bằng liva-ui/src/composables/use3DModel.ts.
- Mô hình: 22 file VRM 1.0 nằm NGOÀI repo, ở ~/Documents/project/LIVA-assets/3d/
  (lyra/lyra.vrm là avatar chính, characters/<tên>/<tên>.vrm là 21 nhân vật). Liva.vrm trong
  liva-ui/public/models/vrm/ là bản chép của lyra.vrm, 21 file còn lại là liên kết mềm.
  Mỗi mô hình: một lưới Body gộp thân + tóc + áo (khoảng 100 000 tam giác, lưới Tripo tự gắn xương),
  20 xương humanoid (không có ngón, mắt, hàm, ngón chân), spring bone khác nhau từng mô hình,
  tư thế nghỉ khác nhau từng mô hình.
- Hoạt ảnh: 6 clip Mixamo .fbx (liva-ui/public/animations/mixamo/) đang dùng lúc chạy, retarget
  qua liva-ui/src/composables/mixamoRetarget.ts (CONTROLLED_BONES, 18 xương, không có neck/head);
  28 clip .vrma (liva-ui/public/animations/vrma/) có loader (vrmaClipLoader.ts) nhưng chưa trạng
  thái nào trỏ tới. Lớp thủ tục, blendspace, foot-plant IK và bước cố định 120 Hz nằm trong
  useAvatarAnimation.ts, footPlantIK.ts, fixedLocomotionStep.ts.
- Danh sách lỗi đã biết A1–A5, M1–M6, R1: docs/04-ke-hoach/13-de-xuat-avatar-trang-phuc-va-loi-hoat-anh.md
  mục 3. Đọc nó trước tiên, cùng docs/02-thanh-phan/08-liva-ui.md mục 4 và 8,
  hàng U33 trong docs/04-ke-hoach/01-lo-trinh.md, và các README trong LIVA-assets/3d/
  (animations/README.md có trang thử anim.html với anim.measure, anim.slip, anim.exprSheet).
- Triệu chứng chủ dự án thấy: [điền: ví dụ "chân trượt khi đi", "tay xuyên áo khi vẫy",
  "giật khi chuyển walk → run", nhân vật nào, clip nào; nếu để trống thì tự ghi lại ở bước 1].

MỤC TIÊU
Với mỗi lỗi: tái hiện, đo, tìm nguyên nhân gốc (do mô hình, do clip, hay do mã liva-ui), đề xuất
cách sửa nhỏ nhất, và viết điều kiện nghiệm thu kiểm được. Chưa sửa mã ở đợt này, trừ khi lỗi nhỏ,
nguyên nhân đã chứng minh và chủ dự án đồng ý.

CÁCH LÀM
1. Ghi lại triệu chứng: chạy widget (npm run dev) và trang thử anim.html; với mỗi triệu chứng
   ghi nhân vật, clip hoặc trạng thái, góc nhìn, và chụp GIF hoặc ảnh. Thử ít nhất Lyra và
   3 nhân vật có tư thế nghỉ hoặc trang phục khác nhau (ví dụ Bellatrix, Zaniah áo khoác dài,
   Deneb váy).
2. Phân loại nguyên nhân bằng thí nghiệm tách biến:
   - cùng clip trên trang thử three-vrm thuần so với trong widget → tách lỗi clip khỏi lỗi mã liva-ui;
   - tắt spring bone (exprSheet springs:false) → tách lỗi lưới khỏi lỗi vật lý;
   - cùng clip trên nhiều mô hình → tách lỗi riêng một mô hình (trọng số, tư thế nghỉ) khỏi lỗi chung;
   - clip Mixamo .fbx so với clip .vrma cùng trạng thái → xem có nên chuyển sang VRMA không;
   - LIVA_FOOT_PLANT bật và tắt, worker và đường dự phòng use3DModel.ts.
3. Đo bằng số, không bằng cảm giác: độ trượt chân (cm hoặc px/khung), góc xương lệch (độ),
   khoảng khung p50/p95/p99, số khung giật khi đổi trạng thái. Ghi máy, trình duyệt, cấu hình đo.
4. Với lỗi do mã: chỉ ra hàm bằng đường dẫn đầy đủ và tên hàm (ví dụ
   liva-ui/src/composables/mixamoRetarget.ts#CONTROLLED_BONES). Trước khi đề xuất sửa một hàm,
   chạy GitNexus impact cho hàm đó (xem CLAUDE.md) và ghi lại các nơi gọi.
5. Với lỗi do mô hình: chỉ ra bước nào của dây chuyền LIVA-assets/3d/tools/ (stage_a … stage_f)
   sinh ra lỗi, và cách sửa trong dây chuyền để mọi mô hình được sửa cùng lúc.

SẢN PHẨM
- Một báo cáo Markdown tiếng Việt. Mỗi lỗi một mục: triệu chứng; cách tái hiện; số đo trước;
  nguyên nhân gốc (có bằng chứng); cách sửa đề xuất; điều kiện nghiệm thu đo được; ước lượng công
  sức (ghi rõ là ước lượng).
- Bảng xếp hạng ưu tiên: lỗi người dùng thấy rõ nhất và sửa rẻ nhất lên đầu.
- Thư mục bằng chứng: GIF/ảnh trước và (nếu có sửa) sau, đặt cạnh nhau.
- Nếu đề xuất chuyển từ Mixamo sang VRMA: bảng so sánh số đo hai bộ clip trên cùng mô hình.

LUẬT
- Không đụng các file avatar đang có thay đổi chưa commit trong thư mục làm việc chính của repo
  (nhánh liva-body: VRMEngine.vue, use3DModel.ts, useAvatarWorkerBridge.ts, avatarWorker.ts,
  utils/avatarEmotionLayer.ts và test của chúng). Làm trong worktree riêng tạo từ origin/main.
- Không commit, push, pull nếu chủ dự án chưa bảo. Không rebase, không force-push.
- Không dựng nhân vật mới, không gọi Tripo, không tiêu credit (quyết định ngày 02/12/2026:
  21 nhân vật là đủ). Sửa mô hình có sẵn bằng Blender và dây chuyền tools/ thì được, nhưng giữ
  bản cũ để so sánh.
- Không bịa số: mọi con số phải đo được hoặc dẫn được nguồn; ước lượng thì ghi "ước lượng".
- Không làm Motion Matching hay PFNN (lộ trình, mục "Không làm"). Không hạ frame rate avatar
  đang hiển thị để tiết kiệm.
- Hỏi trước khi tải thêm gói hoặc file từ mạng.
- Trả lời và viết báo cáo bằng tiếng Việt.

XONG KHI
Mỗi lỗi A1–A5, M1–M6, R1 và mỗi triệu chứng chủ dự án báo đều có một trong ba kết luận có bằng
chứng: "đã tìm ra nguyên nhân + cách sửa + điều kiện nghiệm thu", "không tái hiện được (kèm cách
đã thử)", hoặc "ngoài tầm (kèm lý do)".
```

## 5. Quyết định 06/12/2026

- **Thay trang phục — không làm phương án B, không làm phương án C:** phương án C dựng lại mỗi bộ đồ thành một mô hình mới sẽ sinh ra gương mặt khác (tức tạo thêm nhân vật mới), đi ngược quyết định ngày 02/12/2026 *"21 nhân vật 3D là đủ"*; phương án B tốn nhiều công sức và rủi ro xuyên da/trọng số cao. Hiện không mở việc nào cho hai phương án này.
- **Phương án A (biến thể texture):** chỉ làm khi có nhu cầu cụ thể; hiện chưa mở việc nào.
- **Việc nối tiếp đo và sửa trọng số mô hình (M46):** đã duyệt, chờ máy Mac trở lại để thực hiện vì cần thư mục tài sản `LIVA-assets` trên Mac. Phạm vi cố định:
  - chỉ sửa một file `stage_c_weights.py` trong `LIVA-assets` (lỗi `is_hair` khi thiếu `config.json`);
  - chỉ dựng lại các mô hình bị rò trọng số từ `stage_c` trở đi bằng máy cục bộ — **không gọi Tripo, không tốn credit**, giữ bản `.vrm` cũ làm bản lưu;
  - đo tỉ lệ `%` rò trọng số trước và sau rồi kiểm tra lại trên `anim.html`.

## Liên quan

- [01-lo-trinh.md](./01-lo-trinh.md) — hàng U33 (locomotion), U30 và U32 đã đóng, mục "Không làm"
- [../02-thanh-phan/08-liva-ui.md](../02-thanh-phan/08-liva-ui.md) — engine avatar, worker, hạn chế đã biết
- [11-doi-chieu-nghien-cuu-nguon-thu-hai.md](./11-doi-chieu-nghien-cuu-nguon-thu-hai.md) — tiền lệ đặt prompt nghiên cứu trong tài liệu kế hoạch
- [../README.md](../README.md) — quy ước tài liệu
