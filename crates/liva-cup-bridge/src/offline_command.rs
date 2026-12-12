//! Bộ chuẩn hoá và phân tích câu lệnh tiếng Việt ngoại tuyến cho Cốc Lyra (N44 bước 1 / K89).
//!
//! Thiết kế theo `test_runs/liva-dell_K82_report.md` §3:
//! - Thuần Rust, tất định, không dùng `unsafe`, không thêm phụ thuộc ngoài `std`.
//! - Chưa nối vào `main.rs` hay bất kỳ luồng chạy nào (bước nối ASR, `wpctl`, đồng hồ
//!   hẹn giờ và hiển thị trên `cup.html` nằm ở các thẻ sau K77 và đo thực địa trên Pi 5).
//! - Phủ 3 nhóm lệnh N44:
//!   1. Hỏi giờ (`OfflineCommand::GetTime`)
//!   2. Chỉnh âm lượng loa (`OfflineCommand::Volume`)
//!   3. Hẹn giờ cục bộ (`OfflineCommand::Timer`)
//! - Ưu tiên từ chối an toàn (`None`) với câu mơ hồ, câu ngoài phạm vi, hoặc giá trị
//!   vượt biên (`5 s..=24 h` cho hẹn giờ, `0..=100` cho âm lượng).

/// Ngưỡng giới hạn độ dài chuỗi đầu vào (byte) để tránh xử lý văn bản bất thường.
const MAX_INPUT_BYTES: usize = 512;

/// Thời lượng hẹn giờ tối thiểu được phép (5 giây).
pub const MIN_TIMER_SECS: u32 = 5;

/// Thời lượng hẹn giờ tối đa được phép (24 giờ = 86 400 giây).
pub const MAX_TIMER_SECS: u32 = 24 * 60 * 60;

/// Mức tăng/giảm âm lượng tương đối mặc định (15%).
pub const DEFAULT_VOLUME_DELTA: i8 = 15;

/// Mức âm lượng tối thiểu (%) và tối đa (%).
pub const MIN_VOLUME_PERCENT: u8 = 0;
pub const MAX_VOLUME_PERCENT: u8 = 100;

/// Ý định câu lệnh ngoại tuyến đã phân tích thành công.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OfflineCommand {
    /// Lệnh 1 (K82 §3.1): hỏi giờ hiện tại (và các câu cùng ý định ngày/thứ).
    GetTime,
    /// Lệnh 2 (K82 §3.2): chỉnh âm lượng loa cốc.
    Volume(VolumeCommand),
    /// Lệnh 3 (K82 §3.3): hẹn giờ / đếm ngược cục bộ.
    Timer(TimerCommand),
}

/// Chi tiết thao tác âm lượng loa (tách biệt hoàn toàn với nút tắt mic phần cứng).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VolumeCommand {
    /// Tăng (`+15`) hoặc giảm (`-15`) tương đối theo phần trăm.
    Delta(i8),
    /// Đặt mức âm lượng cụ thể trong khoảng `0..=100`.
    SetPercent(u8),
    /// Tắt (`true`) hoặc bật (`false`) tiếng loa.
    SetOutputMute(bool),
}

/// Chi tiết thao tác hẹn giờ cục bộ trên cốc.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimerCommand {
    /// Đặt hẹn giờ mới với thời lượng nằm trong `MIN_TIMER_SECS..=MAX_TIMER_SECS`.
    Set { duration_secs: u32 },
    /// Kiểm tra hẹn giờ còn bao lâu.
    Query,
    /// Huỷ hẹn giờ hiện tại.
    Cancel,
    /// Tắt chuông báo đang kêu.
    DismissAlarm,
}

/// Phân tích chuỗi văn bản tiếng Việt từ ASR ngoại tuyến thành `Option<OfflineCommand>`.
///
/// Trả về `None` nếu câu rỗng, vượt quá giới hạn an toàn, mơ hồ (ví dụ chỉ nói *"tắt"*),
/// hoặc nằm ngoài 3 nhóm lệnh N44.
pub fn parse_offline_command(input: &str) -> Option<OfflineCommand> {
    if input.len() > MAX_INPUT_BYTES {
        return None;
    }

    let raw_lower = input.to_lowercase();
    let raw_has_nho_remember = raw_lower.contains("nhớ") && !raw_lower.contains("nhỏ");

    let owned_tokens = normalize_to_tokens(input);
    if owned_tokens.is_empty() {
        return None;
    }

    let token_refs: Vec<&str> = owned_tokens.iter().map(String::as_str).collect();
    let trimmed = strip_polite_fillers(&token_refs);
    if trimmed.is_empty() {
        return None;
    }

    // Thứ tự ưu tiên: Timer trước GetTime vì câu hẹn giờ chứa từ "giờ" và "mấy".
    if let Some(timer_cmd) = parse_timer_command(trimmed) {
        return Some(OfflineCommand::Timer(timer_cmd));
    }

    if let Some(vol_cmd) = parse_volume_command(trimmed, raw_has_nho_remember) {
        return Some(OfflineCommand::Volume(vol_cmd));
    }

    if is_get_time_command(trimmed) {
        return Some(OfflineCommand::GetTime);
    }

    None
}

/// Chuẩn hoá chuỗi đầu vào sang danh sách token chữ thường không dấu ASCII.
///
/// - Xử lý cả ký tự tiếng Việt dựng sẵn (NFC) lẫn dấu tổ hợp (NFD `\u{0300}..=\u{036F}`).
/// - Giữ dấu `-` đi liền trước chữ số để số âm (ví dụ `"-5"`) bị bắt và từ chối rõ ràng.
/// - Giữ dấu `.` nằm giữa hai chữ số để số thập phân (ví dụ `"4.5"`) không bị tách nhầm thành hai số.
/// - Mở rộng `%` thành hai token `"phan"`, `"tram"`.
/// - Ngoại lệ duy nhất còn dấu: từ `"sáu"` (số 6) viết có dấu giữ nguyên token [`SAU_SO_SAU`],
///   vì bỏ dấu xong nó trùng từ nối `"sau"` và bị cắt mất ở tiền tố hẹn giờ
///   (`"hẹn giờ sáu mươi giây"` từng ra 10 s). Câu không dấu vẫn mơ hồ và giữ cách đọc cũ.
fn normalize_to_tokens(input: &str) -> Vec<String> {
    let chars: Vec<char> = input.chars().collect();
    let mut normalized = String::with_capacity(input.len() + 16);
    // Bản song song giữ chữ thường còn dấu, khoảng trắng đúng chỗ với `normalized`,
    // chỉ dùng để nhận ra `"sáu"`.
    let mut accented = String::with_capacity(input.len() + 16);

    for (idx, &ch) in chars.iter().enumerate() {
        if ('\u{0300}'..='\u{036F}').contains(&ch) {
            // NFD: dấu sắc tổ hợp sau `a` ghi lại thành `á` trong bản còn dấu.
            if ch == '\u{0301}' && accented.ends_with('a') {
                accented.pop();
                accented.push('á');
            }
            continue;
        }
        if ch == '%' {
            normalized.push_str(" phan tram ");
            accented.push_str(" phan tram ");
            continue;
        }
        if (ch == '-' || ch == '−')
            && chars.get(idx + 1).is_some_and(|next| next.is_ascii_digit())
            && !chars
                .get(idx.wrapping_sub(1))
                .is_some_and(|prev| prev.is_alphanumeric())
        {
            normalized.push_str(" -");
            accented.push_str(" -");
            continue;
        }
        if ch == '.'
            && idx > 0
            && chars[idx - 1].is_ascii_digit()
            && chars.get(idx + 1).is_some_and(|next| next.is_ascii_digit())
        {
            normalized.push('.');
            accented.push('.');
            continue;
        }
        if let Some(ascii) = fold_vietnamese_char(ch) {
            normalized.push(ascii);
            accented.push(ch.to_lowercase().next().unwrap_or(ascii));
        } else {
            normalized.push(' ');
            accented.push(' ');
        }
    }

    normalized
        .split_whitespace()
        .zip(accented.split_whitespace())
        .map(|(tok, acc)| {
            if tok == "sau" && acc == SAU_SO_SAU {
                SAU_SO_SAU.to_owned()
            } else {
                tok.to_owned()
            }
        })
        .collect()
}

