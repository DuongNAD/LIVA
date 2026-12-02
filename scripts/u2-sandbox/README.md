# Kiểm thử bộ cài LIVA trên máy sạch bằng Windows Sandbox (`QD-U2-SANDBOX`)

Thư mục này chứa bộ script tự động cài đặt và kiểm tra bộ cài NSIS của LIVA (`Lyra_1.0.0_x64-setup.exe`, cả bản CPU lẫn bản CUDA) trong **Windows Sandbox** sạch hoàn toàn.

## Điều kiện trên máy chủ

- Windows 10/11 bản **Pro**, **Enterprise** hoặc **Education** (bản Home không có Windows Sandbox).
- Đã bật tính năng `Containers-DisposableClientVM` (một lần với quyền Administrator, sau đó khởi động lại máy):
  ```powershell
  Enable-WindowsOptionalFeature -Online -FeatureName Containers-DisposableClientVM -All
  ```
- Kiểm tra không cần quyền admin:
  ```powershell
  Get-CimInstance Win32_OptionalFeature -Filter "Name='Containers-DisposableClientVM'"
  # InstallState = 1 là đã bật
  ```

## Cô lập trong cấu hình `.wsb` (`u2-clean-test.wsb.template`)

- `<VGpu>Disable</VGpu>`: tắt chuyển tiếp vGPU theo cấu hình `.wsb`. **Lưu ý thực nghiệm trên Windows 11 Build 26100+:** Windows Sandbox bản mới vẫn có thể ánh xạ GPU-PV và sao chép `C:\Windows\System32\nvcuda.dll` từ máy chủ có NVIDIA vào ảnh Sandbox kể cả khi đặt `<VGpu>Disable</VGpu>` (xem mục `SYS32 nvcuda.dll` trong `sandbox_report.txt` và `app_stderr.txt`). Vì vậy trên máy chủ có NVIDIA, phép thử Sandbox chứng minh tuyệt đối phần **máy sạch không có VC++ runtime**, còn câu hỏi *"bản CUDA có chạy trên máy không có driver NVIDIA không"* phải kiểm thêm bảng PE Import (`nvcuda.dll` static import vs `/DELAYLOAD`) hoặc chạy trên máy/VM không có driver NVIDIA.
- `<Networking>Disable</Networking>`: không có Internet — kiểm chứng WebView2 offline installer và VC++ runtime app-local không tải thêm thứ gì từ mạng.
- Thư mục chứa bộ cài và thư mục `scripts/u2-sandbox/` được map **chỉ đọc** (`<ReadOnly>true</ReadOnly>`); chỉ thư mục kết quả `out` có quyền ghi.

## Cách chạy

```powershell
powershell -ExecutionPolicy Bypass -File scripts/u2-sandbox/run-u2-sandbox.ps1 `
  -InstallerPath <đường-dẫn-tới-Lyra_1.0.0_x64-setup.exe> `
  -OutDir <thư-mục-xuất-kết-quả> `
  -TimeoutSeconds 420
```

## Kết quả sinh ra trong `-OutDir`

1. `sandbox_report.txt`: nhật ký nguyên văn theo thời gian — trạng thái VC++ runtime & WebView2 **trước** khi cài (`HKLM`/`HKCU` và `System32`), mã thoát của `<setup>.exe /S`, danh sách toàn bộ file trong thư mục cài sau khi cài, kết quả chạy `liva-desktop.exe` sau 30 giây (còn sống hay đã thoát, mã thoát thập phân/hex, số tiến trình `msedgewebview2`), và số mục Event Viewer.
2. `sandbox_summary.json`: bản tóm tắt cấu trúc JSON cho cùng lượt chạy.
3. `event_viewer_application.txt`: các bản ghi lỗi/cảnh báo mới nhất trong `Application` Event Log.
4. `liva_logs/` (nếu có): bản sao file `.log` mà LIVA ghi ra trong sandbox.
5. `DONE.flag`: dấu hiệu hoàn tất để script máy chủ biết sandbox đã ghi xong trước khi tự tắt.
