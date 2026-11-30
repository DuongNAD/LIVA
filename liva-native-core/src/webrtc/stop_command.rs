//! R5-2: lệnh dừng ngắn ("dừng", "thôi", "stop"…) lúc Lyra đang nói.
//!
//! N24 chỉ coi là ngắt lời khi thời lượng tiếng nói thật vượt ngưỡng nên câu
//! một âm tiết bị bỏ. Khi một đoạn ngắn đã KẾT THÚC lúc `TtsSpeaking`, actor
//! chạy STT một lần trên đoạn đó và hỏi module này: cả câu có đúng là một lệnh
//! dừng không. Module chỉ chứa hằng và hàm thuần để test không cần model.
//!
//! So khớp giữ nguyên dấu thanh: chỉ hạ chữ thường, gộp NFC, bỏ dấu câu. Không
//! bỏ dấu thanh vì "dừng" (dừng lại) và "đúng" (tiếng đệm xác nhận) cùng thành
//! "dung" khi bỏ dấu. Dạng không dấu chỉ có mặt trong danh sách khi không trùng
//! từ khác ("dung lai", "thoi di", "im di", "stop").

use unicode_normalization::UnicodeNormalization;

/// Cả câu phải bằng đúng một mục (sau chuẩn hoá) mới là lệnh dừng.
pub const STOP_COMMANDS: &[&str] = &[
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
    "dung lai",
    "thoi di",
    "im di",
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
    "ừ",
    "ừm",
    "ờ",
    "ừ ừ",
    "à",
    "ồ",
    "vâng",
    "dạ",
    "ok",
    "okay",
    "uh",
    "uh huh",
    "mm",
    "hmm",
    "đúng",
    "đúng rồi",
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

/// Bản chép có phải tiếng vọng của mệnh đề Lyra đang phát không: chuỗi từ của
/// nó nằm trọn (liền nhau) trong một mệnh đề. Bảo thủ: lệnh trùng một từ trong
/// câu Lyra đang nói thì không ngắt.
pub fn echoes_spoken<S: AsRef<str>>(transcript: &str, spoken_clauses: &[S]) -> bool {
    let t = normalize(transcript);
    if t.is_empty() {
        return false;
    }
    let tw: Vec<&str> = t.split(' ').collect();
    spoken_clauses.iter().any(|c| {
        let cn = normalize(c.as_ref());
        let cw: Vec<&str> = cn.split(' ').collect();
        cw.windows(tw.len()).any(|w| w == tw.as_slice())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_list_content_is_locked() {
        assert_eq!(STOP_COMMANDS.len(), 22);
        for must in ["dừng", "thôi", "stop", "dừng lại", "đủ rồi"] {
            assert!(STOP_COMMANDS.contains(&must), "{must}");
        }
        assert_eq!(BACKCHANNELS.len(), 18);
        for must in ["ừ", "ừm", "vâng", "dạ", "ok", "đúng"] {
            assert!(BACKCHANNELS.contains(&must), "{must}");
        }
        for c in STOP_COMMANDS {
            assert!(!BACKCHANNELS.contains(c), "trùng hai danh sách: {c}");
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
    fn tone_marks_are_not_folded() {
        // "đúng" (xác nhận) không được thành "dừng".
        assert_ne!(classify("đúng"), StopCheck::Command);
        assert_ne!(classify("dung"), StopCheck::Command);
    }

    #[test]
    fn decomposed_unicode_is_composed() {
        let decomposed = "du\u{031B}\u{0300}ng"; // "dừng" dạng tổ hợp
        assert_eq!(classify(decomposed), StopCheck::Command);
    }

    #[test]
    fn echo_of_spoken_clause_detected() {
        let spoken = ["Mình sẽ dừng ở đây nhé.", "Còn gì nữa không?"];
        assert!(echoes_spoken("dừng", &spoken));
        assert!(echoes_spoken("Ở đây nhé", &spoken));
        assert!(!echoes_spoken("thôi", &spoken));
        assert!(!echoes_spoken("", &spoken));
        let none: [&str; 0] = [];
        assert!(!echoes_spoken("dừng", &none));
    }
}