/// Token dành riêng cho số 6 viết có dấu (`"sáu"`), khác từ nối `"sau"`.
/// Không token ASCII nào trùng được với nó.
const SAU_SO_SAU: &str = "sáu";

/// Chuyển một ký tự chữ/số tiếng Việt (hoa hoặc thường, có dấu hoặc không dấu) sang ASCII thường.
fn fold_vietnamese_char(ch: char) -> Option<char> {
    if ch.is_ascii_alphanumeric() {
        return Some(ch.to_ascii_lowercase());
    }
    let mapped = match ch {
        'à' | 'á' | 'ả' | 'ã' | 'ạ' | 'À' | 'Á' | 'Ả' | 'Ã' | 'Ạ' | 'ă' | 'ằ' | 'ắ' | 'ẳ' | 'ẵ'
        | 'ặ' | 'Ă' | 'Ằ' | 'Ắ' | 'Ẳ' | 'Ẵ' | 'Ặ' | 'â' | 'ầ' | 'ấ' | 'ẩ' | 'ẫ' | 'ậ' | 'Â'
        | 'Ầ' | 'Ấ' | 'Ẩ' | 'Ẫ' | 'Ậ' => 'a',
        'đ' | 'Đ' => 'd',
        'è' | 'é' | 'ẻ' | 'ẽ' | 'ẹ' | 'È' | 'É' | 'Ẻ' | 'Ẽ' | 'Ẹ' | 'ê' | 'ề' | 'ế' | 'ể' | 'ễ'
        | 'ệ' | 'Ê' | 'Ề' | 'Ế' | 'Ể' | 'Ễ' | 'Ệ' => 'e',
        'ì' | 'í' | 'ỉ' | 'ĩ' | 'ị' | 'Ì' | 'Í' | 'Ỉ' | 'Ĩ' | 'Ị' => 'i',
        'ò' | 'ó' | 'ỏ' | 'õ' | 'ọ' | 'Ò' | 'Ó' | 'Ỏ' | 'Õ' | 'Ọ' | 'ô' | 'ồ' | 'ố' | 'ổ' | 'ỗ'
        | 'ộ' | 'Ô' | 'Ồ' | 'Ố' | 'Ổ' | 'Ỗ' | 'Ộ' | 'ơ' | 'ờ' | 'ớ' | 'ở' | 'ỡ' | 'ợ' | 'Ơ'
        | 'Ờ' | 'Ớ' | 'Ở' | 'Ỡ' | 'Ợ' => 'o',
        'ù' | 'ú' | 'ủ' | 'ũ' | 'ụ' | 'Ù' | 'Ú' | 'Ủ' | 'Ũ' | 'Ụ' | 'ư' | 'ừ' | 'ứ' | 'ử' | 'ữ'
        | 'ự' | 'Ư' | 'Ừ' | 'Ứ' | 'Ử' | 'Ữ' | 'Ự' => 'u',
        'ỳ' | 'ý' | 'ỷ' | 'ỹ' | 'ỵ' | 'Ỳ' | 'Ý' | 'Ỷ' | 'Ỹ' | 'Ỵ' => 'y',
        _ => return None,
    };
    Some(mapped)
}

