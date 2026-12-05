//! R5-2: lệnh dừng ngắn ("dừng", "thôi", "stop"…) lúc Lyra đang nói.
//!
//! N24 chỉ coi là ngắt lời khi thời lượng tiếng nói thật vượt ngưỡng nên câu
//! một âm tiết bị bỏ. Khi một đoạn ngắn đã KẾT THÚC lúc `TtsSpeaking`, actor
//! chạy STT một lần trên đoạn đó và hỏi module này: cả câu có đúng là một lệnh
//! dừng không. Module chỉ chứa hằng và hàm thuần để test không cần model.
//!
//! So khớp giữ nguyên dấu thanh: chỉ hạ chữ thường, gộp NFC, bỏ dấu câu. Không
//! bỏ dấu thanh tự động trên mọi từ vì "dừng" (dừng lại) và "đúng" (tiếng đệm
//! xác nhận) cùng thành "dung" khi bỏ dấu. Mọi dạng không dấu không mơ hồ của
//! lệnh dừng tiếng Việt ("dung lai", "dung di", "ngung", "ngung lai", "thoi",
//! "thoi di", "thoi nhe", "du roi", "im di", "im lang", "im lang di") đều có
//! mặt tường minh trong `STOP_COMMANDS`, còn "dung" đứng một mình cố ý bị loại
//! để không ngắt nhầm "đúng".

use unicode_normalization::UnicodeNormalization;

/// Cả câu phải bằng đúng một mục (sau chuẩn hoá) mới là lệnh dừng.
pub const STOP_COMMANDS: &[&str] = &[
    // Tiếng Việt có dấu (12)
    "dừng",
    "dừng lại",
    "dừng đi",
    "ngừng",
    "ngừng lại",
    "thôi",
    "thôi đi",
    "thôi nhé",
    "đủ rồi",
    "im đi",
    "im lặng",
    "im lặng đi",
    // Tiếng Việt không dấu không mơ hồ (11 — cố ý loại "dung" vì trùng "đúng")
    "dung lai",
    "dung di",
    "ngung",
    "ngung lai",
    "thoi",
    "thoi di",
    "thoi nhe",
    "du roi",
    "im di",
    "im lang",
    "im lang di",
    // Tiếng Anh (7)
    "stop",
    "stop it",
    "stop talking",
    "that's enough",
    "enough",
    "be quiet",
    "shut up",
];

/// Tiếng đệm / xác nhận: không bao giờ là lệnh dừng, TTS chạy tiếp.
pub const BACKCHANNELS: &[&str] = &[
    // Tiếng Việt có dấu
    "ừ",
    "ừm",
    "ờ",
    "ừ ừ",
    "à",
    "ồ",
    "vâng",
    "dạ",
    "đúng",
    "đúng rồi",
    // Tiếng Việt không dấu không mơ hồ
    "vang",
    "da",
    "dung roi",
    "um",
    // Tiếng Anh / cảm thán chung
    "ok",
    "okay",
    "uh",
    "uh huh",
    "mm",
    "hmm",
    "yeah",
    "yes",
];

/// Đoạn ngắn lúc `TtsSpeaking` dài hơn chừng này thì không chạy STT lệnh dừng
/// (lệnh một hai âm tiết; chặn chi phí STT trên đoạn lạ). Chọn tay, chưa đo;
/// tính bằng mẫu ở 16 kHz.
pub const STOP_CHECK_MAX_SAMPLES: usize = 2 * 16_000;

/// Kết quả phân loại bản chép của đoạn ngắn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopCheck {
    /// Cả câu là lệnh dừng.
    Command,
    /// Tiếng đệm: không ngắt.
    Backchannel,
    /// Rỗng hoặc câu khác: giữ hành vi N24.
    Other,
}

/// Chữ thường + NFC, ký tự không phải chữ/số thành khoảng trắng (giữ `'`),
/// gộp khoảng trắng.
pub fn normalize(text: &str) -> String {
    let lowered: String = text.nfc().collect::<String>().to_lowercase();
    let spaced: String = lowered
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '\'' {
                c
            } else {
                ' '
            }
        })
        .collect();
    spaced.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Phân loại bản chép của một đoạn ngắn.
pub fn classify(transcript: &str) -> StopCheck {
    let n = normalize(transcript);
    if n.is_empty() {
        return StopCheck::Other;
    }
    let hit = |list: &[&str]| list.iter().any(|c| normalize(c) == n);
    if hit(STOP_COMMANDS) {
        StopCheck::Command
    } else if hit(BACKCHANNELS) {
        StopCheck::Backchannel
    } else {
        StopCheck::Other
    }
}

/// Bỏ dấu tiếng Việt (chuyển `đ`/`Đ` thành `d` và loại dấu tổ hợp Unicode
/// `U+0300..=U+036F` sau khi tách NFD). Chỉ dùng cho bước chống tiếng vọng khi
/// bản chép STT không có dấu (`t.is_ascii()`), không dùng cho `classify`.
fn strip_vietnamese_diacritics(text: &str) -> String {
    text.nfd()
        .filter(|c| !('\u{0300}'..='\u{036F}').contains(c))
        .map(|c| match c {
            'đ' | 'Đ' => 'd',
            other => other,
        })
        .collect()
}

