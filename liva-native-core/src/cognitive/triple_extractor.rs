//! Semantic Entity-Relation Triple Extractor for L3 Knowledge Graph.
//!
//! Extracts structured knowledge triples `(Subject, Relation, Object, Weight)` from
//! conversation turns and notes without calling external LLM APIs, enabling zero-token
//! background consolidation into `l3_nodes` and `l3_edges`.

use std::collections::HashSet;

/// Số ký tự tối đa của một thực thể. Tên người/nơi/món ngắn hơn nhiều; chuỗi dài hơn
/// gần như chắc chắn là cả mệnh đề hoặc câu hoàn chỉnh (lỗi U13b: cả câu trả lời của
/// trợ lý "Tôi không có thông tin về người tên Trâm" bị lấy làm chủ thể).
pub const MAX_ENTITY_CHARS: usize = 40;

/// Số từ tối đa của một thực thể (cụm danh từ ngắn). "Bánh tráng nướng" = 3 từ,
/// "Trường Đại học Bách khoa Hà Nội" = 7 từ ghi nhận là giới hạn trên chấp nhận được;
/// từ 8 từ trở lên coi là câu.
pub const MAX_ENTITY_WORDS: usize = 7;

/// Vai của một dòng trong văn bản lượt hội thoại.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Speaker {
    /// Người dùng hoặc văn bản không gắn nhãn (ghi chú, wikilink).
    User,
    /// Lời trợ lý: chưa được xác nhận, không dùng để trích tri thức.
    Assistant,
}

/// An extracted knowledge triple representing an edge in the L3 graph.
#[derive(Debug, Clone, PartialEq)]
pub struct ExtractedTriple {
    pub subject: String,
    pub relation: String,
    pub object: String,
    pub weight: f32,
}

/// Extracts knowledge triples from a block of text (conversation turn or note).
///
/// Chỉ trích từ lời người dùng hoặc văn bản không gắn nhãn. Các dòng của trợ lý
/// (`LIVA:`, `Assistant:`, `Trợ lý:` và các dòng nối tiếp sau nhãn đó) bị bỏ qua,
/// vì đó là câu model sinh ra, không phải sự thật người dùng đã xác nhận.
pub fn extract_triples(text: &str) -> Vec<ExtractedTriple> {
    let mut triples = Vec::new();
    let mut seen = HashSet::new();

    // Gom phần do người dùng/không nhãn viết; dòng nối tiếp kế thừa vai của dòng trước.
    let mut speaker = Speaker::User;
    let mut user_lines: Vec<&str> = Vec::new();
    for line in text.lines() {
        let trimmed_line = line.trim();
        if trimmed_line.is_empty() {
            continue;
        }
        let (role, clean_line) = split_role_prefix(trimmed_line);
        if let Some(role) = role {
            speaker = role;
        }
        if speaker == Speaker::User && !clean_line.is_empty() {
            user_lines.push(clean_line);
        }
    }

    // 1. Extract Obsidian Wikilinks `[[Subject]] ... [[Object]]` (chỉ từ phần của người dùng)
    extract_wikilink_triples(&user_lines.join("\n"), &mut triples, &mut seen);

    // 2. Extract pattern-based factual sentences (Vietnamese & English)
    for clean_line in user_lines {
        // Split sentences and clauses by '.', '!', '?', ';', ',', '\n'
        for sentence in clean_line.split_inclusive(['.', '!', '?', ';', ',', '\n']) {
            // Câu hỏi không khẳng định sự thật nào ("Trâm làm việc ở đâu?" không được
            // thành `Trâm works_at đâu`).
            if sentence.ends_with('?') {
                continue;
            }
            let s = sentence.trim_end_matches(['.', '!', ';', ',', '\n']).trim();
            if s.len() < 5 {
                continue;
            }
            for clause in split_coordinated_clauses(s) {
                extract_sentence_triples(&clause, &mut triples, &mut seen);
            }
        }
    }

    triples
}

/// Tách nhãn vai ở đầu dòng: `(Some(vai), phần còn lại)` nếu có nhãn, ngược lại `(None, dòng)`.
fn split_role_prefix(line: &str) -> (Option<Speaker>, &str) {
    if let Some((prefix, rest)) = line.split_once(':') {
        let p_lower = prefix.trim().to_lowercase();
        match p_lower.as_str() {
            "user" | "người dùng" => return (Some(Speaker::User), rest.trim()),
            "assistant" | "liva" | "lyra" | "trợ lý" => {
                return (Some(Speaker::Assistant), rest.trim());
            }
            _ => {}
        }
    }
    (None, line)
}

