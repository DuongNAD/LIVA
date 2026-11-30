//! R6-5 điều kiện (2): log mức `info` trở lên không chứa lời người dùng hay nội
//! dung báo cáo. Log file nay nằm trên đĩa và người dùng có thể gửi đi khi báo
//! lỗi, nên một chuỗi riêng tư đi qua lượt chat/ghi báo cáo không được lọt vào đó.
//!
//! Subscriber cục bộ (không đặt global) chạy trên runtime một luồng, nên mọi
//! task sinh ra trong lượt đều ghi vào cùng bộ đệm.

use liva_native_core::reports::{PushConfig, PushTarget, ReportLevel, record_with};
use liva_native_core::{AppState, handle_command};
use serde_json::json;
use std::io::Write;
use std::sync::{Arc, Mutex};
use tracing_subscriber::fmt::MakeWriter;

const BI_MAT: &str = "BÍ-MẬT-12345";

#[derive(Clone, Default)]
struct Buffer(Arc<Mutex<Vec<u8>>>);

struct BufferWriter(Arc<Mutex<Vec<u8>>>);

impl Write for BufferWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().expect("buffer").extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for Buffer {
    type Writer = BufferWriter;
    fn make_writer(&'a self) -> Self::Writer {
        BufferWriter(Arc::clone(&self.0))
    }
}

fn state() -> Arc<AppState> {
    let capturer = Arc::new(liva_native_core::vision::capture::MockScreenCapturer::new(
        64,
        64,
        liva_native_core::vision::capture::PixelFormat::Rgba,
    ));
    Arc::new(AppState {
        db: liva_native_core::db::DatabasePool::new_in_memory().expect("in-memory db"),
        crypto: liva_native_core::crypto::EncryptionEngine::new("00000000000000000000000000000000"),
        stt: tokio::sync::Mutex::new(liva_native_core::stt::SttManager::new("non_existent_dir")),
        tts: tokio::sync::Mutex::new(None),
        tts_player: liva_native_core::tts::audio::TtsAudioPlayer::new(None),
        llm: AppState::mock_llm(),
        vad: tokio::sync::Mutex::new(None),
        denoiser: tokio::sync::Mutex::new(None),
        turn_shadow: tokio::sync::Mutex::new(None),
        aec: tokio::sync::Mutex::new(None),
        mcp_server: Arc::new(liva_native_core::mcp::server::NativeMcpServer::new(
            "test_vault",
        )),
        embedder: AppState::empty_embedder(),
        vision: tokio::sync::Mutex::new(liva_native_core::vision::VisionManager::new(
            capturer,
            liva_native_core::vision::VisionConfig::default(),
        )),
        active_recall: Arc::new(liva_native_core::active_recall::ActiveRecallManager::new()),
        cua: AppState::mock_cua(),
    })
}

/// Chạy `lam` dưới subscriber thu log từ mức INFO trở lên; trả toàn bộ log.
fn thu_log<F, Fut>(lam: F) -> String
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = ()>,
{
    let buffer = Buffer::default();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::INFO)
        .with_ansi(false)
        .with_writer(buffer.clone())
        .finish();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    tracing::subscriber::with_default(subscriber, || {
        rt.block_on(async {
            lam().await;
            // Cho các task nền (ghi sổ lượt, ký ức) kịp chạy và kịp log.
            tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        });
    });
    let bytes = buffer.0.lock().expect("buffer").clone();
    String::from_utf8_lossy(&bytes).into_owned()
}

#[test]
fn log_info_khong_chua_loi_nguoi_dung_trong_luot_chat_va_bao_cao() {
    let log = thu_log(|| async {
        let s = state();

        // Lượt chat không có model: đường "No model loaded".
        let res = handle_command(
            s.clone(),
            "chat:completion",
            json!({ "messages": [{ "role": "user", "content": format!("kể tôi nghe {BI_MAT}") }] }),
            None,
            None,
        )
        .await;
        assert!(res.is_err(), "không có model thì lượt chat phải lỗi");

        // Ghi báo cáo có tiêu đề và nội dung riêng tư.
        record_with(
            &s,
            "test",
            ReportLevel::Info,
            &format!("tiêu đề {BI_MAT}"),
            &format!("nội dung {BI_MAT}"),
            "test",
            PushConfig::default(),
            PushTarget::default(),
        )
        .await
        .expect("record");
    });

    assert!(
        !log.contains(BI_MAT),
        "log mức info trở lên lộ chuỗi riêng tư:\n{log}"
    );
}

#[test]
fn bo_thu_log_that_su_bat_duoc_log_info() {
    // Đối chứng: nếu bộ thu hỏng thì test trên xanh giả.
    let log = thu_log(|| async {
        tracing::info!("dong-doi-chung");
    });
    assert!(log.contains("dong-doi-chung"));
}