/// Bỏ các cụm từ gọi tên / đệm lịch sự ở đầu và cuối câu theo điểm cố định.
///
/// Lưu ý: không cắt `"da"` ở cuối câu để bảo toàn cụm `"âm lượng tối đa"` (`["toi", "da"]`).
fn strip_polite_fillers<'a>(mut tokens: &'a [&'a str]) -> &'a [&'a str] {
    const LEADING_FILLERS: &[&[&str]] = &[
        &["xin", "chao", "lyra"],
        &["cho", "minh", "hoi"],
        &["cho", "toi", "hoi"],
        &["cho", "em", "hoi"],
        &["cho", "minh", "nho"],
        &["cho", "toi", "nho"],
        &["cho", "em", "nho"],
        &["lyra", "oi"],
        &["lyra", "a"],
        &["hey", "lyra"],
        &["oi", "lyra"],
        &["chao", "lyra"],
        &["xin", "chao"],
        &["cho", "hoi"],
        &["cho", "minh"],
        &["cho", "toi"],
        &["cho", "em"],
        &["giup", "minh"],
        &["giup", "toi"],
        &["giup", "em"],
        &["lam", "on"],
        &["vui", "long"],
        &["ban", "oi"],
        &["em", "oi"],
        &["anh", "oi"],
        &["chi", "oi"],
        &["co", "the"],
        &["lyra"],
        &["hay"],
        &["oi"],
        &["da"],
    ];

    const TRAILING_FILLERS: &[&[&str]] = &[
        &["xin", "cam", "on"],
        &["cam", "on", "lyra"],
        &["cam", "on"],
        &["nhe", "lyra"],
        &["nha", "lyra"],
        &["di", "lyra"],
        &["voi", "lyra"],
        &["a", "lyra"],
        &["oi", "lyra"],
        &["lyra", "oi"],
        &["lyra", "nhe"],
        &["lyra", "nha"],
        &["lyra", "a"],
        &["giup", "minh"],
        &["giup", "toi"],
        &["giup", "em"],
        &["cho", "minh"],
        &["cho", "toi"],
        &["cho", "em"],
        &["voi", "nhe"],
        &["voi", "nha"],
        &["voi", "a"],
        &["di", "nhe"],
        &["di", "nha"],
        &["di", "a"],
        &["nhe", "ban"],
        &["nha", "ban"],
        &["lyra"],
        &["nhe"],
        &["nha"],
        &["nhi"],
        &["di"],
        &["voi"],
        &["a"],
        &["oi"],
    ];

    loop {
        let mut changed = false;
        for prefix in LEADING_FILLERS {
            if let Some(rest) = tokens.strip_prefix(*prefix) {
                tokens = rest;
                changed = true;
                break;
            }
        }
        if changed {
            continue;
        }
        for suffix in TRAILING_FILLERS {
            if let Some(rest) = tokens.strip_suffix(*suffix) {
                tokens = rest;
                changed = true;
                break;
            }
        }
        if !changed {
            break;
        }
    }

    tokens
}

// ---------------------------------------------------------------------------
// Lệnh 1: Hỏi giờ (K82 §3.1)
// ---------------------------------------------------------------------------

fn is_get_time_command(tokens: &[&str]) -> bool {
    const PATTERNS: &[&[&str]] = &[
        &["may", "gio", "roi"],
        &["may", "gio"],
        &["bay", "gio", "la", "may", "gio"],
        &["bay", "gio", "la", "may", "gio", "roi"],
        &["bay", "gio", "may", "gio"],
        &["bay", "gio", "may", "gio", "roi"],
        &["gio", "la", "may", "gio"],
        &["gio", "la", "may", "gio", "roi"],
        &["gio", "may", "gio"],
        &["gio", "may", "gio", "roi"],
        &["hien", "tai", "may", "gio", "roi"],
        &["hien", "tai", "may", "gio"],
        &["hien", "tai", "la", "may", "gio"],
        &["hien", "tai", "la", "may", "gio", "roi"],
        &["xem", "gio"],
        &["doc", "gio"],
        &["bao", "gio"],
        &["cho", "xem", "gio"],
        &["mo", "dong", "ho"],
        &["xem", "dong", "ho"],
        // Mở rộng cùng ý định theo K82 §3.1
        &["hom", "nay", "ngay", "may"],
        &["hom", "nay", "la", "ngay", "may"],
        &["hom", "nay", "ngay", "bao", "nhieu"],
        &["hom", "nay", "thu", "may"],
        &["hom", "nay", "la", "thu", "may"],
    ];

    PATTERNS.contains(&tokens)
}

// ---------------------------------------------------------------------------
// Lệnh 2: Chỉnh âm lượng (K82 §3.2)
// ---------------------------------------------------------------------------

fn parse_volume_command(tokens: &[&str], raw_has_nho_remember: bool) -> Option<VolumeCommand> {
    const MUTE_ON: &[&[&str]] = &[
        &["tat", "tieng"],
        &["tat", "tieng", "loa"],
        &["tat", "am", "thanh"],
        &["tat", "am", "luong"],
        &["tat", "loa"],
        &["im", "lang"],
    ];
    if MUTE_ON.contains(&tokens) {
        return Some(VolumeCommand::SetOutputMute(true));
    }

    const MUTE_OFF: &[&[&str]] = &[
        &["bat", "tieng", "lai"],
        &["bat", "lai", "tieng"],
        &["bat", "tieng"],
        &["mo", "lai", "tieng"],
        &["mo", "tieng", "lai"],
        &["mo", "tieng"],
        &["mo", "loa"],
        &["mo", "lai", "loa"],
        &["bat", "loa"],
        &["bat", "lai", "loa"],
        &["bat", "am", "thanh"],
        &["bat", "lai", "am", "thanh"],
        &["mo", "am", "thanh"],
        &["mo", "lai", "am", "thanh"],
    ];
    if MUTE_OFF.contains(&tokens) {
        return Some(VolumeCommand::SetOutputMute(false));
    }

    const VOLUME_UP: &[&[&str]] = &[
        &["tang", "am", "luong"],
        &["tang", "am", "luong", "len"],
        &["am", "luong", "to", "len"],
        &["am", "luong", "lon", "len"],
        &["to", "len"],
        &["mo", "to", "len"],
        &["van", "to", "len"],
        &["noi", "to", "len"],
        &["tang", "tieng"],
        &["tang", "tieng", "len"],
        &["tang", "loa"],
        &["tang", "am", "thanh"],
    ];
    if VOLUME_UP.contains(&tokens) {
        return Some(VolumeCommand::Delta(DEFAULT_VOLUME_DELTA));
    }

    const VOLUME_DOWN: &[&[&str]] = &[
        &["giam", "am", "luong"],
        &["giam", "am", "luong", "xuong"],
        &["am", "luong", "nho", "lai"],
        &["am", "luong", "nho", "xuong"],
        &["am", "luong", "be", "lai"],
        &["nho", "lai"],
        &["nho", "xuong"],
        &["van", "nho", "xuong"],
        &["van", "nho", "lai"],
        &["noi", "nho", "lai"],
        &["noi", "nho", "xuong"],
        &["giam", "tieng"],
        &["giam", "tieng", "xuong"],
        &["giam", "loa"],
        &["giam", "am", "thanh"],
    ];
    if VOLUME_DOWN.contains(&tokens) {
        if raw_has_nho_remember && tokens == ["nho", "lai"] {
            return None;
        }
        return Some(VolumeCommand::Delta(-DEFAULT_VOLUME_DELTA));
    }

    // Mức đặt sẵn theo K82 §3.2
    const PRESET_MAX: &[&[&str]] = &[
        &["am", "luong", "toi", "da"],
        &["dat", "am", "luong", "toi", "da"],
        &["chinh", "am", "luong", "toi", "da"],
        &["mo", "am", "luong", "toi", "da"],
        &["am", "luong", "lon", "nhat"],
        &["am", "luong", "to", "nhat"],
        &["am", "luong", "max"],
    ];
    if PRESET_MAX.contains(&tokens) {
        return Some(VolumeCommand::SetPercent(100));
    }

    const PRESET_MEDIUM: &[&[&str]] = &[
        &["am", "luong", "vua", "phai"],
        &["dat", "am", "luong", "vua", "phai"],
        &["chinh", "am", "luong", "vua", "phai"],
        &["am", "luong", "trung", "binh"],
    ];
    if PRESET_MEDIUM.contains(&tokens) {
        return Some(VolumeCommand::SetPercent(50));
    }

    const PRESET_MIN: &[&[&str]] = &[
        &["am", "luong", "nho", "nhat"],
        &["dat", "am", "luong", "nho", "nhat"],
        &["chinh", "am", "luong", "nho", "nhat"],
        &["am", "luong", "toi", "thieu"],
        &["am", "luong", "min"],
    ];
    if PRESET_MIN.contains(&tokens) {
        return Some(VolumeCommand::SetPercent(10));
    }

    // Đặt mức cụ thể: `<tiền tố âm lượng> [mức|về|ở|...] <số> [phần trăm]`
    const SET_PREFIXES: &[&[&str]] = &[
        &["dat", "am", "luong"],
        &["chinh", "am", "luong"],
        &["de", "am", "luong"],
        &["mo", "am", "luong"],
        &["van", "am", "luong"],
        &["am", "luong"],
        &["dat", "loa"],
        &["chinh", "loa"],
    ];
    const OPTIONAL_CONNECTORS: &[&[&str]] = &[
        &["ve", "muc"],
        &["o", "muc"],
        &["len", "muc"],
        &["xuong", "muc"],
        &["thanh", "muc"],
        &["muc"],
        &["ve"],
        &["o"],
        &["la"],
        &["thanh"],
        &["len"],
        &["xuong"],
    ];

    for prefix in SET_PREFIXES {
        if let Some(mut rest) = tokens.strip_prefix(*prefix) {
            if rest.is_empty() {
                return None;
            }
            for conn in OPTIONAL_CONNECTORS {
                if let Some(after_conn) = rest.strip_prefix(*conn) {
                    rest = after_conn;
                    break;
                }
            }
            if rest.is_empty() {
                return None;
            }
            let (value, consumed) = parse_number_prefix(rest)?;
            let tail = &rest[consumed..];
            if !(tail.is_empty() || tail == ["phan", "tram"]) {
                return None;
            }
            let percent = u8::try_from(value).ok()?;
            if (MIN_VOLUME_PERCENT..=MAX_VOLUME_PERCENT).contains(&percent) {
                return Some(VolumeCommand::SetPercent(percent));
            }
            return None;
        }
    }

    None
}

// ---------------------------------------------------------------------------
// Lệnh 3: Hẹn giờ (K82 §3.3)
// ---------------------------------------------------------------------------

fn parse_timer_command(tokens: &[&str]) -> Option<TimerCommand> {
    const DISMISS_PATTERNS: &[&[&str]] = &[
        &["tat", "chuong"],
        &["tat", "chuong", "bao"],
        &["tat", "chuong", "hen", "gio"],
        &["dung", "chuong"],
        &["dung", "chuong", "bao"],
        &["dung", "bao"],
        &["ngung", "bao"],
        &["ngung", "chuong"],
        &["ngung", "chuong", "bao"],
    ];
    if DISMISS_PATTERNS.contains(&tokens) {
        return Some(TimerCommand::DismissAlarm);
    }

    const CANCEL_PATTERNS: &[&[&str]] = &[
        &["huy", "hen", "gio"],
        &["huy", "bo", "hen", "gio"],
        &["huy", "dem", "nguoc"],
        &["xoa", "hen", "gio"],
        &["xoa", "dem", "nguoc"],
        &["tat", "hen", "gio"],
        &["tat", "dem", "nguoc"],
        &["dung", "hen", "gio"],
        &["dung", "dem", "nguoc"],
    ];
    if CANCEL_PATTERNS.contains(&tokens) {
        return Some(TimerCommand::Cancel);
    }

    const QUERY_PATTERNS: &[&[&str]] = &[
        &["hen", "gio", "con", "bao", "lau"],
        &["hen", "gio", "con", "bao", "lau", "nua"],
        &["hen", "gio", "con", "may", "phut"],
        &["hen", "gio", "con", "may", "phut", "nua"],
        &["hen", "gio", "con", "may", "giay"],
        &["hen", "gio", "con", "may", "giay", "nua"],
        &["con", "may", "phut", "nua"],
        &["con", "may", "giay", "nua"],
        &["kiem", "tra", "hen", "gio"],
        &["xem", "hen", "gio"],
        &["xem", "dem", "nguoc"],
        &["dem", "nguoc", "con", "bao", "lau"],
        &["dem", "nguoc", "con", "bao", "lau", "nua"],
    ];
    if QUERY_PATTERNS.contains(&tokens) {
        return Some(TimerCommand::Query);
    }

    const SET_PREFIXES: &[&[&str]] = &[
        &["dat", "bo", "hen", "gio"],
        &["dat", "hen", "gio"],
        &["bat", "hen", "gio"],
        &["tao", "hen", "gio"],
        &["cai", "hen", "gio"],
        &["dat", "dem", "nguoc"],
        &["hen", "gio", "sau"],
        &["hen", "gio"],
        &["dem", "nguoc"],
        &["bao", "thuc", "sau"],
        &["bao", "minh", "sau"],
        &["bao", "sau"],
        &["nhac", "minh", "sau"],
        &["nhac", "toi", "sau"],
        &["nhac", "em", "sau"],
        &["nhac", "sau"],
        &["hen", "sau"],
        &["hen"],
    ];

    for prefix in SET_PREFIXES {
        if let Some(mut rest) = tokens.strip_prefix(*prefix) {
            if let Some(after_conn) = rest
                .strip_prefix(&["trong"][..])
                .or_else(|| rest.strip_prefix(&["sau"][..]))
            {
                rest = after_conn;
            }
            if let Some(without_nua) = rest.strip_suffix(&["nua"][..]) {
                rest = without_nua;
            }
            if rest.is_empty() {
                return None;
            }
            let duration_secs = parse_duration_secs(rest)?;
            if (MIN_TIMER_SECS..=MAX_TIMER_SECS).contains(&duration_secs) {
                return Some(TimerCommand::Set { duration_secs });
            }
            return None;
        }
    }

    None
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum TimeUnit {
    Second = 1,
    Minute = 2,
    Hour = 3,
}

impl TimeUnit {
    fn from_token(tok: &str) -> Option<Self> {
        match tok {
            "gio" | "tieng" => Some(Self::Hour),
            "phut" => Some(Self::Minute),
            "giay" => Some(Self::Second),
            _ => None,
        }
    }

    const fn seconds(self) -> u32 {
        match self {
            Self::Hour => 3600,
            Self::Minute => 60,
            Self::Second => 1,
        }
    }

    const fn half_seconds(self) -> Option<u32> {
        match self {
            Self::Hour => Some(1800),
            Self::Minute => Some(30),
            Self::Second => None,
        }
    }
}

/// Phân tích toàn bộ lát token thành tổng số giây (không chấp nhận token thừa).
///
/// Hỗ trợ:
/// - `"nửa tiếng"` / `"nửa giờ"` (`1800 s`), `"nửa phút"` (`30 s`);
/// - `"<số> <đơn vị> rưỡi"` (`1 tiếng rưỡi` = `5400 s`, `2 phút rưỡi` = `150 s`);
/// - Tổ hợp giảm dần theo đơn vị (`1 giờ 2 phút 3 giây`, `1 phút 30 giây`, có hoặc không có `"và"`).
fn parse_duration_secs(tokens: &[&str]) -> Option<u32> {
    if tokens.is_empty() {
        return None;
    }

    let mut idx = 0;
    let mut total_secs: u32 = 0;
    let mut last_unit: Option<TimeUnit> = None;
    let mut segments = 0u8;

    while idx < tokens.len() {
        if segments > 0 && (tokens[idx] == "va" || tokens[idx] == "voi") {
            idx += 1;
            if idx >= tokens.len() {
                return None;
            }
        }

        // Trường hợp đặc biệt: "nửa tiếng" / "nửa giờ" / "nửa phút"
        if tokens[idx] == "nua" {
            let unit = TimeUnit::from_token(tokens.get(idx + 1)?)?;
            let half = unit.half_seconds()?;
            if let Some(prev) = last_unit
                && unit >= prev
            {
                return None;
            }
            total_secs = total_secs.checked_add(half)?;
            idx += 2;
            last_unit = Some(unit);
            segments += 1;
            // Sau "nửa <đơn vị>" không nối thêm đơn vị cùng cấp hay "rưỡi".
            continue;
        }

        let (amount, consumed) = parse_number_prefix(&tokens[idx..])?;
        idx += consumed;

        let unit = TimeUnit::from_token(tokens.get(idx)?)?;
        idx += 1;

        if let Some(prev) = last_unit
            && unit >= prev
        {
            return None;
        }

        let part_secs = amount.checked_mul(unit.seconds())?;
        total_secs = total_secs.checked_add(part_secs)?;
        last_unit = Some(unit);
        segments += 1;

        if tokens.get(idx) == Some(&"ruoi") {
            let half = unit.half_seconds()?;
            total_secs = total_secs.checked_add(half)?;
            idx += 1;
            // "rưỡi" luôn kết thúc chuỗi thời lượng.
            if idx != tokens.len() {
                return None;
            }
        }
    }

    if segments == 0 {
        return None;
    }

    Some(total_secs)
}

// ---------------------------------------------------------------------------
// Bộ đọc số tiếng Việt: chữ số Ả Rập và số bằng chữ
// ---------------------------------------------------------------------------

/// Đọc một số nguyên không âm ở đầu lát token, trả về `(giá_trị, số_token_đã_đọc)`.
fn parse_number_prefix(tokens: &[&str]) -> Option<(u32, usize)> {
    let first = *tokens.first()?;
    if first.starts_with('-') || first.contains('.') {
        return None;
    }
    if first.bytes().all(|b| b.is_ascii_digit()) {
        let value = first.parse::<u32>().ok()?;
        return Some((value, 1));
    }
    parse_vietnamese_word_number(tokens)
}

/// Đọc số tiếng Việt viết bằng chữ ở đầu lát token (hỗ trợ `0..=99_999`).
///
/// Phủ các biến thể spoken Vietnamese: `"mốt"`, `"tư"`, `"lăm"`, `"linh"`, `"lẻ"`,
/// `"mười"`, `"mươi"`, `"trăm"`, `"nghìn"`, `"ngàn"`.
fn parse_vietnamese_word_number(tokens: &[&str]) -> Option<(u32, usize)> {
    if tokens.is_empty() {
        return None;
    }

    let mut idx = 0;
    let mut total: u32 = 0;
    let mut has_thousands = false;

    // 1) Phần nghìn/ngàn: `<1..=99> nghìn|ngàn` hoặc `nghìn|ngàn`
    if let Some((prefix_val, prefix_len)) = parse_below_thousand(&tokens[idx..])
        && let Some(&next) = tokens.get(idx + prefix_len)
        && (next == "nghin" || next == "ngan")
        && prefix_val > 0
        && prefix_val <= 99
    {
        total = prefix_val.checked_mul(1000)?;
        idx += prefix_len + 1;
        has_thousands = true;
    } else if tokens[idx] == "nghin" || tokens[idx] == "ngan" {
        total = 1000;
        idx += 1;
        has_thousands = true;
    }

    // 2) Phần dưới 1000 (trăm + chục + đơn vị)
    if idx < tokens.len() {
        if has_thousands && (tokens[idx] == "linh" || tokens[idx] == "le") {
            let unit = parse_unit_after_linh(tokens.get(idx + 1)?)?;
            total = total.checked_add(unit)?;
            idx += 2;
        } else if let Some((sub_val, sub_len)) = parse_below_thousand(&tokens[idx..]) {
            total = total.checked_add(sub_val)?;
            idx += sub_len;
        }
    }

    if idx == 0 {
        return None;
    }

    Some((total, idx))
}

/// Đọc phần số trong khoảng `0..=999` bằng chữ tiếng Việt.
fn parse_below_thousand(tokens: &[&str]) -> Option<(u32, usize)> {
    if tokens.is_empty() {
        return None;
    }

    // Trường hợp có "trăm": `<1..=9> trăm ...` hoặc `trăm ...`
    if tokens.first() == Some(&"tram") {
        let mut total = 100u32;
        let mut idx = 1;
        if let Some((rem, len)) = parse_after_hundred(&tokens[idx..]) {
            total = total.checked_add(rem)?;
            idx += len;
        }
        return Some((total, idx));
    }
    if let Some(hundreds_digit) = parse_basic_digit(tokens[0])
        && hundreds_digit >= 1
        && tokens.get(1) == Some(&"tram")
    {
        let mut total = hundreds_digit * 100;
        let mut idx = 2;
        if let Some((rem, len)) = parse_after_hundred(&tokens[idx..]) {
            total = total.checked_add(rem)?;
            idx += len;
        }
        return Some((total, idx));
    }

    parse_below_hundred(tokens)
}

/// Đọc phần nối sau `"trăm"`: `"linh|lẻ <1..=9|tư>"` hoặc phần `< 100`.
fn parse_after_hundred(tokens: &[&str]) -> Option<(u32, usize)> {
    if tokens.is_empty() {
        return None;
    }
    if tokens[0] == "linh" || tokens[0] == "le" {
        let unit = parse_unit_after_linh(tokens.get(1)?)?;
        return Some((unit, 2));
    }
    // Sau "trăm", chỉ nối tiếp phần hàng chục (>= 10), không nối "không" hay số rời mơ hồ.
    parse_tens_or_teens(tokens)
}

/// Đọc số trong khoảng `0..=99`.
fn parse_below_hundred(tokens: &[&str]) -> Option<(u32, usize)> {
    if let Some(res) = parse_tens_or_teens(tokens) {
        return Some(res);
    }
    let digit = parse_basic_digit(tokens.first()?)?;
    Some((digit, 1))
}

/// Đọc số `10..=99`: `"mười [đơn vị]"`, `"<2..=9> mươi [đơn vị]"`, hoặc rút gọn `"<2..=9> tư|lăm"`.
fn parse_tens_or_teens(tokens: &[&str]) -> Option<(u32, usize)> {
    let first = *tokens.first()?;

    // 10..=19: "mười" / "mười một" / "mười lăm" ...
    if first == "muoi" {
        if let Some(&next) = tokens.get(1)
            && let Some(unit) = parse_unit_after_muoi_ten(next)
        {
            return Some((10 + unit, 2));
        }
        return Some((10, 1));
    }

    // 20..=99: "<2..=9> mươi [đơn vị]" hoặc "<2..=9> tư|lăm"
    if let Some(tens) = parse_basic_digit(first)
        && tens >= 2
    {
        if tokens.get(1) == Some(&"muoi") {
            if let Some(&next) = tokens.get(2)
                && let Some(unit) = parse_unit_after_muoi_tens(next)
            {
                return Some((tens * 10 + unit, 3));
            }
            return Some((tens * 10, 2));
        }
        // Dạng nói gọn không mơ hồ: "hai tư" (24), "hai lăm" (25), "ba lăm" (35)...
        if let Some(&next) = tokens.get(1)
            && let Some(unit) = parse_unambiguous_shorthand_unit(next)
        {
            return Some((tens * 10 + unit, 2));
        }
    }

    None
}

fn parse_basic_digit(tok: &str) -> Option<u32> {
    match tok {
        "khong" => Some(0),
        "mot" => Some(1),
        "hai" => Some(2),
        "ba" => Some(3),
        "bon" => Some(4),
        "nam" => Some(5),
        "sau" | "sáu" => Some(6),
        "bay" => Some(7),
        "tam" => Some(8),
        "chin" => Some(9),
        _ => None,
    }
}

/// Đơn vị sau `"mười"` (11..=19): chấp nhận `"lăm"`, không chấp nhận `"không"` hay `"tư"`.
fn parse_unit_after_muoi_ten(tok: &str) -> Option<u32> {
    match tok {
        "mot" => Some(1),
        "hai" => Some(2),
        "ba" => Some(3),
        "bon" => Some(4),
        "nam" | "lam" => Some(5),
        "sau" | "sáu" => Some(6),
        "bay" => Some(7),
        "tam" => Some(8),
        "chin" => Some(9),
        _ => None,
    }
}

/// Đơn vị sau `"<2..=9> mươi"` (21..=99): chấp nhận `"mốt"`, `"tư"`, `"lăm"`.
fn parse_unit_after_muoi_tens(tok: &str) -> Option<u32> {
    match tok {
        "mot" => Some(1),
        "hai" => Some(2),
        "ba" => Some(3),
        "bon" | "tu" => Some(4),
        "nam" | "lam" => Some(5),
        "sau" | "sáu" => Some(6),
        "bay" => Some(7),
        "tam" => Some(8),
        "chin" => Some(9),
        _ => None,
    }
}

/// Đơn vị sau `"linh"` / `"lẻ"`: chấp nhận `1..=9` và `"tư"`, không chấp nhận `"không"` hay `"lăm"`.
fn parse_unit_after_linh(tok: &str) -> Option<u32> {
    match tok {
        "mot" => Some(1),
        "hai" => Some(2),
        "ba" => Some(3),
        "bon" | "tu" => Some(4),
        "nam" => Some(5),
        "sau" | "sáu" => Some(6),
        "bay" => Some(7),
        "tam" => Some(8),
        "chin" => Some(9),
        _ => None,
    }
}

fn parse_unambiguous_shorthand_unit(tok: &str) -> Option<u32> {
    match tok {
        "tu" => Some(4),
        "lam" => Some(5),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // -----------------------------------------------------------------------
    // 1. Phủ toàn bộ cách nói §3.1 K82 (Hỏi giờ) — có dấu & không dấu
    // -----------------------------------------------------------------------

    #[test]
    fn k82_section_3_1_get_time_accented_and_unaccented() {
        let utterances = [
            ("mấy giờ rồi", "may gio roi"),
            ("bây giờ là mấy giờ", "bay gio la may gio"),
            ("giờ là mấy giờ", "gio la may gio"),
            ("hiện tại mấy giờ rồi", "hien tai may gio roi"),
            ("mấy giờ rồi Lyra", "may gio roi Lyra"),
            ("xem giờ", "xem gio"),
            ("đọc giờ", "doc gio"),
            ("báo giờ", "bao gio"),
            ("cho xem giờ", "cho xem gio"),
            ("mở đồng hồ", "mo dong ho"),
            ("hôm nay ngày mấy", "hom nay ngay may"),
            ("hôm nay thứ mấy", "hom nay thu may"),
        ];

        for (accented, unaccented) in utterances {
            assert_eq!(
                parse_offline_command(accented),
                Some(OfflineCommand::GetTime),
                "phải khớp bản có dấu: {accented:?}"
            );
            assert_eq!(
                parse_offline_command(unaccented),
                Some(OfflineCommand::GetTime),
                "phải khớp bản không dấu: {unaccented:?}"
            );
        }
    }

    // -----------------------------------------------------------------------
    // 2. Phủ toàn bộ cách nói §3.2 K82 (Chỉnh âm lượng) — có dấu & không dấu
    // -----------------------------------------------------------------------

    #[test]
    fn k82_section_3_2_volume_delta_accented_and_unaccented() {
        let up_cases = [
            ("tăng âm lượng", "tang am luong"),
            ("âm lượng to lên", "am luong to len"),
            ("to lên", "to len"),
            ("mở to lên", "mo to len"),
            ("vặn to lên", "van to len"),
            ("nói to lên", "noi to len"),
            ("tăng tiếng", "tang tieng"),
        ];
        for (accented, unaccented) in up_cases {
            assert_eq!(
                parse_offline_command(accented),
                Some(OfflineCommand::Volume(VolumeCommand::Delta(15))),
                "tăng âm lượng có dấu: {accented:?}"
            );
            assert_eq!(
                parse_offline_command(unaccented),
                Some(OfflineCommand::Volume(VolumeCommand::Delta(15))),
                "tăng âm lượng không dấu: {unaccented:?}"
            );
        }

        let down_cases = [
            ("giảm âm lượng", "giam am luong"),
            ("âm lượng nhỏ lại", "am luong nho lai"),
            ("nhỏ lại", "nho lai"),
            ("nhỏ xuống", "nho xuong"),
            ("vặn nhỏ xuống", "van nho xuong"),
            ("nói nhỏ lại", "noi nho lai"),
            ("giảm tiếng", "giam tieng"),
        ];
        for (accented, unaccented) in down_cases {
            assert_eq!(
                parse_offline_command(accented),
                Some(OfflineCommand::Volume(VolumeCommand::Delta(-15))),
                "giảm âm lượng có dấu: {accented:?}"
            );
            assert_eq!(
                parse_offline_command(unaccented),
                Some(OfflineCommand::Volume(VolumeCommand::Delta(-15))),
                "giảm âm lượng không dấu: {unaccented:?}"
            );
        }
    }

    #[test]
    fn k82_section_3_2_volume_mute_and_set_percent_accented_and_unaccented() {
        let cases: &[(&str, &str, VolumeCommand)] = &[
            ("tắt tiếng", "tat tieng", VolumeCommand::SetOutputMute(true)),
            (
                "tắt âm thanh",
                "tat am thanh",
                VolumeCommand::SetOutputMute(true),
            ),
            ("tắt loa", "tat loa", VolumeCommand::SetOutputMute(true)),
            ("im lặng", "im lang", VolumeCommand::SetOutputMute(true)),
            (
                "bật tiếng lại",
                "bat tieng lai",
                VolumeCommand::SetOutputMute(false),
            ),
            (
                "mở lại tiếng",
                "mo lai tieng",
                VolumeCommand::SetOutputMute(false),
            ),
            ("mở loa", "mo loa", VolumeCommand::SetOutputMute(false)),
            (
                "âm lượng 50 phần trăm",
                "am luong 50 phan tram",
                VolumeCommand::SetPercent(50),
            ),
            (
                "đặt âm lượng 30",
                "dat am luong 30",
                VolumeCommand::SetPercent(30),
            ),
            (
                "chỉnh âm lượng mức 70",
                "chinh am luong muc 70",
                VolumeCommand::SetPercent(70),
            ),
            (
                "âm lượng tối đa",
                "am luong toi da",
                VolumeCommand::SetPercent(100),
            ),
            (
                "âm lượng vừa phải",
                "am luong vua phai",
                VolumeCommand::SetPercent(50),
            ),
            (
                "âm lượng nhỏ nhất",
                "am luong nho nhat",
                VolumeCommand::SetPercent(10),
            ),
        ];

        for &(accented, unaccented, expected) in cases {
            assert_eq!(
                parse_offline_command(accented),
                Some(OfflineCommand::Volume(expected)),
                "âm lượng có dấu: {accented:?}"
            );
            assert_eq!(
                parse_offline_command(unaccented),
                Some(OfflineCommand::Volume(expected)),
                "âm lượng không dấu: {unaccented:?}"
            );
        }
    }

    // -----------------------------------------------------------------------
    // 3. Phủ toàn bộ cách nói §3.3 K82 (Hẹn giờ) — có dấu & không dấu
    // -----------------------------------------------------------------------

    #[test]
    fn k82_section_3_3_timer_all_phrases_accented_and_unaccented() {
        let cases: &[(&str, &str, TimerCommand)] = &[
            (
                "hẹn giờ 5 phút",
                "hen gio 5 phut",
                TimerCommand::Set { duration_secs: 300 },
            ),
            (
                "đặt hẹn giờ 10 phút",
                "dat hen gio 10 phut",
                TimerCommand::Set { duration_secs: 600 },
            ),
            (
                "đếm ngược 3 phút",
                "dem nguoc 3 phut",
                TimerCommand::Set { duration_secs: 180 },
            ),
            (
                "báo sau 15 phút",
                "bao sau 15 phut",
                TimerCommand::Set { duration_secs: 900 },
            ),
            (
                "nhắc sau 20 phút",
                "nhac sau 20 phut",
                TimerCommand::Set {
                    duration_secs: 1200,
                },
            ),
            (
                "hẹn 30 giây",
                "hen 30 giay",
                TimerCommand::Set { duration_secs: 30 },
            ),
            (
                "hẹn giờ 45 giây",
                "hen gio 45 giay",
                TimerCommand::Set { duration_secs: 45 },
            ),
            (
                "hẹn giờ 1 tiếng",
                "hen gio 1 tieng",
                TimerCommand::Set {
                    duration_secs: 3600,
                },
            ),
            (
                "hẹn giờ 2 giờ",
                "hen gio 2 gio",
                TimerCommand::Set {
                    duration_secs: 7200,
                },
            ),
            (
                "hẹn giờ 1 tiếng rưỡi",
                "hen gio 1 tieng ruoi",
                TimerCommand::Set {
                    duration_secs: 5400,
                },
            ),
            (
                "hẹn giờ 1 phút 30 giây",
                "hen gio 1 phut 30 giay",
                TimerCommand::Set { duration_secs: 90 },
            ),
            (
                "hẹn giờ nửa tiếng",
                "hen gio nua tieng",
                TimerCommand::Set {
                    duration_secs: 1800,
                },
            ),
            (
                "hẹn giờ còn bao lâu",
                "hen gio con bao lau",
                TimerCommand::Query,
            ),
            ("còn mấy phút nữa", "con may phut nua", TimerCommand::Query),
            ("kiểm tra hẹn giờ", "kiem tra hen gio", TimerCommand::Query),
            ("huỷ hẹn giờ", "huy hen gio", TimerCommand::Cancel),
            ("xoá hẹn giờ", "xoa hen gio", TimerCommand::Cancel),
            ("tắt hẹn giờ", "tat hen gio", TimerCommand::Cancel),
            ("tắt chuông", "tat chuong", TimerCommand::DismissAlarm),
            ("dừng chuông", "dung chuong", TimerCommand::DismissAlarm),
            ("ngừng báo", "ngung bao", TimerCommand::DismissAlarm),
        ];

        for &(accented, unaccented, expected) in cases {
            assert_eq!(
                parse_offline_command(accented),
                Some(OfflineCommand::Timer(expected)),
                "hẹn giờ có dấu: {accented:?}"
            );
            assert_eq!(
                parse_offline_command(unaccented),
                Some(OfflineCommand::Timer(expected)),
                "hẹn giờ không dấu: {unaccented:?}"
            );
        }
    }

    // -----------------------------------------------------------------------
    // 4. Chuẩn hoá chữ hoa/thường, NFD, lỗi dấu nhẹ và từ đệm lịch sự
    // -----------------------------------------------------------------------

    #[test]
    fn normalization_handles_case_nfd_typos_and_polite_fillers() {
        // Chữ hoa + dấu câu + từ đệm đầu/cuối
        assert_eq!(
            parse_offline_command("  LYRA ƠI, cho mình hỏi MẤY GIỜ RỒI ạ?!  "),
            Some(OfflineCommand::GetTime)
        );
        assert_eq!(
            parse_offline_command("Dạ cho em xem giờ nhé Lyra"),
            Some(OfflineCommand::GetTime)
        );
        assert_eq!(
            parse_offline_command("Lyra ơi giúp mình đặt âm lượng 65% đi nha!"),
            Some(OfflineCommand::Volume(VolumeCommand::SetPercent(65)))
        );
        assert_eq!(
            parse_offline_command("Làm ơn tăng âm lượng giúp mình với ạ"),
            Some(OfflineCommand::Volume(VolumeCommand::Delta(15)))
        );
        assert_eq!(
            parse_offline_command("Lyra ơi, hẹn giờ 5 phút nữa nhé!"),
            Some(OfflineCommand::Timer(TimerCommand::Set {
                duration_secs: 300
            }))
        );
        assert_eq!(
            parse_offline_command("HỦY HẸN GIỜ giúp em đi Lyra"),
            Some(OfflineCommand::Timer(TimerCommand::Cancel))
        );

        // Chuỗi NFD tổ hợp (giống macOS / một số ASR nhỏ)
        let nfd_may_gio = "ma\u{0302}\u{0301}y gio\u{031B}\u{0300} ro\u{0302}\u{0300}i";
        assert_eq!(
            parse_offline_command(nfd_may_gio),
            Some(OfflineCommand::GetTime)
        );

        // Lỗi dấu nhẹ do ASR nhỏ
        assert_eq!(
            parse_offline_command("mầy giở rôi"),
            Some(OfflineCommand::GetTime)
        );
        assert_eq!(
            parse_offline_command("tằng âm lường"),
            Some(OfflineCommand::Volume(VolumeCommand::Delta(15)))
        );
        assert_eq!(
            parse_offline_command("hện giớ năm phứt"),
            Some(OfflineCommand::Timer(TimerCommand::Set {
                duration_secs: 300
            }))
        );
    }

    // -----------------------------------------------------------------------
    // 5. Số viết bằng chữ tiếng Việt (mốt, tư, lăm, linh, lẻ, rưỡi, nửa tiếng)
    // -----------------------------------------------------------------------

    #[test]
    fn vietnamese_word_numbers_cover_mot_tu_lam_linh_le_ruoi_nua_tieng() {
        let cases: &[(&str, OfflineCommand)] = &[
            (
                "hẹn giờ năm phút",
                OfflineCommand::Timer(TimerCommand::Set { duration_secs: 300 }),
            ),
            (
                "hẹn giờ hai mươi mốt giây",
                OfflineCommand::Timer(TimerCommand::Set { duration_secs: 21 }),
            ),
            (
                "hẹn giờ ba mươi tư giây",
                OfflineCommand::Timer(TimerCommand::Set { duration_secs: 34 }),
            ),
            (
                "hẹn giờ mười lăm phút",
                OfflineCommand::Timer(TimerCommand::Set { duration_secs: 900 }),
            ),
            (
                "hẹn giờ bốn mươi lăm giây",
                OfflineCommand::Timer(TimerCommand::Set { duration_secs: 45 }),
            ),
            (
                "hẹn giờ một trăm linh năm giây",
                OfflineCommand::Timer(TimerCommand::Set { duration_secs: 105 }),
            ),
            (
                "hẹn giờ một trăm lẻ năm giây",
                OfflineCommand::Timer(TimerCommand::Set { duration_secs: 105 }),
            ),
            (
                "hẹn giờ hai trăm lẻ tư giây",
                OfflineCommand::Timer(TimerCommand::Set { duration_secs: 204 }),
            ),
            (
                "hẹn giờ hai phút rưỡi",
                OfflineCommand::Timer(TimerCommand::Set { duration_secs: 150 }),
            ),
            (
                "hẹn giờ một tiếng rưỡi",
                OfflineCommand::Timer(TimerCommand::Set {
                    duration_secs: 5400,
                }),
            ),
            (
                "hẹn giờ nửa tiếng",
                OfflineCommand::Timer(TimerCommand::Set {
                    duration_secs: 1800,
                }),
            ),
            (
                "hẹn giờ nửa phút",
                OfflineCommand::Timer(TimerCommand::Set { duration_secs: 30 }),
            ),
            (
                "hẹn giờ một phút ba mươi giây",
                OfflineCommand::Timer(TimerCommand::Set { duration_secs: 90 }),
            ),
            (
                "hẹn giờ hai mươi bốn giờ",
                OfflineCommand::Timer(TimerCommand::Set {
                    duration_secs: 86_400,
                }),
            ),
            (
                "hẹn giờ hai tư giờ",
                OfflineCommand::Timer(TimerCommand::Set {
                    duration_secs: 86_400,
                }),
            ),
            (
                "hẹn giờ một nghìn giây",
                OfflineCommand::Timer(TimerCommand::Set {
                    duration_secs: 1000,
                }),
            ),
            (
                "đặt âm lượng năm mươi phần trăm",
                OfflineCommand::Volume(VolumeCommand::SetPercent(50)),
            ),
            (
                "chỉnh âm lượng mức hai mươi mốt",
                OfflineCommand::Volume(VolumeCommand::SetPercent(21)),
            ),
            (
                "âm lượng ba mươi tư phần trăm",
                OfflineCommand::Volume(VolumeCommand::SetPercent(34)),
            ),
            (
                "đặt âm lượng bảy mươi lăm",
                OfflineCommand::Volume(VolumeCommand::SetPercent(75)),
            ),
            (
                "đặt âm lượng một trăm phần trăm",
                OfflineCommand::Volume(VolumeCommand::SetPercent(100)),
            ),
            (
                "đặt âm lượng không phần trăm",
                OfflineCommand::Volume(VolumeCommand::SetPercent(0)),
            ),
        ];

        for &(input, expected) in cases {
            assert_eq!(
                parse_offline_command(input),
                Some(expected),
                "số bằng chữ: {input:?}"
            );
        }
    }

    // -----------------------------------------------------------------------
    // 6. Kiểm tra biên an toàn (4s/5s, 24h/25h, âm lượng 0/100/101, số âm)
    // -----------------------------------------------------------------------

    #[test]
    fn safety_boundaries_reject_out_of_range_and_accept_exact_edges() {
        // Biên hẹn giờ: 4s (từ chối), 5s (nhận), 24h (nhận), 24h 1s (từ chối), 25h (từ chối)
        assert_eq!(parse_offline_command("hẹn giờ 4 giây"), None);
        assert_eq!(parse_offline_command("hẹn giờ bốn giây"), None);
        assert_eq!(
            parse_offline_command("hẹn giờ 5 giây"),
            Some(OfflineCommand::Timer(TimerCommand::Set {
                duration_secs: 5
            }))
        );
        assert_eq!(
            parse_offline_command("hẹn giờ năm giây"),
            Some(OfflineCommand::Timer(TimerCommand::Set {
                duration_secs: 5
            }))
        );
        assert_eq!(
            parse_offline_command("hẹn giờ 24 giờ"),
            Some(OfflineCommand::Timer(TimerCommand::Set {
                duration_secs: 86_400
            }))
        );
        assert_eq!(parse_offline_command("hẹn giờ 24 giờ 1 giây"), None);
        assert_eq!(parse_offline_command("hẹn giờ 25 giờ"), None);
        assert_eq!(parse_offline_command("hẹn giờ hai mươi lăm giờ"), None);
        assert_eq!(parse_offline_command("hẹn giờ 0 phút"), None);
        assert_eq!(parse_offline_command("hẹn giờ -5 phút"), None);
        assert_eq!(parse_offline_command("hẹn giờ 4.5 giây"), None);
        assert_eq!(parse_offline_command("hẹn giờ 5 giây rưỡi"), None);

        // Biên âm lượng: 0 (nhận), 100 (nhận), 101 (từ chối), số âm (từ chối)
        assert_eq!(
            parse_offline_command("đặt âm lượng 0"),
            Some(OfflineCommand::Volume(VolumeCommand::SetPercent(0)))
        );
        assert_eq!(
            parse_offline_command("đặt âm lượng 100"),
            Some(OfflineCommand::Volume(VolumeCommand::SetPercent(100)))
        );
        assert_eq!(
            parse_offline_command("âm lượng 100%"),
            Some(OfflineCommand::Volume(VolumeCommand::SetPercent(100)))
        );
        assert_eq!(parse_offline_command("đặt âm lượng 101"), None);
        assert_eq!(parse_offline_command("âm lượng 101 phần trăm"), None);
        assert_eq!(
            parse_offline_command("đặt âm lượng một trăm linh một"),
            None
        );
        assert_eq!(parse_offline_command("đặt âm lượng -10"), None);
    }

    // -----------------------------------------------------------------------
    // 7. Câu ngoài phạm vi & câu mơ hồ (≥ 20 câu đều phải trả None)
    // -----------------------------------------------------------------------

    #[test]
    fn out_of_domain_and_ambiguous_inputs_return_none() {
        let rejected = [
            "",
            "   ",
            "...",
            "Lyra ơi",
            "tắt",
            "Lyra ơi tắt đi",
            "bật",
            "mở",
            "hẹn giờ",
            "hẹn giờ 5",
            "âm lượng",
            "tắt mic",
            "tắt đèn phòng khách",
            "nhớ lại",
            "nhớ lại chuyện hôm qua",
            "hôm nay thời tiết thế nào",
            "mở nhạc Sơn Tùng đi",
            "bao giờ trời mưa",
            "đi Hà Nội còn bao lâu",
            "kể cho mình một câu chuyện cười",
            "giải phương trình bậc hai giúp mình",
            "hẹn gặp bạn lúc 5 giờ chiều nhé",
            "từ 5 giờ đến 6 giờ mình bận",
            "mấy giờ rồi mà vẫn chưa ngủ vậy",
            "bạn tên là gì",
            "dịch câu này sang tiếng Anh",
            "hẹn giờ 5 phút 10 phút",
            "hẹn giờ 30 giây 2 phút",
            "đặt âm lượng 50 phần trăm phòng khách",
        ];

        assert!(
            rejected.len() >= 20,
            "bộ kiểm ngoài phạm vi phải có ít nhất 20 câu"
        );
        for utterance in rejected {
            assert_eq!(
                parse_offline_command(utterance),
                None,
                "câu mơ hồ/ngoài phạm vi không được đoán thành lệnh thật: {utterance:?}"
            );
        }

        // Đầu vào quá dài vượt trần MAX_INPUT_BYTES cũng trả None.
        let huge = "mấy giờ rồi ".repeat(60);
        assert!(huge.len() > MAX_INPUT_BYTES);
        assert_eq!(parse_offline_command(&huge), None);
    }

    // -----------------------------------------------------------------------
    // Hồi quy K96: "sáu" (số 6) có dấu không bị cắt như từ nối "sau"
    // -----------------------------------------------------------------------

    #[test]
    fn sau_so_sau_co_dau_khong_bi_cat_nhu_tu_noi() {
        let set = |secs: u32| {
            Some(OfflineCommand::Timer(TimerCommand::Set {
                duration_secs: secs,
            }))
        };
        let cases: &[(&str, Option<OfflineCommand>)] = &[
            // Lỗi gốc: trước bản sửa câu này ra 10 s.
            ("hẹn giờ sáu mươi giây", set(60)),
            // NFD (dấu sắc tổ hợp) và chữ hoa cho cùng kết quả.
            ("hẹn giờ sa\u{0301}u mươi giây", set(60)),
            ("HẸN GIỜ SÁU MƯƠI GIÂY", set(60)),
            ("hẹn giờ sau sáu phút", set(360)),
            ("nhắc tôi sau 5 phút", set(300)),
            ("nhắc tôi sau sáu phút", set(360)),
            ("hẹn giờ sáu phút", set(360)),
            ("hẹn giờ mười sáu giây", set(16)),
            ("hẹn giờ hai mươi sáu giây", set(26)),
            (
                "đặt âm lượng sáu mươi phần trăm",
                Some(OfflineCommand::Volume(VolumeCommand::SetPercent(60))),
            ),
        ];
        for (utterance, expected) in cases {
            assert_eq!(
                &parse_offline_command(utterance),
                expected,
                "câu: {utterance:?}"
            );
        }
    }
}
