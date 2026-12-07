fn main() {
    // `tauri.conf.json` khai `"cuda-redist": "./"` trong `bundle.resources` để
    // ba DLL cuBLAS (752 MB) đáp xuống **cạnh .exe** — trên Windows
    // `resource_dir()` chính là thư mục chứa binary, và DLL load-time-linked
    // bắt buộc phải nằm ở đó chứ không phải trong thư mục con.
    //
    // Thư mục phải TỒN TẠI kể cả khi không dựng bản CUDA. Đọc `tauri-utils`:
    // nguồn là **thư mục rỗng** thì nó bỏ qua và đi tiếp (`resources.rs`, nhánh
    // `path.is_dir()`), nhưng nguồn **không tồn tại** thì thành lỗi bundle —
    // và một mẫu có `*` còn tệ hơn: glob không khớp gì là `GlobPathNotFound`,
    // lỗi cứng. Vì vậy ở đây dùng thư mục chứ không dùng glob, và tạo sẵn nó.
    //
    // Hệ quả: bản CPU (kể cả `release.yml`, vốn chạy `npx tauri build` không
    // kèm `--features cuda`) dựng được như cũ mà không cần biết gì về CUDA.
    // Đổ DLL vào đây bằng `node scripts/stage-cuda-redist.mjs`.
    let _ = std::fs::create_dir_all(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("cuda-redist"),
    );
    // Tương tự cho 4 DLL runtime VC++ app-local (QD-VCRT, phương án A): tạo sẵn
    // thư mục rỗng để `cargo check --workspace` (kể cả trên Linux/macOS) không lỗi
    // `ResourcePathNotFound` khi chưa chạy `scripts/stage-vc-runtime.mjs`.
    let _ = std::fs::create_dir_all(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("vc-runtime"),
    );

    // Chặn lỗi rust-lang/rust#165915 (QD-WAITONADDRESS) trên Rust 1.100+ Windows MSVC:
    // `tauri-plugin-stronghold` -> `stronghold-runtime 2.0.1` kéo theo
    // `windows_x86_64_msvc 0.36.1`, mà `windows.lib` của nó ánh xạ nhầm
    // `WaitOnAddress` / `WakeByAddress*` vào `vertdll.dll` (gây `0xc0000005`).
    // Cần CẢ `rustc-link-lib=synchronization` (đặt `synchronization.lib` ở đầu dòng
    // lệnh `link.exe`, trước mọi `.rlib`/`windows.lib`) LẪN `/INCLUDE:__imp_*`
    // (gieo sẵn 3 ký hiệu vào bảng unresolved trước Pass 1; nếu chỉ có `rustc-link-lib`
    // thì `link.exe` bỏ qua `synchronization.lib` vì `libstd.rlib` chưa được đọc tới,
    // rồi vẫn lấy nhầm từ `windows.lib` 0.36.1).
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-lib=synchronization");
        if matches!(
            std::env::var("CARGO_CFG_TARGET_ARCH").as_deref(),
            Ok("x86_64" | "aarch64")
        ) {
            println!("cargo:rustc-link-arg=/INCLUDE:__imp_WaitOnAddress");
            println!("cargo:rustc-link-arg=/INCLUDE:__imp_WakeByAddressSingle");
            println!("cargo:rustc-link-arg=/INCLUDE:__imp_WakeByAddressAll");
        }
        // QD-C36 (phương án b+a1): với bản CUDA trên Windows MSVC, delay-load
        // `nvcuda.dll` để máy không có driver NVIDIA vẫn khởi động tới `main()`,
        // `ggml_cuda_init()` trả 0 thiết bị rồi tự lùi về CPU thay vì chết câm
        // `0xC0000135` (`STATUS_DLL_NOT_FOUND`) trong trình nạp PE.
        println!("cargo:rerun-if-env-changed=CARGO_FEATURE_CUDA");
        if std::env::var_os("CARGO_FEATURE_CUDA").is_some() {
            println!("cargo:rustc-link-lib=delayimp");
            println!("cargo:rustc-link-arg=/DELAYLOAD:nvcuda.dll");
        }
    }

    // Tắt liên kết tĩnh VC++ runtime theo QD-VCRT (phương án A: đóng kèm 4 DLL động)
    // và QD-VCRT-STATIC. Từ `tauri-build` 2.7.6 / `tauri-utils` 2.10.4 mặc định
    // `staticVCRuntime` đổi sang `true`, gây split CRT với các crate C++ (`/MD`) và
    // sập `0xc0000005` trên bản debug MSVC. Không đặt trong `tauri.conf.json` vì
    // `@tauri-apps/cli` 2.11.2 trong `package-lock.json` chưa nhận khoá `build.windows`
    // (`Additional properties are not allowed ('windows' was unexpected)`).
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .windows_attributes(tauri_build::WindowsAttributes::new().static_vc_runtime(false))
            .app_manifest(tauri_build::AppManifest::new().commands(&[
                "toggle_ghost_mode",
                "set_eco_mode",
                "update_interactive_zones",
                "open_dashboard",
                "open_setup",
                "vault_secret_present",
                "store_vault_secret",
                "delete_vault_secret",
                "voice_subscribe",
                "voice_mic_chunk",
                "voice_wake_probe",
                "voice_interrupt",
                "native_ipc_call",
                "native_ipc_call_stream",
                "get_global_shortcut_status",
                "get_timer_notification_enabled",
                "set_timer_notification_enabled",
            ])),
    )
    .expect("failed to build Tauri application manifest")
}