fn extract_wikilink_triples(
    text: &str,
    triples: &mut Vec<ExtractedTriple>,
    seen: &mut HashSet<(String, String, String)>,
) {
    let mut links = Vec::new();
    let mut cursor = text;
    while let Some(start) = cursor.find("[[") {
        if let Some(end) = cursor[start + 2..].find("]]") {
            let raw_link = &cursor[start + 2..start + 2 + end];
            // Split alias if present: [[Page|Alias]]
            let page_title = raw_link.split('|').next().unwrap_or(raw_link).trim();
            if !page_title.is_empty() && page_title.len() <= 80 {
                links.push(clean_entity(page_title));
            }
            cursor = &cursor[start + 2 + end + 2..];
        } else {
            break;
        }
    }

    // Connect adjacent wikilinks in the same paragraph
    for window in links.windows(2) {
        let (s, o) = (&window[0], &window[1]);
        if s != o {
            let key = (s.clone(), "links_to".to_string(), o.clone());
            if seen.insert(key) {
                triples.push(ExtractedTriple {
                    subject: s.clone(),
                    relation: "links_to".to_string(),
                    object: o.clone(),
                    weight: 1.0,
                });
            }
        }
    }
}

struct RelationPattern {
    keywords: &'static [&'static str],
    relation: &'static str,
}

const RELATION_PATTERNS: &[RelationPattern] = &[
    RelationPattern {
        keywords: &[
            " là bạn của ",
            " là bạn thân của ",
            " is a friend of ",
            " is friends with ",
        ],
        relation: "friend_of",
    },
    RelationPattern {
        keywords: &[
            " làm việc tại ",
            " làm việc ở ",
            " công tác tại ",
            " works at ",
            " works for ",
        ],
        relation: "works_at",
    },
    RelationPattern {
        keywords: &[
            " nằm ở ",
            " ở tại ",
            " sống ở ",
            " sống tại ",
            " toạ lạc tại ",
            " is located in ",
            " lives in ",
        ],
        relation: "located_in",
    },
    RelationPattern {
        keywords: &[" là thủ đô của ", " là thủ đô nước ", " is the capital of "],
        relation: "capital_of",
    },
    RelationPattern {
        keywords: &[
            " thuộc về ",
            " là một phần của ",
            " belongs to ",
            " is part of ",
        ],
        relation: "part_of",
    },
    RelationPattern {
        keywords: &[" thích ", " yêu thích ", " đam mê ", " likes ", " loves "],
        relation: "likes",
    },
    RelationPattern {
        keywords: &[
            " tạo ra ",
            " phát triển ",
            " sáng lập ",
            " created ",
            " founded ",
            " developed ",
        ],
        relation: "created",
    },
    RelationPattern {
        keywords: &[" điều hành ", " runs ", " operates "],
        relation: "operates",
    },
    RelationPattern {
        keywords: &[" là ", " is a ", " is an ", " is "],
        relation: "is_a",
    },
];

/// Tách mệnh đề nối bằng "và"/"and" khi vế sau mở đầu bằng một từ quan hệ cụ thể
/// ("Elon Musk sáng lập SpaceX và điều hành Tesla"): vế sau kế thừa chủ thể của vế đầu.
/// Không tách khi vế sau chỉ là danh từ ("Alice và Bob") hay quan hệ chung `is_a`.
fn split_coordinated_clauses(sentence: &str) -> Vec<String> {
    let lower = sentence.to_lowercase();
    // `to_lowercase` có thể đổi độ dài byte; chỉ tách khi hai chuỗi cùng độ dài.
    if lower.len() != sentence.len() {
        return vec![sentence.to_string()];
    }
    let specific: Vec<&str> = RELATION_PATTERNS
        .iter()
        .filter(|p| p.relation != "is_a")
        .flat_map(|p| p.keywords.iter().copied())
        .collect();
    let Some(first_kw) = specific.iter().filter_map(|kw| lower.find(kw)).min() else {
        return vec![sentence.to_string()];
    };
    let subject = &sentence[..first_kw];
    let mut cuts: Vec<(usize, usize)> = Vec::new();
    for sep in [" và ", " and "] {
        let mut from = first_kw;
        while let Some(rel) = lower.get(from..).and_then(|t| t.find(sep)) {
            let at = from + rel;
            let after = format!(" {}", &lower[at + sep.len()..]);
            if specific.iter().any(|kw| after.starts_with(kw)) {
                cuts.push((at, sep.len()));
            }
            from = at + sep.len();
        }
    }
    if cuts.is_empty() {
        return vec![sentence.to_string()];
    }
    cuts.sort_unstable();
    let mut parts = Vec::new();
    let mut start = 0usize;
    for (at, len) in cuts {
        let piece = sentence[start..at].trim();
        if start == 0 {
            parts.push(piece.to_string());
        } else {
            parts.push(format!("{subject} {piece}"));
        }
        start = at + len;
    }
    parts.push(format!("{subject} {}", sentence[start..].trim()));
    parts
}