/// Bản chép có phải tiếng vọng của mệnh đề Lyra đang phát không: chuỗi từ của
/// nó nằm trọn (liền nhau) trong một mệnh đề. Bảo thủ: lệnh trùng một từ trong
/// câu Lyra đang nói thì không ngắt. Nếu bản chép STT không có dấu (ASCII, ví
/// dụ `"dung lai"`), so thêm với mệnh đề đã bỏ dấu để tiếng vọng mất dấu vẫn bị
/// chặn, trong khi lệnh có dấu (`"dừng"`) không bị chặn nhầm bởi từ khác dấu
/// (`"đúng"`).
pub fn echoes_spoken<S: AsRef<str>>(transcript: &str, spoken_clauses: &[S]) -> bool {
    let t = normalize(transcript);
    if t.is_empty() {
        return false;
    }
    let tw: Vec<&str> = t.split(' ').collect();
    let fold_for_ascii = t.is_ascii();
    spoken_clauses.iter().any(|c| {
        let cn = normalize(c.as_ref());
        let cw: Vec<&str> = cn.split(' ').collect();
        if cw.windows(tw.len()).any(|w| w == tw.as_slice()) {
            return true;
        }
        if fold_for_ascii {
            let folded = normalize(&strip_vietnamese_diacritics(c.as_ref()));
            let fw: Vec<&str> = folded.split(' ').collect();
            return fw.windows(tw.len()).any(|w| w == tw.as_slice());
        }
        false
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_list_content_is_locked() {
        assert_eq!(STOP_COMMANDS.len(), 30);
        for must in [
            "dừng",
            "dừng lại",
            "dừng đi",
            "ngừng",
            "ngừng lại",
            "thôi",
            "đủ rồi",
            "dung lai",
            "dung di",
            "ngung",
            "ngung lai",
            "thoi",
            "thoi di",
            "thoi nhe",
            "du roi",
            "im di",
            "im lang",
            "im lang di",
            "stop",
        ] {
            assert!(STOP_COMMANDS.contains(&must), "{must}");
        }
        assert_eq!(BACKCHANNELS.len(), 22);
        for must in [
            "ừ",
            "ừm",
            "vâng",
            "dạ",
            "ok",
            "đúng",
            "đúng rồi",
            "vang",
            "da",
            "dung roi",
            "um",
        ] {
            assert!(BACKCHANNELS.contains(&must), "{must}");
        }
        for (i, c) in STOP_COMMANDS.iter().enumerate() {
            assert!(!BACKCHANNELS.contains(c), "trùng hai danh sách: {c}");
            assert!(
                !STOP_COMMANDS[..i].contains(c),
                "lặp trong STOP_COMMANDS: {c}"
            );
        }
        for (i, b) in BACKCHANNELS.iter().enumerate() {
            assert!(
                !BACKCHANNELS[..i].contains(b),
                "lặp trong BACKCHANNELS: {b}"
            );
        }
    }

    #[test]
    fn classify_matches_whole_sentence_only() {
        assert_eq!(classify("Dừng!"), StopCheck::Command);
        assert_eq!(classify("  THÔI. "), StopCheck::Command);
        assert_eq!(classify("Stop"), StopCheck::Command);
        assert_eq!(classify("dừng lại đi"), StopCheck::Other);
        assert_eq!(classify("thôi đừng nói nữa"), StopCheck::Other);
        assert_eq!(classify("ừ"), StopCheck::Backchannel);
        assert_eq!(classify("Đúng"), StopCheck::Backchannel);
        assert_eq!(classify(""), StopCheck::Other);
        assert_eq!(classify("  ."), StopCheck::Other);
    }

    #[test]
    fn accented_and_unaccented_vietnamese_commands_are_recognized() {
        for cmd in [
            "dừng",
            "dừng lại",
            "dừng đi",
            "ngừng",
            "ngừng lại",
            "thôi",
            "thôi đi",
            "thôi nhé",
            "đủ rồi",
            "im đi",
            "im lặng",
            "im lặng đi",
            "Dung lai!",
            "dung di",
            "ngung",
            "NGUNG LAI.",
            "thoi",
            "thoi di",
            "thoi nhe",
            "du roi",
            "im di",
            "im lang",
            "im lang di",
        ] {
            assert_eq!(
                classify(cmd),
                StopCheck::Command,
                "lệnh dừng phải được nhận: {cmd}"
            );
        }
        for bc in [
            "ừ",
            "vâng",
            "dạ",
            "đúng",
            "đúng rồi",
            "vang",
            "da",
            "dung roi",
            "um",
        ] {
            assert_eq!(
                classify(bc),
                StopCheck::Backchannel,
                "tiếng đệm phải là Backchannel: {bc}"
            );
        }
    }

    #[test]
    fn tone_marks_are_not_folded() {
        // "đúng" (xác nhận) không được thành "dừng".
        assert_ne!(classify("đúng"), StopCheck::Command);
        assert_ne!(classify("dung"), StopCheck::Command);
        assert_eq!(classify("dung"), StopCheck::Other);
    }

    #[test]
    fn decomposed_unicode_is_composed() {
        let decomposed = "du\u{031B}\u{0300}ng"; // "dừng" dạng tổ hợp
        assert_eq!(classify(decomposed), StopCheck::Command);
    }

    #[test]
    fn echo_of_spoken_clause_detected() {
        let spoken = ["Mình sẽ dừng lại ở đây nhé.", "Còn gì nữa không?"];
        assert!(echoes_spoken("dừng", &spoken));
        assert!(echoes_spoken("dừng lại", &spoken));
        assert!(echoes_spoken("dung lai", &spoken));
        assert!(echoes_spoken("Ở đây nhé", &spoken));
        assert!(!echoes_spoken("thôi", &spoken));
        assert!(!echoes_spoken("", &spoken));
        let none: [&str; 0] = [];
        assert!(!echoes_spoken("dừng", &none));
        // Lệnh có dấu "dừng" không bị coi là tiếng vọng của "đúng".
        let ack_spoken = ["Câu trả lời đó đúng rồi."];
        assert!(!echoes_spoken("dừng", &ack_spoken));
        assert!(echoes_spoken("du roi", &["Như vậy là đủ rồi."]));
    }
}
