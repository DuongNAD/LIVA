---
title: "Nghiên cứu: danh mục kiểm phát hành bản Beta trên Windows"
updated: 2026-12-02
commit: bdf30538
status: living
covers:
  - liva-desktop/src-tauri/tauri.conf.json
  - liva-desktop/src-tauri/build.rs
  - liva-desktop/src-tauri/Cargo.toml
  - liva-desktop/src-tauri/src/lib.rs
  - liva-desktop/src-tauri/src/main.rs
  - scripts/stage-cuda-redist.mjs
  - scripts/stage-vc-runtime.mjs
  - scripts/dll-allowlist.json
  - scripts/models.mjs
  - scripts/check-installer-config.mjs
  - .github/workflows/release.yml
  - data/models-manifest.json
  - liva-native-core/Cargo.toml
  - liva-native-core/src/setup/mod.rs
  - liva-native-core/src/artifact_trust.rs
  - liva-native-core/src/integrations/geolocation.rs
  - liva-native-core/src/wake.rs
  - liva-native-core/src/lib.rs
  - liva-native-core/src/consent.rs
---

# Nghiên cứu: danh mục kiểm phát hành bản Beta trên Windows

Tài liệu này lập **danh mục kiểm** cho việc phát hành bộ cài Lyra (vỏ Tauri v2 nhúng lõi Rust có llama.cpp, ONNX Runtime và CUDA tuỳ chọn) cho người thử Beta trên Windows 10/11. Mỗi mục nói ba điều: nguồn chính thức nói gì, LIVA đang có gì, và nên làm gì. Đề xuất mới mang tên tạm `R6-1`…`R6-10` và **chưa** được thêm vào [lộ trình](./01-lo-trinh.md); phần lớn chúng bổ sung cho hàng U2 ("chạy bộ cài trên máy hoặc VM sạch thật") chứ không thay nó.