fn extract_sentence_triples(
    sentence: &str,
    triples: &mut Vec<ExtractedTriple>,
    seen: &mut HashSet<(String, String, String)>,
) {
    let s_lower = sentence.to_lowercase();

    for pat in RELATION_PATTERNS {
        for &kw in pat.keywords {
            if let Some(pos) = s_lower.find(kw) {
                let raw_sub = &sentence[..pos];
                let raw_obj = &sentence[pos + kw.len()..];

                let sub = clean_entity(raw_sub);
                let obj = clean_entity(raw_obj);

                if is_valid_entity(&sub)
                    && is_valid_entity(&obj)
                    && sub.to_lowercase() != obj.to_lowercase()
                {
                    let key = (sub.clone(), pat.relation.to_string(), obj.clone());
                    if seen.insert(key) {
                        triples.push(ExtractedTriple {
                            subject: sub,
                            relation: pat.relation.to_string(),
                            object: obj,
                            weight: 1.0,
                        });
                        return; // Match highest-precedence relation per clause
                    }
                }
            }
        }
    }
}

fn clean_entity(raw: &str) -> String {
    let mut cleaned = raw.trim();

    // If there is a leading clause separated by comma, take the entity after comma
    if let Some(pos) = cleaned.rfind(',') {
        let after = cleaned[pos + 1..].trim();
        if after.len() >= 2 {
            cleaned = after;
        }
    }

    // Strip common leading conversational phrases and conjunctions in a loop
    let prefixes = [
        "đúng vậy",
        "chính xác",
        "vâng",
        "ừ",
        "tất nhiên",
        "và ",
        "còn ",
        "nhưng ",
        "mà ",
        "and ",
        "but ",
        "tôi nghĩ rằng",
        "tôi biết rằng",
        "thực ra",
        "bạn có biết",
        "theo như tôi biết",
        "nói chung",
        "thực tế",
        "i think that",
        "actually",
        "as you know",
        "in fact",
        "yes",
        "yeah",
        "sure",
        "right",
        "well",
    ];

    loop {
        let mut matched = false;
        let lower = cleaned.to_lowercase();
        for p in prefixes {
            if lower.starts_with(p) {
                cleaned = cleaned[p.len()..].trim();
                matched = true;
                break;
            }
        }
        if !matched {
            break;
        }
    }

    // Strip surrounding punctuation & brackets
    cleaned = cleaned
        .trim_matches(|c: char| {
            c == '"'
                || c == '\''
                || c == '`'
                || c == '('
                || c == ')'
                || c == '['
                || c == ']'
                || c == ','
                || c == ':'
        })
        .trim();

    cleaned.to_string()
}

