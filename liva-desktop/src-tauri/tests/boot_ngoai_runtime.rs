//! Hồi quy: vỏ Tauri dựng `Boot` từ luồng chính, NGOÀI mọi runtime Tokio.
//!
//! `boot::build_app_state()` gọi `tokio::spawn` (actor LLM). Lõi chạy trong
//! `#[tokio::main]` nên không gặp, nhưng `liva_desktop_lib::run()` được gọi từ
//! một `fn main()` thường. Từ `f041c08` (21/09/2026) tới khi test này ra đời,
//! app desktop panic ngay lúc khởi động với "there is no reactor running" —
//! và không test nào thấy, vì mọi test khác của lõi đều chạy trong runtime.
//!
//! File riêng = tiến trình riêng: test đổi biến môi trường mà không đụng test
//! khác đang chạy song song.

use std::path::PathBuf;

fn thu_muc_tam() -> PathBuf {
    std::env::temp_dir().join(format!("liva-boot-ngoai-runtime-{}", std::process::id()))
}

#[test]
fn build_boot_tu_luong_khong_co_runtime_khong_panic() {
    let tam = thu_muc_tam();
    // DB trong bộ nhớ và mọi đường model trỏ vào chỗ không tồn tại: test không
    // được đụng dữ liệu thật của người dùng, cũng không được nạp model vài GB.
    std::env::set_var("LIVA_DB_IN_MEMORY", "1");
    std::env::set_var("LIVA_DB_PATH", tam.join("structured_memory.sqlite"));
    std::env::set_var("LIVA_LLM_MODEL_DIR", tam.join("khong-co-llm"));
    std::env::set_var("LIVA_STT_MODEL_DIR", tam.join("khong-co-stt"));
    std::env::set_var("LIVA_TTS_MODEL_PATH", tam.join("khong-co-tts.onnx"));
    std::env::set_var("LIVA_EMBEDDING_MODEL_DIR", tam.join("khong-co-embedding"));

    // Luồng mới tinh: chắc chắn chưa vào runtime Tokio nào, giống luồng chính
    // của app desktop lúc `main()` gọi `run()`.
    let ket_qua = std::thread::spawn(|| {
        liva_desktop_lib::build_boot()
            .map(|_| ())
            .map_err(|e| format!("{}: {}", e.context, e.detail))
    })
    .join();

    let _ = std::fs::remove_dir_all(&tam);

    match ket_qua {
        Err(_) => {
            panic!("build_boot() panic khi gọi ngoài runtime Tokio (xem log panic phía trên)")
        }
        Ok(Err(loi)) => panic!("build_boot() trả lỗi thay vì dựng được Boot: {loi}"),
        Ok(Ok(())) => {}
    }
}
