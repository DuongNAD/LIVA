fn main() {
    println!("cargo:rerun-if-env-changed=CARGO_FEATURE_CUDA");
    println!("cargo:rerun-if-env-changed=CARGO_CFG_TARGET_ENV");

    // QD-C36 (phương án b+a1): với bản CUDA trên Windows MSVC, gắn
    // `/DELAYLOAD:nvcuda.dll` cho các binary của `liva-native-core` (gồm
    // `liva-native-core.exe`) để máy không có driver NVIDIA không chết câm
    // `0xC0000135` (`STATUS_DLL_NOT_FOUND`) trước `main()` mà rơi về CPU sạch.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
        && std::env::var_os("CARGO_FEATURE_CUDA").is_some()
    {
        println!("cargo:rustc-link-lib=delayimp");
        println!("cargo:rustc-link-arg=/DELAYLOAD:nvcuda.dll");
    }
}