fn is_valid_entity(entity: &str) -> bool {
    let len = entity.chars().count();
    if !(2..=MAX_ENTITY_CHARS).contains(&len) {
        return false;
    }
    if entity.split_whitespace().count() > MAX_ENTITY_WORDS {
        return false;
    }

    // Filter out generic pronoun stops
    let stops = [
        "tôi",
        "tao",
        "mình",
        "bạn",
        "cậu",
        "anh",
        "chị",
        "em",
        "chúng tôi",
        "chúng nó",
        "nó",
        "họ",
        "đây",
        "đó",
        "kia",
        "gì",
        "ai",
        "nào",
        "sao",
        "i",
        "me",
        "you",
        "he",
        "she",
        "it",
        "we",
        "they",
        "this",
        "that",
        "what",
        "who",
    ];
    let lower = entity.to_lowercase();
    if stops.contains(&lower.as_str()) {
        return false;
    }

    // Must have at least one alphanumeric character
    entity.chars().any(|c| c.is_alphanumeric())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_wikilink_extraction() {
        let text = "Hãy tham khảo [[Machine Learning]] và xem liên kết tới [[Deep Learning]].";
        let triples = extract_triples(text);
        assert_eq!(triples.len(), 1);
        assert_eq!(triples[0].subject, "Machine Learning");
        assert_eq!(triples[0].relation, "links_to");
        assert_eq!(triples[0].object, "Deep Learning");
    }

    #[test]
    fn test_factual_sentence_extraction_vietnamese() {
        let text = "Paris là thủ đô của nước Pháp. Tháp Eiffel nằm ở Paris.";
        let triples = extract_triples(text);
        assert!(triples.iter().any(|t| t.subject == "Paris"
            && t.relation == "capital_of"
            && t.object == "nước Pháp"));
        assert!(triples.iter().any(|t| t.subject == "Tháp Eiffel"
            && t.relation == "located_in"
            && t.object == "Paris"));
    }

    #[test]
    fn test_friend_and_work_extraction() {
        let text = "Alice là bạn của Bob. Bob làm việc tại Google.";
        let triples = extract_triples(text);
        assert!(
            triples
                .iter()
                .any(|t| t.subject == "Alice" && t.relation == "friend_of" && t.object == "Bob")
        );
        assert!(
            triples
                .iter()
                .any(|t| t.subject == "Bob" && t.relation == "works_at" && t.object == "Google")
        );
    }

    #[test]
    fn test_role_prefix_stripping() {
        let text = "User: Alice là bạn của Bob.\nAssistant: Đúng vậy, Bob làm việc tại Google.";
        let triples = extract_triples(text);
        assert!(
            triples
                .iter()
                .any(|t| t.subject == "Alice" && t.object == "Bob")
        );
        // Lời trợ lý không phải sự thật đã xác nhận: không được sinh cạnh.
        assert!(!triples.iter().any(|t| t.object == "Google"));
    }

    #[test]
    fn dong_noi_tiep_sau_nhan_tro_ly_van_la_loi_tro_ly() {
        let text = "Người dùng: Hỏi thử.\nLIVA: Bạn muốn biết gì?\nBob làm việc tại Google.";
        assert!(extract_triples(text).is_empty());
    }

    #[test]
    fn menh_de_noi_bang_va_ke_thua_chu_the() {
        let t = extract_triples("Elon Musk sáng lập SpaceX và điều hành Tesla.");
        assert!(
            t.iter().any(|t| t.subject == "Elon Musk"
                && t.relation == "created"
                && t.object == "SpaceX")
        );
        assert!(
            t.iter().any(|t| t.subject == "Elon Musk"
                && t.relation == "operates"
                && t.object == "Tesla")
        );
    }

    #[test]
    fn loi_tro_ly_khong_sinh_thuc_the() {
        let text = "Người dùng: Trâm làm việc ở đâu?\n\
                    LIVA: Tôi không có thông tin về người tên Trâm làm việc tại Zeta Labs";
        assert!(extract_triples(text).is_empty());
    }

    #[test]
    fn thuc_the_la_ca_cau_bi_loai() {
        // Chủ thể 9 từ, vượt MAX_ENTITY_WORDS: là câu, không phải cụm danh từ.
        let text = "Tôi không có thông tin về người tên Trâm làm việc tại Zeta Labs";
        assert!(extract_triples(text).is_empty());
        assert!(!is_valid_entity("Tôi không có thông tin về người tên Trâm"));
        assert!(is_valid_entity("Bánh tráng nướng"));
        assert!(is_valid_entity("Trường Đại học Bách khoa Hà Nội"));
    }

    #[test]
    fn nguoi_dung_ke_chuyen_van_sinh_canh() {
        let text = "Người dùng: Trâm làm việc tại Zeta Labs.\nLIVA: Đã ghi nhớ.";
        let t = extract_triples(text);
        assert!(
            t.iter().any(|t| t.subject == "Trâm"
                && t.relation == "works_at"
                && t.object == "Zeta Labs")
        );
    }

    #[test]
    fn test_pronoun_suppression() {
        let text = "Tôi là một người bình thường.";
        let triples = extract_triples(text);
        // "Tôi" is a stop pronoun, should be filtered out
        assert!(triples.is_empty());
    }
}