**Điểm quan trọng nhất trước khi đọc tiếp.** Đề bài nêu Nghị định 13/2023/NĐ-CP. Theo các nguồn ở [mục 1](#1-nguồn), nghị định này **đã hết hiệu lực từ 01/01/2026**; khung pháp lý hiện hành là Luật Bảo vệ dữ liệu cá nhân số 91/2025/QH15 (hiệu lực 01/01/2026) và Nghị định 356/2025/NĐ-CP hướng dẫn luật đó. [Mục 3.10](#310-dữ-liệu-cá-nhân-theo-luật-việt-nam) vì vậy đối chiếu theo Luật 91/2025/QH15.

**Sửa ngày 02/12/2026 (R7-1 của [đối chiếu nguồn thứ hai](./11-doi-chieu-nghien-cuu-nguon-thu-hai.md)).** Bản 30/11/2026 khuyên không chép DLL VC++ cạnh `.exe`. Ngày 01/12/2026 chủ dự án chọn đúng phương án đó (quyết định QD-VCRT của hub điều phối), dựa trên bảng import đo thật trên Windows, và nó đã vào `main`. Mục 2, 3.2, 3.5, 4 và 6 được viết lại theo quyết định đó; các mục khác giữ nội dung cũ.

**Cách đọc nguồn và giới hạn.** Mọi nguồn ngoài được đọc ngày 30/11/2026 qua công cụ đọc web của phiên làm việc (WebFetch, WebSearch). Công cụ này trả **bản tóm lược do model sinh** cho trang dài, không trả nguyên văn; câu trích và con số dưới đây lấy từ bản tóm lược hoặc từ đoạn trang được trả gần nguyên văn (các trang Microsoft Learn), chưa so từng dòng với bản gốc. Mọi con số của nguồn ngoài là **số của họ** (giá, dung lượng, phiên bản driver), không phải số đo trên Lyra. Phần "LIVA" đối chiếu với code ở `79907642` bằng Grep và đọc trực tiếp, rồi đối chiếu lại toàn bộ mục 2 ở `bdf30538` (02/12/2026). Ngoài các lần chạy `release.yml` trên runner Windows của CI (mục 3.2), **chưa có gì trong tài liệu này được chạy trên Windows**. Quyết định `QD-*` lấy từ `DECISIONS.md` của hub điều phối trên Google Drive, không nằm trong repo. Phần pháp lý không phải ý kiến pháp lý; văn bản luật đọc qua trang tra cứu thứ cấp có toàn văn, chưa đối chiếu với Công báo (bản PDF Công báo không đọc được bằng công cụ của phiên).

## 1. Nguồn

| # | Nguồn | URL đã đọc | Giấy phép / điều khoản | Loại | Ngày đọc |
|---|---|---|---|---|---|
| S1 | Tauri v2: Windows Installer | https://v2.tauri.app/distribute/windows-installer/ | Tài liệu công khai; giấy phép tài liệu chưa kiểm | Tài liệu chính thức | 30/11/2026 |
| S2 | Tauri v2: Windows Code Signing | https://v2.tauri.app/distribute/sign/windows/ | Như S1 | Tài liệu chính thức | 30/11/2026 |
| S3 | Tauri v2: plugin Updater | https://v2.tauri.app/plugin/updater/ | Như S1; crate `tauri-plugin-updater` chưa mở file LICENSE | Tài liệu chính thức | 30/11/2026 |
| S4 | `tauri-build` 2.6.3, `src/lib.rs` (bản khoá trong `Cargo.lock` của LIVA) | https://docs.rs/crate/tauri-build/2.6.3/source/src/lib.rs | Crate của dự án Tauri; chưa mở file LICENSE | Mã nguồn | 30/11/2026 |
| S5 | `tauri-build` 2.6.1, `src/static_vcruntime.rs` | https://docs.rs/crate/tauri-build/2.6.1/source/src/static_vcruntime.rs | Như S4 | Mã nguồn | 30/11/2026 |
| S5b | Changelog `tauri-build` 1.0.0-rc.13 và commit `d703d27a` (biến `STATIC_VCRUNTIME` do CLI đặt khi `tauri build`) | https://v2.tauri.app/release/tauri-build/v1.0.0-rc.13/, https://www.github.com/tauri-apps/tauri/commit/d703d27a707edc028f13b35603205da1133fcc2b | Như S4 | Chỉ qua kết quả tìm kiếm, **chưa mở trang** | 30/11/2026 |
| S6 | Microsoft Learn: Redistribute Visual C++ Files | https://learn.microsoft.com/en-us/cpp/windows/redistributing-visual-cpp-files | Trang ghi việc phân phối lại "limited to licensed Visual Studio users" theo Microsoft Software License Terms | Tài liệu chính thức | 30/11/2026 |
| S7 | Microsoft Learn: Dynamic-link library search order | https://learn.microsoft.com/en-us/windows/win32/dlls/dynamic-link-library-search-order | Tài liệu công khai | Tài liệu chính thức | 30/11/2026 |
| S8 | Microsoft Learn: Linker support for delay-loaded DLLs | https://learn.microsoft.com/en-us/cpp/build/reference/linker-support-for-delay-loaded-dlls | Tài liệu công khai | Tài liệu chính thức | 30/11/2026 |
| S9 | NVIDIA CUDA Toolkit EULA (đầu trang ghi v13.5) | https://docs.nvidia.com/cuda/eula/index.html | Giấy phép độc quyền của NVIDIA; Attachment A liệt kê phần được phân phối lại | Văn bản giấy phép | 30/11/2026 |
| S10 | NVIDIA CUDA Toolkit Release Notes (trang ghi 13.5) | https://docs.nvidia.com/cuda/cuda-toolkit-release-notes/index.html (đọc 100 000 ký tự đầu) | Tài liệu công khai | Tài liệu chính thức | 30/11/2026 |
| S11 | Microsoft Learn: SmartScreen reputation for Windows app developers | https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/smartscreen-reputation | Tài liệu công khai | Tài liệu chính thức | 30/11/2026 |
| S12 | Microsoft Learn: Code signing options for Windows app developers | https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/code-signing-options | Tài liệu công khai | Tài liệu chính thức | 30/11/2026 |
| S13 | Microsoft Learn: Address false positives/negatives in Defender for Endpoint | https://learn.microsoft.com/en-us/defender-endpoint/defender-endpoint-false-positives-negatives | Tài liệu công khai | Tài liệu chính thức | 30/11/2026 |
| S14 | Microsoft Learn: Submit files for analysis by Microsoft | https://learn.microsoft.com/en-us/defender-xdr/submission-guide | Tài liệu công khai | Tài liệu chính thức | 30/11/2026 |
| S15 | GitHub Docs: About releases | https://docs.github.com/en/repositories/releasing-projects-on-github/about-releases | Tài liệu công khai | Tài liệu chính thức | 30/11/2026 |
| S16 | Luật Bảo vệ dữ liệu cá nhân số 91/2025/QH15 | Siêu dữ liệu: https://vanban.bocongan.gov.vn/co-so-du-lieu-van-ban/luat-bao-ve-du-lieu-ca-nhan-1753688803, https://hue.gov.vn/Trang-chu/He-thong-van-ban-phap-luat/tp/52/vb/47489. Toàn văn đọc ở trang thứ cấp https://luatnguyen.vn/van-ban-phap-luat/luat-bao-ve-du-lieu-ca-nhan-so-91-2025-qh15-3758.html | Văn bản quy phạm pháp luật | Văn bản luật | 30/11/2026 |
| S17 | Nghị định 356/2025/NĐ-CP | Bài tóm tắt https://luatvietnam.vn/tin-van-ban-moi/da-co-nghi-dinh-356-huong-dan-luat-bao-ve-du-lieu-ca-nhan-2025-186-106267-article.html; trang toàn văn trên thuvienphapluat.vn trả 403 | Văn bản quy phạm pháp luật | Chỉ đọc bản tóm tắt | 30/11/2026 |
| S18 | docs.rs: danh sách feature của `llama-cpp-sys-2` 0.1.156 | https://docs.rs/crate/llama-cpp-sys-2/0.1.156/features | Crate MIT/Apache theo kho `utilityai/llama-cpp-rs`; chưa mở file LICENSE | Siêu dữ liệu crate | 30/11/2026 |
| S19 | Tài liệu `ort` về cách liên kết ONNX Runtime | https://ort.pyke.io/setup/linking trả **403**; bản trên GitHub trả 503. Chỉ có kết quả tìm kiếm trích README các bản `ort` cũ | — | **Không đọc được** | 30/11/2026 |

Ngày hiệu lực của Luật 91/2025/QH15 (01/01/2026, ban hành 26/06/2025) có ở cả hai trang cơ quan nhà nước trong S16. Việc Nghị định 13/2023/NĐ-CP hết hiệu lực từ 01/01/2026 lấy từ S17 và từ kết quả tìm kiếm (nhiều trang cùng dẫn khoản 2 Điều 42 Nghị định 356/2025/NĐ-CP); **chưa đọc** nguyên văn Điều 42.

## 2. Hiện trạng của LIVA

| Hạng mục | LIVA đang có | Trích | Nhãn |
|---|---|---|---|
| Dạng bộ cài | Chỉ NSIS, cài theo người dùng hiện tại (`installMode: currentUser`), tiếng Việt và tiếng Anh | `liva-desktop/src-tauri/tauri.conf.json:54-92` | [OK] |
| WebView2 | `webviewInstallMode` = `offlineInstaller`, `silent: true`; bộ kiểm cấu hình bắt buộc đúng giá trị này | `liva-desktop/src-tauri/tauri.conf.json:79-82`, `scripts/check-installer-config.mjs#kiemTra` | [OK] (chưa chạy trên máy sạch) |
| VC++ runtime | Theo QD-VCRT (01/12/2026), bộ cài đóng kèm bốn DLL retail x64 `msvcp140.dll`, `msvcp140_1.dll`, `vcruntime140.dll`, `vcruntime140_1.dll` cạnh `.exe`. `scripts/stage-vc-runtime.mjs#DLL` chép chúng từ thư mục redist của Visual Studio vào `liva-desktop/src-tauri/vc-runtime/`, và `bundle.resources` ánh xạ `vc-runtime` → `./`. `scripts/check-installer-config.mjs#kiemTra` bắt buộc có ánh xạ đó. Liên kết tĩnh VC runtime bị tắt tường minh bằng `static_vc_runtime(false)` trong `liva-desktop/src-tauri/build.rs#main` (QD-VCRT-STATIC), vì `tauri-build` 2.7.6 đổi mặc định sang bật. Không có bước cài VC++ Redistributable | `liva-desktop/src-tauri/tauri.conf.json:73-77` | [OK] trên CI (run 46639136875, nhánh `case/vcrt-fix`); chưa chạy trên máy sạch; chưa có run trên `main` sau `f03b9894` |
| DLL CUDA | `scripts/stage-cuda-redist.mjs#DLL` chép ba DLL (`cudart64_12.dll`, `cublas64_12.dll`, `cublasLt64_12.dll`) từ `scripts/stage-cuda-redist.mjs#timBin` vào `cuda-redist/`, rồi `bundle.resources` đặt chúng cạnh `.exe`. `liva-desktop/src-tauri/build.rs#main` tạo sẵn thư mục rỗng (cả `cuda-redist` lẫn `vc-runtime`) để bản CPU và bản dựng trên Linux/macOS vẫn qua được bước kiểm resource. Comment trong script ghi tổng 752 MB, riêng `cublasLt64_12.dll` 643 MB (số đo của người viết script, không ghi phiên bản toolkit) | `liva-desktop/src-tauri/tauri.conf.json:73-77` | [MỘT PHẦN]: chỉ khi chạy `npm run installer:windows:cuda` trên máy có CUDA Toolkit |
| Delay-load | Không dùng; [lộ trình §5.3](./01-lo-trinh.md) ghi rõ "Đừng dùng `/DELAYLOAD` cho cuBLAS" (U1c) | — | Quyết định đã có |
| Kiến trúc GPU | Feature `cuda` chuyển tiếp sang lõi; comment cấm ghim `CUDAARCHS=120a-real` cho bản phát hành | `liva-desktop/src-tauri/Cargo.toml:22-39` | [MỘT PHẦN] |
| ONNX Runtime | `ort` với feature `download-binaries` (khai `2.0.0-rc.9`, `Cargo.lock` khoá `2.0.0-rc.11`), không có execution provider GPU. ONNX Runtime nằm trong binary: bảng import của hai `.exe` release không có `onnxruntime.dll`. Binary chỉ import một ký hiệu `DMLCreateDevice1` từ `directml.dll` của System32, có từ Windows 10 bản 2004 (theo ghi chú của thẻ C1 trong `scripts/dll-allowlist.json`) | `liva-native-core/Cargo.toml:51`, `scripts/dll-allowlist.json` | [OK] theo bảng import do CI đọc (mục 3.5) |
| Workflow phát hành | `release.yml` chạy khi đẩy tag `v*`, chạy tay hoặc hằng tuần. Các bước: build lõi `cargo build --release`, **không** kèm `--features cuda` và không chạy `stage-cuda-redist`; e2e trên binary release; chép bốn DLL VC++ (`scripts/stage-vc-runtime.mjs`, rồi `--verify-staged`); `npx tauri build`; kiểm `installer.nsi` có đủ bốn DLL VC++ và kiểm bảng import của hai `.exe` cùng bốn DLL đó bằng `scripts/check-dll-deps.mjs` so với `scripts/dll-allowlist.json` (R6-1); tính SHA-256 cho bộ cài và binary lõi; tải lên dạng **artifact của Actions**, không tạo GitHub Release | `.github/workflows/release.yml:62-64`, `.github/workflows/release.yml:72-75`, `.github/workflows/release.yml:79-81`, `.github/workflows/release.yml:88-112`, `.github/workflows/release.yml:115-130`, `.github/workflows/release.yml:132-146` | [MỘT PHẦN]: chỉ bản CPU, chưa ký. Lần chạy gần nhất trên `main` là 46544406662 (01/12/2026, đỏ ở bước kiểm DLL, trước bản sửa VC++) |
| Ký mã | Không có `certificateThumbprint`, `signCommand` hay bước ký nào (Grep cả repo) | — | [THIẾU] |
| Cập nhật tự động | Không có `tauri-plugin-updater` trong `liva-desktop/src-tauri/Cargo.toml`, không có khoá `plugins.updater` trong `tauri.conf.json` | — | [THIẾU] |
| Tải model lần đầu | Danh sách model ở `data/models-manifest.json`, dùng chung cho script và ứng dụng. Cả hai bên **fail closed**: entry có `url` mà thiếu `sha256` 64 hex thì dừng (`scripts/models.mjs#docManifest`, `liva-native-core/src/setup/mod.rs#parse_manifest`). Tải có resume, băm toàn bộ file kể cả phần đã tải trước, kiểm hash **trước khi** đổi tên file tạm (`scripts/models.mjs#taiMotFile`, `liva-native-core/src/setup/mod.rs#tai_mot_file`, `liva-native-core/src/setup/mod.rs#fetch_missing`). Lúc nạp, model LLM được kiểm lại theo hash nhúng trong binary (`liva-native-core/src/artifact_trust.rs#verify_model_artifact`, gọi từ `liva-native-core/src/lib.rs#load_configured_router_model`). Thiếu model bắt buộc thì vỏ mở cửa sổ setup (`liva-desktop/src-tauri/src/lib.rs#thieu_model_bat_buoc`, `liva-desktop/src-tauri/src/lib.rs#chon_be_mat_khoi_dong`) | như cột trái | [OK] theo code; chưa chạy trên máy sạch |
| Lỗi khởi động | Lỗi boot hiện hộp thoại rồi thoát (`liva-desktop/src-tauri/src/lib.rs#die_tauri_boot`); nhưng lỗi trong DLL loader (thiếu DLL load-time) xảy ra trước mọi mã LIVA nên không qua được đường này (comment đầu `scripts/stage-cuda-redist.mjs`) | như cột trái | [MỘT PHẦN] |
| Log cục bộ | Bản release đặt `windows_subsystem = "windows"` (`liva-desktop/src-tauri/src/main.rs:2`), còn `liva-desktop/src-tauri/src/lib.rs#run` dựng `tracing_subscriber::fmt()` ghi ra luồng chuẩn, không ghi file. Suy từ code (chưa chạy): bản cài không có console nên log của người thử Beta **mất**, không có gì để đính kèm khi báo lỗi | như cột trái | [THIẾU] |
| Telemetry / báo lỗi gửi ra ngoài | Không tìm thấy crate báo lỗi (Sentry…) hay đường gửi telemetry. Bảng `turn_telemetry` nằm trong SQLite cục bộ (`liva-native-core/src/lib.rs#spawn_chat_telemetry`) | như cột trái | Không có (đúng với ranh giới cục bộ) |
| Đường ra mạng khác | Grep chuỗi `"https://` trong `liva-native-core/src`: thời tiết (open-meteo), định vị thô theo IP (`ipwho.is`, **tắt mặc định**: `liva-native-core/src/integrations/geolocation.rs#geolocation_enabled`), Telegram (cần token). Grep này không phủ URL dựng động và API cloud cấu hình từ UI | như cột trái | Ghi để lập thông báo quyền riêng tư (R6-9) |
| Vết cũ của `vec0.dll` | sqlite-vec đã liên kết tĩnh (hàng S11 ở [lộ trình](./01-lo-trinh.md)), nhưng comment trong `scripts/stage-cuda-redist.mjs` vẫn lấy `vec0.dll` làm ví dụ "đang được phát hành", manifest vẫn có `runtimeArtifacts.vec0` và `scripts/check-installer-config.mjs#kiemTra` vẫn đòi hash của nó; `liva-native-core/src/artifact_trust.rs#embedded_runtime_artifact_hash` chỉ được gọi trong test | như cột trái | Vết cũ, rủi ro thấp |

Hàng U2 của lộ trình đã đòi chạy `npm run installer:windows:cuda` trên Windows chưa từng có LIVA, chưa có VC++ Redistributable và WebView2, và ghi checklist "máy sạch" từ lần chạy thật. Tài liệu này không thay U2; nó liệt kê những thứ checklist đó phải kiểm và những quyết định cần có trước khi chạy.

## 3. Danh mục kiểm theo chủ đề

### 3.1 Chế độ cài WebView2

| Chế độ (S1) | Cần mạng lúc cài | Tăng kích thước bộ cài (số của S1) | Ghi chú |
|---|---|---|---|
| `downloadBootstrapper` (mặc định) | Có | 0 MB | Không hợp với lời hứa "chạy offline" của LIVA |
| `embedBootstrapper` | Có | khoảng 1,8 MB | Như trên |
| `offlineInstaller` (**LIVA đang dùng**) | Không | khoảng 127 MB | S1: "Recommended for offline environments" |
| `fixedRuntime` | Không | khoảng 180 MB | Gói một bản WebView2 cố định; LIVA phải tự cập nhật bản đó |
| `skip` | Không | 0 MB | S1: ứng dụng không chạy nếu máy thiếu runtime |

- S1 ghi Windows 10 (bản April 2018 trở về sau) và Windows 11 đã có WebView2 trong hệ điều hành. Như vậy với đa số máy đích, khoảng 127 MB của `offlineInstaller` chỉ dùng tới khi runtime bị gỡ hoặc hỏng.
- **Chưa kiểm:** (a) S1 không ghi ý nghĩa cờ `silent` mà LIVA đặt; (b) bộ cài NSIS `currentUser` (không quyền quản trị) chạy bộ cài WebView2 offline thì cài cho người dùng hay đòi UAC. Cả hai thuộc checklist máy sạch.
- **Kết luận:** giữ `offlineInstaller`. Lý do giữ không phải số liệu mà là ranh giới sản phẩm: bộ cài không được cần mạng.

### 3.2 VC++ runtime

**Đã quyết: đóng kèm DLL cạnh `.exe` (QD-VCRT, chủ dự án chọn ngày 01/12/2026).** Bản 30/11/2026 của mục này khuyên ngược lại. Quyết định dựa trên bảng import đo thật, không suy từ cấu hình:

- **Bằng chứng.** Run `release.yml` 46544406662 trên `main` (sha `86907b15`, 01/12/2026) đỏ ở bước "Check DLL dependencies (release binaries)". Hai `.exe` release import `MSVCP140.dll`, `MSVCP140_1.dll`, `VCRUNTIME140.dll`, `VCRUNTIME140_1.dll` và `directml.dll`, đều ngoài `scripts/dll-allowlist.json`. Lý do là llama.cpp và ONNX Runtime là mã C++ biên dịch với CRT động (`/MD`), theo comment đầu `scripts/stage-vc-runtime.mjs`.
- **Không cần `vcomp140.dll`.** Danh sách cho phép không có DLL này, và run 46639136875 (sha `e599a22e`, nhánh `case/vcrt-fix`) xanh ở cả bước chép DLL VC++ lẫn bước kiểm DLL.

| Phương án | Nguồn nói gì | Với LIVA |
|---|---|---|
| Cài VC++ Redistributable trước (`vc_redist.x64.exe /install /passive /norestart`) | S6: Microsoft **khuyên** cách này vì runtime được cập nhật tập trung; S6 cũng ghi nếu không chạy từ dấu nhắc có quyền quản trị thì phải qua UAC. S1 có ví dụ hook NSIS gọi `msiexec` cho VC++ | Không chọn: bộ cài `currentUser` vốn không cần quyền quản trị sẽ phải bật UAC |
| Chép DLL runtime cạnh `.exe` (app-local) | S6: "For servicing reasons, we don't recommend that you use this installation location" | **Đã chọn** (QD-VCRT). Cái giá đã chấp nhận: lỗi bảo mật của runtime không được Windows Update vá, nên mỗi bản phát hành phải mang bản redist mới nhất có trên máy build. Đổi lại, bộ cài không cần UAC |
| Liên kết tĩnh VC runtime | S4: `tauri-build` 2.6.3 chỉ gọi `static_vcruntime::build()` khi target MSVC **và** biến `STATIC_VCRUNTIME` bằng `"true"`. S5: hàm đó thêm `/DEFAULTLIB:libvcruntime.lib`, `/DEFAULTLIB:libcmt.lib` và `/DEFAULTLIB:ucrt.lib` (UCRT vẫn qua thư viện nhập, tức động) | Không chọn: chỉ phủ phần Rust và phần C dùng `vcruntime`, còn llama.cpp và ONNX Runtime vẫn đòi `msvcp140.dll`. **Bẫy đã gặp (QD-VCRT-STATIC):** `tauri-build` 2.7.6 / `tauri-utils` 2.10.4 đổi mặc định `static_vc_runtime` sang `true`, làm CRT trộn tĩnh và động, và bản debug sập `0xc0000005`. `liva-desktop/src-tauri/build.rs#main` tắt tường minh (`f03b9894`) |

- **Rủi ro còn lại của phương án đã chọn.** (a) Thư mục cài `%LOCALAPPDATA%` người dùng ghi được, nên bốn DLL này thay được như mọi DLL cạnh `.exe` (mục 3.3). (b) Bản DLL đóng kèm phải mới ít nhất bằng toolset đã dựng mọi phần C++ trong tiến trình. Nguồn thứ hai nêu lỗi `std::mutex` khi mã dựng bằng toolset 14.40 trở lên chạy với `msvcp140.dll` cũ hơn; `scripts/stage-vc-runtime.mjs` chọn bản redist mới nhất trên máy build nhưng không so với toolset đó. Cách kiểm nằm ở R7-3 của [đối chiếu nguồn thứ hai](./11-doi-chieu-nghien-cuu-nguon-thu-hai.md).
- **Khi nâng `tauri-build` hay `tauri-utils`:** chạy `scripts/check-dll-deps.mjs` trên **cả** bản debug lẫn bản release (QD-VCRT-STATIC).
- Máy sạch thật vẫn là phép thử cuối: một máy Windows mới cài thường đã có VC++ Redistributable do phần mềm khác kéo theo, nên "chạy được trên máy tôi" không chứng minh gì (U2 đã ghi điều này về bản lưu trữ). Bước kiểm DLL của CI chỉ thấy phụ thuộc lúc nạp, không thấy DLL nạp bằng `LoadLibrary`.

### 3.3 Đặt DLL và bẫy delay-load

- **Thứ tự tìm DLL (S7).** Với ứng dụng không đóng gói MSIX và chế độ tìm an toàn bật (mặc định), sau các bước chuyển hướng, API set, manifest SxS, danh sách module đã nạp và Known DLLs, hệ thống tìm ở **thư mục chứa ứng dụng**, rồi thư mục hệ thống, thư mục Windows, thư mục hiện hành, cuối cùng là `PATH`. Thư mục con không được tìm. Điều này khớp với lý do `scripts/stage-cuda-redist.mjs` đặt ba DLL cạnh `.exe`.
- **Bẫy DLL cùng tên.** S7 cảnh báo kẻ kiểm soát được một thư mục nằm trong đường tìm có thể đặt DLL giả. Bộ cài `currentUser` đặt ứng dụng trong `%LOCALAPPDATA%` (S1), thư mục người dùng ghi được, nên bất kỳ tiến trình nào chạy dưới quyền người dùng đều thay được DLL cạnh `.exe`. Đây là đặc tính chung của mọi cài đặt theo người dùng, không riêng LIVA; ghi để không ai đánh giá cao mức bảo vệ của việc ký mã: chữ ký `.exe` không bảo vệ DLL nằm cạnh nó.
- **Delay-load (S8).** Với `/DELAYLOAD`, DLL chỉ được nạp ở lần gọi hàm đầu tiên; S8 ghi lỗi lúc chạy "will result in unhandled exceptions" nếu chương trình không tự xử lý, và liệt kê ràng buộc: không delay-load được import dữ liệu, TLS tĩnh không được xử lý khi DLL nạp qua `LoadLibrary`. Lộ trình đã cấm dùng cho cuBLAS vì nó đổi lỗi khởi động rõ ràng thành tiến trình chết ở phép nhân ma trận đầu tiên (U1c). Nguồn chính thức củng cố quyết định đó.
- **Phương án thay delay-load nếu cần một bộ cài cho mọi máy.** `llama-cpp-sys-2` 0.1.156 có feature `dynamic-backends` (bật kéo theo `dynamic-link`) (S18). Theo tên, đây là chế độ backend ggml nạp động lúc chạy; docs.rs không mô tả hành vi, nên **chưa kiểm** nó có cho phép bản CUDA lùi về CPU khi thiếu GPU hay không. Đó là một spike riêng (R6-3), không phải việc cho Beta đầu tiên.
- **Chưa kiểm, nhưng quyết định Beta phụ thuộc vào nó:** bản `--features cuda` chạy trên máy **không có GPU NVIDIA** (có ba DLL cạnh `.exe` nhưng không có `nvcuda.dll` của driver) thì khởi động được và chạy CPU, hay chết. Comment của `scripts/stage-cuda-redist.mjs` chỉ nói trường hợp thiếu ba DLL.

### 3.4 Giấy phép và dung lượng CUDA redistributable

- **Giấy phép (S9).** Attachment A của EULA CUDA liệt kê là phần được phân phối lại: CUDA Runtime (`cudart.dll`, `cudart_static.lib`, `cudadevrt.lib`) và cuBLAS (`cublas.dll`, `cublasLt.dll`). Tên trong EULA là tên chung; LIVA phát hành `cudart64_12.dll`, `cublas64_12.dll`, `cublasLt64_12.dll`. Việc ba tên có hậu tố phiên bản thuộc mục "CUDA Runtime"/"cuBLAS" là suy luận hợp lý nhưng EULA không ghi tên đó. Điều kiện chung (mục 1.1.2 theo S9): ứng dụng phải có "material additional functionality" ngoài SDK; phần phân phối lại chỉ được ứng dụng truy cập; điều khoản phân phối của ứng dụng phải "consistent with the terms of this Agreement". Giấy phép LIVA hiện là giấy phép riêng "Personal & Internal Use" (`LICENSE` ở gốc repo); **chưa kiểm** nó có mâu thuẫn với điều khoản NVIDIA không. Repo chưa có file thông báo bên thứ ba (Grep tên `NOTICE`/`THIRD` ở gốc repo: không có).
- **Phiên bản EULA.** S9 đầu trang ghi v13.5 trong khi LIVA dùng toolkit 12.x; điều khoản áp cho bản 12.x là EULA đi kèm bản toolkit đã cài (file trong thư mục cài đặt), **chưa đọc**.
- **Driver (S10).** Bảng tương thích phiên bản phụ của S10 ghi CUDA 12.x cần driver từ 525 (và dưới 580); CUDA 12.8 GA trên Windows x86_64 ghi driver từ 570.65. `liva-desktop/src-tauri/Cargo.toml` ghi RTX 5060 Ti (Blackwell) cần CUDA 12.8 trở lên. Hệ quả cho Beta: máy có card NVIDIA nhưng driver cũ là trường hợp cần thông báo rõ, và **chưa kiểm** LIVA phản ứng thế nào trong trường hợp đó.
- **Dung lượng.** Số duy nhất có nguồn: 752 MB cho ba DLL (comment trong `scripts/stage-cuda-redist.mjs`) và "khoảng 830 MB trước model" cho gói CUDA (bản lưu trữ, dẫn lại ở hàng U2). Chưa có số đo cho bộ cài CPU. S15: mỗi file trong một GitHub Release phải dưới 2 GiB, không giới hạn tổng dung lượng release và băng thông; bộ cài CUDA khoảng 830 MB nằm dưới giới hạn đó.

| Phương án phát hành GPU | Ưu | Nhược |
|---|---|---|
| Một bộ cài CPU cho Beta đầu, CUDA để sau | Bộ cài nhỏ; không có DLL NVIDIA, không phụ thuộc driver; `release.yml` đã dựng đúng bản này | Máy có GPU chạy chậm hơn mức có thể; trải nghiệm "lượt nguội" trên CPU là điểm yếu đã biết |
| Hai bộ cài: CPU và CUDA | Người có GPU NVIDIA được tăng tốc; bản CPU không mang 752 MB thừa | Hai thứ phải kiểm; người dùng phải tự chọn đúng; CI chưa dựng được bản CUDA (cần CUDA Toolkit trên runner, chưa kiểm khả thi) |
| Một bộ cài CUDA cho mọi máy | Một đường | Mọi người tải thêm khoảng 752 MB; chưa biết chạy được trên máy không có NVIDIA (mục 3.3) |
| Tải DLL CUDA lúc chạy, như tải model | Bộ cài nhỏ | Load-time link nghĩa là `.exe` không khởi động được trước khi có DLL, nên không tự tải được; cần `dynamic-backends` hoặc một tiến trình phụ. Chưa có thiết kế |

### 3.5 ONNX Runtime

- `ort` dùng feature `download-binaries`. Tài liệu chính chủ về cách liên kết (S19) không đọc được, nhưng câu hỏi đã có lời đáp từ bảng import (mục 3.2): hai `.exe` release **không** import `onnxruntime.dll`, tức ONNX Runtime nằm trong binary. Vì vậy rủi ro "Windows lấy nhầm `onnxruntime.dll` cũ trong System32" không áp dụng, chừng nào bước kiểm DLL của `release.yml` còn xanh.
- Binary import đúng một ký hiệu `DMLCreateDevice1` từ `directml.dll` trong System32 (thẻ C1; LIVA chỉ chạy CPU EP, không gọi DirectML lúc chạy). Theo ghi chú trong `scripts/dll-allowlist.json`, ký hiệu đó có từ DirectML 1.1.0, tức Windows 10 bản 2004 (OS Build 19041) trở lên và mọi Windows 11. Đây là mức Windows tối thiểu thực tế của bộ cài, cần ghi trong hướng dẫn Beta và thử ở checklist máy sạch.

### 3.6 Ký mã và SmartScreen

| Phương án (S12, số của S12) | Chi phí | Có dùng được cho LIVA? | SmartScreen |
|---|---|---|---|
| Microsoft Store (MSIX) | Miễn phí | Phải đổi đóng gói sang MSIX; ngoài phạm vi Beta | Không cảnh báo |
| Azure Artifact Signing (tên cũ Trusted Signing) | khoảng 9,99 USD/tháng | S12: tổ chức ở Mỹ, Canada, EU, Anh; **cá nhân chỉ ở Mỹ và Canada**. Nhà phát hành trong `tauri.conf.json` là một cá nhân; nếu ở Việt Nam thì **không đủ điều kiện** (chưa kiểm nơi cư trú pháp lý của chủ dự án) | Danh tiếng tích luỹ dần |
| Chứng thư OV từ CA | 150–300 USD/năm | Có, toàn cầu. S12: từ tháng 6/2023 khoá riêng phải nằm trên HSM hoặc token phần cứng. S2 chỉ hướng dẫn chứng thư OV mua **trước** 01/06/2023; chứng thư mới phải theo hướng dẫn của CA, thường qua `signCommand` | Danh tiếng tích luỹ dần |
| Chứng thư EV | từ 400 USD/năm | Có | S11, S12: từ 2024 EV **không còn** bỏ qua SmartScreen; "Paying a premium for EV solely to avoid SmartScreen warnings is no longer justified" |
| SignPath Foundation | Miễn phí | S12: chỉ cho dự án mã nguồn mở đủ điều kiện; `LICENSE` của LIVA là giấy phép riêng, nên nhiều khả năng không đủ (chưa kiểm điều kiện của SignPath) | Như OV |
| Tự ký | Miễn phí | Chỉ để thử nội bộ | S12: chặn người dùng công khai |
| Không ký (hiện trạng) | Miễn phí | — | S11: "Windows protected your PC", phải bấm "Run anyway"; doanh nghiệp có thể chặn hẳn |

- **Smart App Control.** S11: trên Windows 11, Smart App Control có thể thay SmartScreen và **chặn chạy** file không ký trừ khi file có danh tiếng tốt, áp cho mọi file thực thi chứ không chỉ file tải từ mạng. Với bản Beta không ký, người thử có Smart App Control bật có thể không chạy được LIVA bằng bất kỳ cách bấm nào (suy từ S11, **chưa thử**). Checklist máy sạch phải có một máy Windows 11 bật Smart App Control.
- **Danh tiếng.** S11: không có ngưỡng chính xác, "can take several weeks and hundreds of clean installs"; file không ký phải xây danh tiếng lại từ đầu ở mỗi bản; đổi chứng thư làm ảnh hưởng tín hiệu nhà phát hành; không có cơ chế nộp file để xét danh tiếng SmartScreen cho máy người dùng phổ thông. Nghĩa là Beta nhỏ (vài chục người) gần như chắc chắn gặp cảnh báo dù có ký; ký chỉ đổi "Unknown publisher" thành tên nhà phát hành và cho danh tiếng cơ hội tích luỹ qua các bản.
- **Cấu hình Tauri (S2).** Các khoá dưới `bundle.windows`: `certificateThumbprint`, `digestAlgorithm`, `timestampUrl`, hoặc `signCommand` cho công cụ tuỳ biến. S11 dặn không sửa file sau khi ký.
- **Phạm vi ký.** Cần ký bộ cài `-setup.exe` và `.exe` ứng dụng. Ba DLL CUDA đã do NVIDIA ký, bốn DLL VC++ do Microsoft ký (chưa kiểm bằng `Get-AuthenticodeSignature`); bước ký không được ký đè lên chúng.
- **Quy tắc vận hành (S12):** không để agent AI tạo, xuất hay commit chứng thư phát hành hay thông tin ký; giữ trong kho bí mật của hệ thống build.

### 3.7 Cập nhật tự động

- **Cơ chế của Tauri (S3).** Plugin updater **bắt buộc** chữ ký riêng của Tauri ("This cannot be disabled"), khác với chữ ký Authenticode ở 3.6. Khoá sinh bằng `tauri signer generate`; khoá riêng nạp qua `TAURI_SIGNING_PRIVATE_KEY` lúc build (S3 ghi file `.env` không dùng được); `createUpdaterArtifacts: true`. Endpoint là danh sách URL, có thể là JSON tĩnh gồm `version`, `platforms.<target>.url`, `platforms.<target>.signature`. TLS bắt buộc ở bản production. Trên Windows, ứng dụng bị thoát khi bước cài chạy; `installMode` mặc định `passive`.
- **LIVA:** chưa có. Thêm plugin là thêm dependency (`tauri-plugin-updater`) và thêm quyền trong capability, cần chủ dự án duyệt.
- **Điểm riêng của LIVA.** (a) S3 không nói về cập nhật vi sai, nên mỗi bản cập nhật có thể là tải lại trọn bộ cài; với bản CUDA là khoảng 830 MB mỗi lần (số của bản lưu trữ). (b) Ranh giới "không gửi dữ liệu ra ngoài": kiểm bản mới là một request định kỳ ra mạng, lộ IP và phiên bản cho máy chủ cập nhật. Với lời hứa ở `longDescription` của `tauri.conf.json`, kiểm bản mới nên **tắt mặc định** hoặc chỉ chạy khi người dùng bấm. (c) Thoát ứng dụng giữa lượt thoại khi cài cập nhật cần xử lý `on_before_exit` (S3) để đóng sổ lượt gọn.

| Phương án cho Beta | Ưu | Nhược |
|---|---|---|
| Không có updater; thông báo bản mới qua kênh Beta, người thử tải lại bộ cài | Không thêm dependency, không thêm request ra mạng, không thêm khoá phải giữ | Người thử dễ chạy bản cũ |
| Updater Tauri, kiểm khi người dùng bấm | Một nút; chữ ký bắt buộc chống bản giả | Thêm dependency, thêm khoá ký thứ hai phải giữ; phải có nơi đặt `latest.json` |
| Updater Tauri, tự kiểm định kỳ | Tiện nhất | Ngược ranh giới cục bộ nếu không có đồng ý; tải lại trọn bộ cài |

### 3.8 Phần mềm diệt virus báo nhầm

- **Quy trình chính thức (S13, S14).** Nộp file qua cổng Microsoft Security Intelligence (https://www.microsoft.com/wdsi/filesubmission) với vai trò **software developer**; phải đăng nhập; không nhận qua email. Nếu không đồng ý kết luận, dùng biểu mẫu liên hệ dành cho nhà phát triển đi kèm kết quả. Ưu tiên xử lý cho file phổ biến và khách hàng doanh nghiệp có SAID, nên một dự án cá nhân nên tính thời gian chờ (S14 không ghi thời hạn).
- **Phía người dùng.** S13 mô tả loại trừ trong Defender và khôi phục file bị cách ly, nhưng S13 cũng ghi mỗi loại trừ làm giảm mức bảo vệ. Hướng dẫn Beta **không** nên bảo người thử tắt Defender hay thêm loại trừ cả thư mục.
- **Đặc thù LIVA (suy luận, chưa có bằng chứng báo nhầm thật).** Binary ML chưa ký, kích thước lớn, nạp DLL cạnh `.exe`, tải file vài GB từ mạng lúc chạy, và có tính năng chụp màn hình, thu micro, tự động hoá chuột/bàn phím (`liva-cua`). Đó là các hành vi mà heuristic có thể chú ý; S11 cũng cảnh báo không ký thứ có hành vi "potentially unwanted" vì chứng thư sẽ mang danh tiếng xấu. Phép thử thật: cài trên máy sạch với Defender mặc định, ghi lại có cảnh báo hay không (R6-7).
- **Chưa kiểm:** chính sách của VirusTotal về chia sẻ file nộp lên; vì vậy tài liệu này không đề xuất nộp bộ cài lên VirusTotal như một bước tự động.

### 3.9 Tải model lần đầu có kiểm SHA-256

LIVA đã làm đúng các điểm mà một danh mục kiểm đòi hỏi, theo code (mục 2): manifest fail closed, URL ghim revision (25/26 theo `_doc` của manifest), hash kiểm trước khi đổi tên, resume vẫn băm toàn bộ file, hash lệch thì xoá file tạm, model LLM được kiểm lại lúc nạp. Những điểm còn mở:

- **Nguồn tin cậy của manifest trong bản cài.** `bundle.resources` chép `data/models-manifest.json` vào thư mục cài, nằm trong `%LOCALAPPDATA%` người dùng ghi được (mục 3.3). Có hai bản manifest trong một bản cài: bản **nhúng trong binary** (`include_str!` ở `liva-native-core/src/artifact_trust.rs#EMBEDDED_MANIFEST`) và bản **trên đĩa**. Đường tải trong ứng dụng đọc bản trên đĩa: `liva-native-core/src/setup/mod.rs#load_manifest` đọc file qua `resolve_resource_path`, rồi `liva-native-core/src/setup/mod.rs#fetch_missing` lấy cả URL lẫn `sha256` từ đó. Đường kiểm lúc nạp dùng bản nhúng, nhưng Grep chỉ thấy hai chỗ gọi: model LLM (`liva-native-core/src/artifact_trust.rs#verify_model_artifact`, gọi từ `liva-native-core/src/lib.rs#load_configured_router_model`) và model đánh thức (`liva-native-core/src/wake.rs#verify_default_probe_candidate`, cùng `embedded_file_hash` trong `liva-native-core/src/wake.rs`). Suy từ code, chưa dựng lại bằng test: một tiến trình sửa được thư mục cài có thể đổi URL và hash của một model ONNX (STT, TTS, embedding, VAD) trong manifest trên đĩa, và file tải về theo đó qua được cổng hash lúc tải mà không gặp kiểm nào lúc nạp. Mức rủi ro bị giới hạn: kẻ đã ghi được thư mục cài thì cũng thay được DLL cạnh `.exe` (mục 3.3). Đây là R6-8.
- **Một file không tải tự động** (`url: null`) và file "lệch kích thước" chỉ cảnh báo: đúng thiết kế, cần xuất hiện trong checklist máy sạch để người thử biết vì sao một tính năng tắt.
- **Dung lượng và thời gian tải** trên mạng gia đình Việt Nam: chưa đo; comment đầu `scripts/models.mjs` ghi khoảng 11,6 GB cho bộ đầy đủ theo hướng dẫn thủ công cũ, không phải số của profile `minimal`.

### 3.10 Dữ liệu cá nhân theo luật Việt Nam

**Văn bản áp dụng.** Luật 91/2025/QH15, hiệu lực 01/01/2026 (S16); Nghị định 356/2025/NĐ-CP hướng dẫn, hiệu lực cùng ngày, và Nghị định 13/2023/NĐ-CP hết hiệu lực từ ngày đó (S17). Điều 39 Luật 91/2025/QH15 (theo S16) cho phép tiếp tục hoạt động xử lý đã có đồng ý theo Nghị định 13/2023/NĐ-CP; LIVA chưa phát hành nên điều chuyển tiếp này không dùng tới.

**Điều luật liên quan (theo toàn văn ở S16, chưa đối chiếu Công báo):**

| Điều | Nội dung (tóm tắt, trích ngắn) | Áp vào LIVA |
|---|---|---|
| Điều 1 khoản 2 | Áp dụng cho cơ quan, tổ chức, cá nhân Việt Nam, và bên nước ngoài liên quan dữ liệu công dân Việt Nam. Trang S16 **không** có điều khoản loại trừ việc cá nhân xử lý cho mục đích cá nhân, gia đình | Không thể dựa vào một ngoại lệ "dùng cá nhân" |
| Điều 2 khoản 6, 7 | "Xử lý dữ liệu cá nhân" gồm thu thập, phân tích, chuyển giao…; "bên kiểm soát" là bên "quyết định mục đích và phương tiện xử lý" | Câu hỏi then chốt: dữ liệu nằm trên máy người dùng và không bao giờ tới nhà phát triển thì nhà phát triển có là "bên kiểm soát" không. Luật không trả lời trực tiếp; **chưa có ý kiến pháp lý**. Khi có báo lỗi gửi về nhà phát triển thì nhà phát triển **thu thập** dữ liệu, tức chắc chắn là xử lý |
| Điều 2 khoản 3 | Dữ liệu nhạy cảm "gắn liền với quyền riêng tư", danh mục do Chính phủ ban hành | Danh mục ở Nghị định 356/2025/NĐ-CP **chưa đọc**; chưa kiểm giọng nói, ảnh chụp màn hình có thuộc danh mục không. LIVA xử lý cả hai |
| Điều 9 | Đồng ý phải rõ ràng, "có thể in, sao chép bằng văn bản" (kể cả dạng điện tử kiểm chứng được); đồng ý cho **từng mục đích**; "Sự im lặng hoặc không phản hồi không được coi là sự đồng ý" | Báo lỗi gửi đi phải là hành động chủ động của người dùng, có màn hình nói rõ gửi gì, cho ai, để làm gì; không bật sẵn. Mẫu có sẵn trong code: `liva-native-core/src/consent.rs#grant`, `liva-native-core/src/consent.rs#revoke` (cổng đồng ý cho quan sát thụ động, mọi trường hợp không chắc quy về chưa đồng ý) |
| Điều 21, 22 | Hồ sơ đánh giá tác động xử lý, gửi cơ quan chuyên trách trong 60 ngày kể từ lần xử lý đầu; cập nhật định kỳ 6 tháng khi có thay đổi | Chỉ phát sinh nếu nhà phát triển thực sự xử lý dữ liệu (ví dụ nhận báo lỗi). Xem miễn trừ Điều 38 |
| Điều 23 khoản 1 | Thông báo vi phạm cho cơ quan chuyên trách "chậm nhất là 72 giờ kể từ khi phát hiện" khi vi phạm có thể gây tổn hại | Nếu nhận báo lỗi về máy chủ, cần quy trình sự cố |
| Điều 38 khoản 2, 3 | Doanh nghiệp nhỏ, khởi nghiệp được chọn có thực hiện Điều 21, 22 và khoản 2 Điều 33 hay không trong 5 năm; hộ kinh doanh, doanh nghiệp siêu nhỏ không phải thực hiện; **trừ** bên kinh doanh dịch vụ xử lý dữ liệu, "trực tiếp xử lý dữ liệu cá nhân nhạy cảm" hoặc dữ liệu của số lượng lớn chủ thể | Chủ dự án là cá nhân, không phải doanh nghiệp: **chưa kiểm** Điều 38 có áp cho cá nhân phát hành phần mềm không. Nếu giọng nói hay ảnh màn hình là dữ liệu nhạy cảm và bị gửi về, ngoại lệ miễn trừ có thể không áp |
| Điều 8 khoản 5, 6 | Mức phạt tiền tối đa cho vi phạm khác là 3 tỷ đồng với tổ chức; cá nhân tối đa bằng một nửa | Số của S16 |

**Kết luận cho Beta.** Cách tuân thủ rẻ nhất và khớp với kiến trúc là **không thu gì về phía nhà phát triển**: log và báo lỗi chỉ ghi cục bộ, người dùng tự quyết định gửi file log qua kênh họ chọn. Khi đó không có dòng dữ liệu nào tới nhà phát triển trừ thứ người dùng chủ động gửi, và nội dung gửi phải được giảm thiểu (không chứa bản chép lời, ảnh màn hình hay ký ức). Muốn có báo lỗi tự động thì cần đồng ý theo Điều 9 và nên có ý kiến luật sư trước, vì ba câu hỏi ở bảng trên (vai trò bên kiểm soát, danh mục dữ liệu nhạy cảm, Điều 38 với cá nhân) chưa có câu trả lời.

## 4. Không nên làm

- **Dùng `/DELAYLOAD` cho DLL CUDA** để một bộ cài chạy được trên máy không có GPU. Lộ trình đã cấm (U1c); S8 xác nhận lỗi nạp lúc chạy thành ngoại lệ không xử lý nếu chương trình không tự bắt, và có ràng buộc về import dữ liệu, TLS tĩnh. Nếu cần lùi về CPU, thử `dynamic-backends` (R6-3) chứ không delay-load.
- **Mua chứng thư EV để tránh SmartScreen.** S11 và S12: từ 2024 EV xây danh tiếng giống OV; trả thêm chỉ vì SmartScreen "no longer justified".
- **Bật lại liên kết tĩnh VC runtime** (`crt-static`, hay để `static_vc_runtime` theo mặc định mới của `tauri-build`) khi bộ cài đã đóng kèm DLL VC++ động. CRT trộn tĩnh và động đã làm `liva-desktop` sập `0xc0000005` (QD-VCRT-STATIC, mục 3.2).
- **Thêm bước cài VC++ Redistributable vào bộ cài.** QD-VCRT đã chọn đóng kèm DLL; bước đó thừa và bật UAC cho một bộ cài `currentUser`.
- **Bảo người thử Beta tắt Defender hoặc thêm loại trừ cả thư mục cài.** S13: mỗi loại trừ làm giảm bảo vệ; con đường đúng là nộp báo nhầm với vai trò nhà phát triển (S14).
- **Bật telemetry hay báo lỗi tự động gửi về, kể cả "ẩn danh", trong Beta.** Ngược ranh giới cục bộ của sản phẩm, và Điều 9 Luật 91/2025/QH15 không coi im lặng là đồng ý. Đã có cách rẻ hơn: log cục bộ, người dùng tự gửi (R6-5).
- **Tự kiểm bản mới định kỳ khi không có đồng ý.** Mỗi lần kiểm là một request ra mạng lộ IP và phiên bản.
- **Ghim `CUDAARCHS=120a-real` hay đổi danh sách kiến trúc CUDA cho bản phát hành.** Lộ trình §5.3 đã ghi lý do (U1b).
- **Đặt khoá ký hay chứng thư vào repo, `.env`, hoặc để agent tạo/xuất chúng.** S12 nói rõ; S3 ghi khoá updater không nạp được từ `.env`.
- **Coi bộ cài chạy trên máy dev là bằng chứng.** Máy dev có sẵn VC++, WebView2, CUDA Toolkit trên `PATH`; U2 đã ghi bản lưu trữ chỉ mô phỏng máy sạch bằng `PATH` rút gọn.
- **Nộp bộ cài lên dịch vụ quét công khai như một bước CI tự động** khi chưa đọc chính sách chia sẻ mẫu của dịch vụ đó (mục 3.8).

## 5. Bảng đề xuất

"Củng cố U2" nghĩa là việc đó là một mục phải có trong checklist của U2, không phải hàng riêng. Người điều phối quyết định thêm gì vào lộ trình. Mọi điều kiện nghiệm thu nói về hành vi của LIVA và kiểm được bằng lệnh hoặc lần chạy có ghi lại.

| Đề xuất | Nguồn | Liên quan | Nghiệm thu kiểm chứng được | Rủi ro |
|---|---|---|---|---|
| **R6-1** Liệt kê phụ thuộc DLL thật của binary release và chặn bằng CI | S6, S7, S8, S5 | Trước U2; quyết định mục 3.2 và 3.5 | (1) Bước mới trong `release.yml` chạy `dumpbin /DEPENDENTS` trên `liva-native-core.exe` và `.exe` của vỏ Tauri, in danh sách vào log. (2) So với một danh sách cho phép ghi trong repo (DLL hệ thống, và ba DLL CUDA cho bản CUDA); có DLL ngoài danh sách thì bước đỏ. (3) Một run id có log đó. (4) Từ danh sách thật, ghi quyết định: cần VC++ Redistributable hay không, `onnxruntime.dll` có phải gói không | Thấp. `dumpbin` cần môi trường Developer Command Prompt trên runner (chưa kiểm cách gọi trên `windows-latest`). Chỉ thấy phụ thuộc load-time, không thấy DLL nạp bằng `LoadLibrary` |
| **R6-2** Mở rộng checklist máy sạch của U2 | S1, S6, S11 | Củng cố U2 | Checklist do chạy thật sinh ra có ít nhất: Windows 10 và Windows 11; một máy chưa có VC++ Redistributable; một máy Windows 11 bật Smart App Control; một máy không có GPU NVIDIA; ảnh chụp từng hộp thoại SmartScreen/UAC/WebView2; thời gian từ bấm bộ cài tới câu trả lời đầu tiên | Cần máy hoặc VM thật; VM thường không có GPU nên phần GPU cần máy thật |
| **R6-3** Quyết định phát hành GPU cho Beta | S9, S10, S18 | U2, U1 (đuôi) | (0) Chạy bản `--features cuda` trên máy không có GPU NVIDIA và ghi kết quả (chạy CPU, hộp thoại lỗi, hay chết im lặng). (1) Từ kết quả đó chọn một trong bốn phương án ở bảng mục 3.4 và ghi lý do. (2) Nếu chọn một bộ cài cho mọi máy: spike `dynamic-backends`, nghiệm thu là cùng bộ cài chạy CPU trên máy không có NVIDIA và chạy GPU trên máy có | Spike có thể cho thấy crate không hỗ trợ đường này trên Windows; khi đó lùi về Beta chỉ CPU |
| **R6-4** Ký mã bộ cài và `.exe` | S2, S11, S12 | Trước khi phát hành rộng; không chặn Beta kín | (1) Chủ dự án chọn nhà cung cấp chứng thư (OV qua CA nếu Artifact Signing không áp được, mục 3.6). (2) `Get-AuthenticodeSignature` trên `-setup.exe` và `.exe` ứng dụng trả `Valid`, có dấu thời gian. (3) Bước ký chạy trong CI qua `signCommand` với bí mật trong kho bí mật của CI; Grep repo không thấy khoá hay mật khẩu | Chi phí (150–300 USD/năm theo S12) và token phần cứng/HSM. Ký không làm hết cảnh báo SmartScreen trong Beta nhỏ (S11) |
| **R6-5** Log cục bộ có file, xuất được, không gửi tự động | S16 (Điều 9) | U2 (người thử cần thứ để đính kèm) | (1) Bản release GUI ghi log vào một file trong thư mục dữ liệu ứng dụng, có giới hạn dung lượng (giá trị chốt khi làm). (2) Test: ở mức mặc định `info`, log của một lượt chat không chứa văn bản người dùng nói hay câu trả lời. (3) Có cách mở thư mục log từ giao diện. (4) Grep code: không có đường gửi log ra mạng | Ghi file mà không thêm dependency thì phải tự viết writer; dùng `tracing-appender` là thêm dependency cần duyệt |
| **R6-6** Phát hành qua GitHub Release kèm `SHA256SUMS` | S15 | `release.yml` | (1) Tag `v*` tạo một GitHub Release có bộ cài và `SHA256SUMS.txt`. (2) Mỗi file dưới 2 GiB (S15), kiểm bằng một bước trong workflow. (3) Hướng dẫn Beta có lệnh `Get-FileHash` để người thử tự đối chiếu | Phát hành là hành động ra ngoài repo; chủ dự án quyết định repo công khai hay kín |
| **R6-7** Quy trình báo nhầm của phần mềm diệt virus | S13, S14 | U2 | (1) Một trang trong tài liệu vận hành: nộp qua WDSI với vai trò software developer, kèm thông tin phiên bản và hash. (2) Checklist máy sạch ghi Defender mặc định có cảnh báo bộ cài hoặc ứng dụng hay không | Thời gian xử lý của Microsoft không có cam kết (S14) |
| **R6-8** Đường tải trong ứng dụng đối chiếu hash với manifest nhúng trong binary | — (đọc code LIVA) | Mục 3.9 | (0) Trước khi sửa: một test tái hiện hiện trạng suy từ code (sửa `sha256` của một entry ONNX trong manifest trên đĩa thì `fetch_missing` nhận file khớp hash đã sửa). Không tái hiện được thì sửa lại mục 3.9 trước. (1) Sau khi sửa: cùng test đó thì tải bị từ chối, thông báo nêu hash nhúng. (2) URL lệch giữa bản trên đĩa và bản nhúng cũng bị từ chối hoặc lấy theo bản nhúng (chọn một, ghi lý do). (3) `node scripts/e2e-gateway-ci.mjs` vẫn qua | Thấp. Bản nhúng lỗi thời so với bản trên đĩa sau một bản sửa manifest mà không build lại là chế độ hỏng mới; nhưng manifest và binary vốn đi cùng một bộ cài |
| **R6-9** Thông báo quyền riêng tư cho Beta | S16 | Mục 3.10 | (1) Một trang liệt kê mọi đường ra mạng của LIVA (tải model, thời tiết, định vị IP tắt mặc định, Telegram, API cloud cấu hình từ UI, updater nếu có) và trạng thái mặc định của từng đường. (2) Danh sách khớp với Grep URL trong `liva-native-core/src`, `liva-desktop/src-tauri/src`, `liva-ui/src` tại commit phát hành; đường nào không có trong danh sách là lỗi | Grep không thấy URL dựng động; cần đọc thêm. Không thay ý kiến pháp lý |
| **R6-10** Dọn vết `vec0.dll` và thêm thông báo bên thứ ba | S9 | Mục 2 | (1) Comment trong `scripts/stage-cuda-redist.mjs` không còn lấy `vec0.dll` làm ví dụ phát hành; quyết định giữ hay bỏ `runtimeArtifacts.vec0` và kiểm tương ứng trong `scripts/check-installer-config.mjs`. (2) Bộ cài có file thông báo bên thứ ba cho các thành phần nhị phân được gói (DLL NVIDIA, WebView2 offline installer, ONNX Runtime nếu gói) kèm giấy phép từng thứ | Thấp. Phần (2) cần đọc giấy phép thật của từng thành phần |

**Tình trạng ngày 02/12/2026.** R6-1 thành hàng N36 của lộ trình và **đã đóng** ngày 02/12/2026 ([lộ trình §4.4](./01-lo-trinh.md#44-từ-các-hàng-n-của-đợt-đối-chiếu-30112026)): `scripts/check-dll-deps.mjs` đọc bảng import PE bằng Node thay cho `dumpbin`, chạy trong `release.yml`; run 46544406662 trên `main` có log danh sách DLL, và câu hỏi ở điều kiện (4) đã được trả lời bằng QD-VCRT (mục 3.2, 3.5). Vẫn chưa có run xanh trên `main` sau hai bản sửa VC++; việc đó thuộc U2. R6-10 phần (2) nay gồm cả bốn DLL VC++.

Ngoài bảng: **cập nhật tự động** (mục 3.7) không thành đề xuất cho Beta. Lý do: thêm dependency, thêm một khoá ký phải giữ, thêm request ra mạng, trong khi Beta kín có thể thông báo bản mới qua kênh liên lạc với người thử. Xét lại sau R6-4 và R6-6, với điều kiện kiểm bản mới chỉ chạy khi người dùng bấm.

## 6. Điều chưa kiểm

1. Ngoài các lần chạy `release.yml` trên runner Windows của CI (mục 3.2), không có gì trong tài liệu này được chạy trên Windows. Mọi kết luận về hành vi bộ cài trên máy người dùng là từ tài liệu nguồn và code.
2. **Đã trả lời (02/12/2026):** ONNX Runtime nằm trong binary, không có `onnxruntime.dll`; binary cần `msvcp140.dll` và `msvcp140_1.dll` (kéo theo `vcruntime140.dll`, `vcruntime140_1.dll`) nhưng không cần `vcomp140.dll`; từ `tauri-build` 2.7.6 liên kết tĩnh VC runtime bật theo mặc định và LIVA tắt tường minh. **Còn mở:** chưa có run `release.yml` nào trên `main` sau `f03b9894` (QD-VCRT-STATIC) và `bdd2388b` (QD-WAITONADDRESS), nên bộ cài dựng từ `main` hiện tại chưa được kiểm.
3. Hành vi bản CUDA trên máy không có GPU NVIDIA hoặc driver cũ hơn mức S10 ghi; hành vi feature `dynamic-backends` của `llama-cpp-sys-2`.
4. Ý nghĩa cờ `silent` của `webviewInstallMode` và việc bộ cài WebView2 offline có đòi UAC khi chạy từ bộ cài `currentUser`.
5. EULA của bản CUDA Toolkit 12.x mà LIVA dùng (S9 là bản v13.5 trên web); tên DLL có hậu tố `64_12` có thuộc mục Attachment A hay không theo nguyên văn; giấy phép riêng của LIVA có phù hợp điều khoản phân phối của NVIDIA hay không; điều khoản phân phối WebView2.
6. Điều kiện của SignPath Foundation; nơi cư trú pháp lý của chủ dự án (quyết định có dùng được Azure Artifact Signing hay không).
7. Pháp lý: nguyên văn Luật 91/2025/QH15 chỉ đọc qua trang thứ cấp; Nghị định 356/2025/NĐ-CP chỉ đọc bản tóm tắt (danh mục dữ liệu nhạy cảm, tiêu chí "số lượng lớn chủ thể", Điều 42 chưa đọc); Điều 38 có áp cho cá nhân phát hành phần mềm hay không; nhà phát triển phần mềm chạy hoàn toàn cục bộ có là "bên kiểm soát" hay không. Đây không phải ý kiến pháp lý.
8. Log của bản release GUI bị mất (mục 2) là suy từ code, chưa chạy.
9. Model ONNX (STT, TTS, embedding, VAD) không được kiểm lại hash lúc nạp là kết luận từ Grep `embedded_file_hash`, `verify_trusted_file`, `verify_model_artifact` trong `liva-native-core/src`; chưa đọc từng đường nạp ONNX để chắc không có kiểm nào khác (R6-8 bước 0).
10. Kích thước bộ cài CPU; thời gian tải profile `minimal` trên mạng gia đình.

## Liên quan

- [Lộ trình và việc còn mở](./01-lo-trinh.md): hàng U2, mục 2 "Beta dùng được", §5.3 "Không làm" (U1b, U1c)
- [Crate liva-desktop (src-tauri)](../02-thanh-phan/07-liva-desktop-src-tauri.md): cấu hình đóng gói hiện tại
- [Mô hình AI và tài nguyên](../03-phat-trien-van-hanh/02-mo-hinh-ai-va-tai-nguyen.md): manifest, hash, nguồn tải
- [Kiểm thử và CI](../03-phat-trien-van-hanh/04-kiem-thu-va-ci.md): `release.yml`
- [Nghiên cứu prefill CPU trên Windows](./05-nghien-cuu-prefill-cpu-windows.md): bối cảnh hiệu năng của bản CPU
- [Đối chiếu nguồn thứ hai](./11-doi-chieu-nghien-cuu-nguon-thu-hai.md): mâu thuẫn M1 dẫn tới bản sửa ngày 02/12/2026; R7-3 bổ sung checklist máy sạch
