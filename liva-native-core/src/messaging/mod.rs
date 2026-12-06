//! Nhắn tin ra ngoài: danh bạ → bản nháp → **xác nhận** → gửi.
//!
//! Bốn chặng, và chặng thứ ba không bỏ qua được. Xem [`outbox`] để biết vì sao.
//!
//! ## Bản đồ
//!
//! - [`contacts`] — tên người → địa chỉ đích. Ánh xạ này là mảnh còn thiếu khiến
//!   "nhắn cho Minh Hiến" trước đây không có đường nào tới lệnh gửi.
//! - [`outbox`] — hộp chờ xác nhận. Giữ chữ, không gửi.
//! - [`send`] — cửa ra duy nhất, và nó chỉ nhận [`outbox::Draft`], thứ chỉ lấy
//!   được bằng [`outbox::take`].
//!
//! ## Vì sao `send` nhận `Draft` chứ không nhận `(handle, text)`
//!
//! Để bất biến "không gửi nếu chưa xác nhận" được **kiểu dữ liệu** giữ hộ, chứ
//! không phải trông vào kỷ luật của người gọi. Muốn gọi `send` thì phải có
//! `Draft`; muốn có `Draft` thì phải `take` từ hộp; `take` chỉ thành công một
//! lần và chỉ khi chưa hết hạn. Người viết lệnh mới sau này không cần đọc tài
//! liệu này mới làm đúng.

pub mod contacts;
pub mod outbox;
mod voice_dialogue;

pub use voice_dialogue::{VoiceMessageAction, VoiceMessageDialogue};

use contacts::Platform;
use outbox::Draft;

/// Gửi một bản nháp **đã được xác nhận**.
///
/// Trả về câu mô tả việc đã làm, để lớp lệnh trả thẳng cho UI.
pub async fn send(draft: Draft) -> Result<String, String> {
    match draft.platform {
        Platform::Telegram => gui_telegram(&draft).await,
        Platform::Messenger => crate::integrations::messenger::send(&draft.handle, &draft.text)
            .await
            .map(|_| format!("Đã gửi Messenger cho {}", draft.display_name)),
    }
}

/// Gửi qua Telegram Bot API, **chờ kết quả**.
///
/// Khác chỗ cũ ở đúng một điểm, và điểm đó là cả vấn đề: `commands/integrations.rs`
/// `tokio::spawn` lời gọi rồi trả `{"success": true}` ngay, nên "thành công" chỉ
/// có nghĩa *"token có tồn tại"*. Ở đây `await` để `Ok` có nghĩa **Telegram đã
/// nhận tin**. Với một hành động không hoàn tác được thì báo sai chiều đó —
/// nói đã gửi trong khi chưa — là kiểu sai tệ nhất: người dùng tưởng bạn mình
/// đã đọc rồi.
async fn gui_telegram(draft: &Draft) -> Result<String, String> {
    use teloxide::prelude::Requester;

    let chat_id: i64 = draft.handle.parse().map_err(|_| {
        format!(
            "chat id '{}' không phải số — danh bạ hỏng, sửa lại bằng contacts:upsert",
            draft.handle
        )
    })?;

    let token = zeroize::Zeroizing::new(
        std::env::var("TELEGRAM_BOT_TOKEN")
            .map_err(|_| "Thiếu TELEGRAM_BOT_TOKEN — chưa cấu hình bot Telegram".to_string())?,
    );

    teloxide::prelude::Bot::new(token.as_str())
        .send_message(teloxide::prelude::ChatId(chat_id), &draft.text)
        .await
        .map_err(|e| format_messaging_telegram_error(&e.to_string(), &token))?;

    Ok(format!("Đã gửi Telegram cho {}", draft.display_name))
}

fn format_messaging_telegram_error(raw_err: &str, token: &str) -> String {
    format!(
        "Telegram từ chối: {}",
        crate::telegram::redact_bot_token(raw_err, Some(token))
    )
}

#[cfg(test)]
mod tests {
    use super::format_messaging_telegram_error;

    #[test]
    fn sec_a2_02_messaging_telegram_error_che_token() {
        let token = "123456789:AAH_FAKE_MESSAGING_SECRET";
        let raw = format!(
            "network error calling https://api.telegram.org/bot{token}/sendMessage (raw={token})"
        );
        let msg = format_messaging_telegram_error(&raw, token);
        assert!(
            !msg.contains(token),
            "thông báo lỗi Telegram không được chứa token thô: {msg}"
        );
        assert!(
            !msg.contains("/bot123456789:"),
            "đường dẫn /bot<id>:<token> phải bị che: {msg}"
        );
        assert!(msg.contains("[REDACTED]"), "phải có dấu che: {msg}");
    }
}
