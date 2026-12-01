//! Phục vụ bundle web tĩnh của cốc chỉ trong thư mục cấu hình được,
//! chặn path traversal / symlink thoát gốc và chèn `<meta name="liva-cup-token">` vào `cup.html`.

use std::fs;
use std::path::{Component, Path, PathBuf};

use crate::error::BridgeError;
use crate::protocol::MAX_STATIC_FILE_BYTES;

/// Lỗi truy cập tệp tĩnh dùng để ánh xạ mã HTTP chính xác (`403` vs `404` vs `413`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StaticPathError {
    Traversal,
    NotFound,
    TooLarge,
}

/// Thư mục gốc đã chuẩn hoá (`canonicalize`) chứa bundle web tĩnh của cốc.
#[derive(Debug, Clone)]
pub struct StaticWebDir {
    canonical_root: PathBuf,
}

impl StaticWebDir {
    /// Mở và chuẩn hoá thư mục bundle web; từ chối nếu không tồn tại hoặc không phải thư mục.
    pub fn open(dir: &Path) -> Result<Self, BridgeError> {
        let canonical_root = fs::canonicalize(dir).map_err(|e| {
            BridgeError::InvalidConfig(format!("không mở được web_dir '{}': {e}", dir.display()))
        })?;
        if !canonical_root.is_dir() {
            return Err(BridgeError::InvalidConfig(format!(
                "web_dir '{}' không phải thư mục",
                canonical_root.display()
            )));
        }
        Ok(Self { canonical_root })
    }

    pub fn root(&self) -> &Path {
        &self.canonical_root
    }

    /// Kiểm tra đường dẫn ứng viên (kể cả chưa tồn tại, chứa `..`, hoặc đi qua symlink)
    /// có nằm bên trong `web_dir` đã chuẩn hoá không.
    ///
    /// Dùng để chặn khởi động khi `--state-dir` hoặc `--session-token-file` đặt bên trong `web_dir`.
    pub fn contains_path(&self, candidate: &Path) -> Result<bool, BridgeError> {
        let abs = if candidate.is_absolute() {
            candidate.to_path_buf()
        } else {
            std::env::current_dir()?.join(candidate)
        };
        let resolved = resolve_path_preserving_symlinks(&abs)?;
        Ok(resolved.starts_with(&self.canonical_root))
    }

    /// Phân giải an toàn đường dẫn URL tới một tệp nằm hoàn toàn bên trong `canonical_root`.
    ///
    /// - `/` và `/cup.html` trả về `cup.html` kèm `is_cup_html = true`.
    /// - Mọi nỗ lực `..`, `%2e%2e`, backslash `\`, NUL `\0` hoặc symlink trỏ ra ngoài
    ///   `canonical_root` đều trả `Err(StaticPathError::Traversal)` (HTTP `403`).
    pub fn resolve_safe_path(
        &self,
        raw_url_path: &str,
    ) -> Result<(PathBuf, bool), StaticPathError> {
        let path_no_query = raw_url_path.split('?').next().unwrap_or("");
        if path_no_query.contains('\0') || path_no_query.contains('\\') {
            return Err(StaticPathError::Traversal);
        }

        // Từ chối sớm mọi đường dẫn thô chưa giải mã có chứa `..` hoặc slash mã hoá.
        let lower = path_no_query.to_ascii_lowercase();
        if lower.contains("%2e")
            || lower.contains("%2f")
            || lower.contains("%5c")
            || lower.contains("%00")
        {
            return Err(StaticPathError::Traversal);
        }

        let decoded = percent_decode_utf8(path_no_query)?;
        if decoded.contains('\0') || decoded.contains('\\') {
            return Err(StaticPathError::Traversal);
        }

        let trimmed = decoded.trim_start_matches('/');
        let (rel_str, is_cup_html) = if trimmed.is_empty() || trimmed == "cup.html" {
            ("cup.html", true)
        } else {
            (trimmed, false)
        };

        let rel_path = Path::new(rel_str);
        let mut clean_rel = PathBuf::new();
        for comp in rel_path.components() {
            match comp {
                Component::Normal(part) => {
                    if part.to_string_lossy().starts_with('.') {
                        return Err(StaticPathError::Traversal);
                    }
                    clean_rel.push(part);
                }
                Component::CurDir => return Err(StaticPathError::Traversal),
                Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                    return Err(StaticPathError::Traversal);
                }
            }
        }
        if clean_rel.as_os_str().is_empty() {
            return Err(StaticPathError::NotFound);
        }

        let joined = self.canonical_root.join(&clean_rel);
        let canon = match fs::canonicalize(&joined) {
            Ok(p) => p,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                // Kiểm tra thêm trường hợp thành phần cha là symlink trỏ ra ngoài gốc.
                check_parent_within_root(&self.canonical_root, &clean_rel)?;
                return Err(StaticPathError::NotFound);
            }
            Err(_) => return Err(StaticPathError::Traversal),
        };

        if !canon.starts_with(&self.canonical_root) {
            return Err(StaticPathError::Traversal);
        }
        let meta = fs::metadata(&canon).map_err(|_| StaticPathError::NotFound)?;
        if !meta.is_file() {
            return Err(StaticPathError::NotFound);
        }
        if meta.len() > MAX_STATIC_FILE_BYTES {
            return Err(StaticPathError::TooLarge);
        }
        Ok((canon, is_cup_html))
    }
}

fn resolve_path_preserving_symlinks(abs: &Path) -> Result<PathBuf, BridgeError> {
    let mut resolved = PathBuf::new();
    for comp in abs.components() {
        match comp {
            Component::Prefix(p) => resolved.push(p.as_os_str()),
            Component::RootDir => resolved.push(comp.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                if let Ok(canon) = fs::canonicalize(&resolved) {
                    resolved = canon;
                }
                resolved.pop();
                if let Ok(canon) = fs::canonicalize(&resolved) {
                    resolved = canon;
                }
            }
            Component::Normal(part) => {
                resolved.push(part);
                match fs::canonicalize(&resolved) {
                    Ok(canon) => resolved = canon,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(err) => return Err(err.into()),
                }
            }
        }
    }
    Ok(resolved)
}

fn check_parent_within_root(root: &Path, clean_rel: &Path) -> Result<(), StaticPathError> {
    let mut cursor = root.to_path_buf();
    for comp in clean_rel.components() {
        cursor.push(comp);
        if let Ok(resolved) = fs::canonicalize(&cursor)
            && !resolved.starts_with(root)
        {
            return Err(StaticPathError::Traversal);
        }
    }
    Ok(())
}

fn percent_decode_utf8(input: &str) -> Result<String, StaticPathError> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return Err(StaticPathError::Traversal);
            }
            let hi = hex_nibble(bytes[i + 1]).ok_or(StaticPathError::Traversal)?;
            let lo = hex_nibble(bytes[i + 2]).ok_or(StaticPathError::Traversal)?;
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| StaticPathError::Traversal)
}

const fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Chèn `<meta name="liva-cup-token" content="{token}">` vào `cup.html`.
///
/// Chặn ký tự không phải hex ASCII ở `token` để chống chèn HTML; nếu `cup.html` đã có
/// thẻ meta `liva-cup-token` sẵn thì thay thế sạch, ngược lại chèn trước `</head>`.
pub fn inject_cup_token_meta(html: &str, token: &str) -> Result<String, BridgeError> {
    if token.is_empty() || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(BridgeError::Protocol(
            "session token không phải hex ASCII hợp lệ".to_string(),
        ));
    }

    let meta_tag = format!(r#"<meta name="liva-cup-token" content="{token}">"#);
    let cleaned = strip_existing_token_meta(html);

    if let Some(pos) = find_ascii_case_insensitive(&cleaned, "</head>") {
        let mut out = String::with_capacity(cleaned.len() + meta_tag.len() + 2);
        out.push_str(&cleaned[..pos]);
        out.push_str(&meta_tag);
        out.push('\n');
        out.push_str(&cleaned[pos..]);
        return Ok(out);
    }

    if let Some(pos) = find_ascii_case_insensitive(&cleaned, "<head>") {
        let insert_at = pos + "<head>".len();
        let mut out = String::with_capacity(cleaned.len() + meta_tag.len() + 2);
        out.push_str(&cleaned[..insert_at]);
        out.push('\n');
        out.push_str(&meta_tag);
        out.push_str(&cleaned[insert_at..]);
        return Ok(out);
    }

    Ok(format!("{meta_tag}\n{cleaned}"))
}

fn strip_existing_token_meta(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let mut out = String::with_capacity(html.len());
    let mut cursor = 0usize;
    while let Some(rel_start) = lower[cursor..].find("<meta") {
        let start = cursor + rel_start;
        let Some(rel_end) = lower[start..].find('>') else {
            break;
        };
        let end = start + rel_end + 1;
        if lower[start..end].contains("liva-cup-token") {
            out.push_str(&html[cursor..start]);
            cursor = end;
        } else {
            out.push_str(&html[cursor..end]);
            cursor = end;
        }
    }
    out.push_str(&html[cursor..]);
    out
}

fn find_ascii_case_insensitive(haystack: &str, needle: &str) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack
        .to_ascii_lowercase()
        .find(&needle.to_ascii_lowercase())
}

/// Đoán `Content-Type` theo phần mở rộng tệp tĩnh của bundle Vite/HTML.
pub fn content_type_for(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase());
    match ext.as_deref() {
        Some("html") | Some("htm") => "text/html; charset=utf-8",
        Some("js") | Some("mjs") => "application/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json") | Some("map") => "application/json; charset=utf-8",
        Some("wasm") => "application/wasm",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("ico") => "image/x-icon",
        Some("woff2") => "font/woff2",
        Some("vrm") | Some("glb") | Some("bin") => "application/octet-stream",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_path_blocks_traversal_and_serves_cup_html() {
        let root_tmp = tempfile::tempdir().expect("outer tempdir");
        let web_dir = root_tmp.path().join("dist");
        let assets_dir = web_dir.join("assets");
        fs::create_dir_all(&assets_dir).expect("mkdir assets");

        fs::write(
            web_dir.join("cup.html"),
            "<!doctype html><html><head><title>Cup</title></head><body></body></html>",
        )
        .expect("write cup.html");
        fs::write(assets_dir.join("app.js"), "console.log('ok');").expect("write js");
        fs::write(root_tmp.path().join("secret.txt"), "top-secret").expect("write outside");

        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(
                root_tmp.path().join("secret.txt"),
                web_dir.join("escape_link.txt"),
            )
            .expect("symlink");
        }

        let dir = StaticWebDir::open(&web_dir).expect("open static dir");

        let (p_root, is_cup) = dir.resolve_safe_path("/").expect("root maps to cup.html");
        assert!(is_cup);
        assert!(p_root.ends_with("cup.html"));

        let (p_js, is_js_cup) = dir.resolve_safe_path("/assets/app.js?v=1").expect("js");
        assert!(!is_js_cup);
        assert_eq!(
            content_type_for(&p_js),
            "application/javascript; charset=utf-8"
        );

        assert_eq!(
            dir.resolve_safe_path("/../secret.txt").unwrap_err(),
            StaticPathError::Traversal
        );
        assert_eq!(
            dir.resolve_safe_path("/assets/../../secret.txt")
                .unwrap_err(),
            StaticPathError::Traversal
        );
        assert_eq!(
            dir.resolve_safe_path("/%2e%2e/secret.txt").unwrap_err(),
            StaticPathError::Traversal
        );
        assert_eq!(
            dir.resolve_safe_path("/..\\secret.txt").unwrap_err(),
            StaticPathError::Traversal
        );
        assert_eq!(
            dir.resolve_safe_path("/missing.js").unwrap_err(),
            StaticPathError::NotFound
        );

        assert_eq!(
            dir.resolve_safe_path("/.env").unwrap_err(),
            StaticPathError::Traversal
        );
        assert_eq!(
            dir.resolve_safe_path("/assets/.secret").unwrap_err(),
            StaticPathError::Traversal
        );
        assert_eq!(
            dir.resolve_safe_path("/.git/config").unwrap_err(),
            StaticPathError::Traversal
        );

        assert!(dir.contains_path(&web_dir.join("nested/state")).unwrap());
        assert!(
            dir.contains_path(&web_dir.join("nonexistent/../nested"))
                .unwrap()
        );
        assert!(dir.contains_path(&web_dir).unwrap());
        assert!(
            !dir.contains_path(&web_dir.join("nonexistent/../../outside"))
                .unwrap()
        );
        assert!(!dir.contains_path(&root_tmp.path().join("state")).unwrap());

        #[cfg(unix)]
        assert_eq!(
            dir.resolve_safe_path("/escape_link.txt").unwrap_err(),
            StaticPathError::Traversal
        );
    }

    #[cfg(unix)]
    #[test]
    fn contains_path_resolves_symlink_before_parent_dir() {
        let outer = tempfile::tempdir().expect("outer tempdir");
        let web_dir = outer.path().join("web");
        let sub_dir = web_dir.join("sub");
        fs::create_dir_all(&sub_dir).expect("mkdir web/sub");
        std::os::unix::fs::symlink(&sub_dir, outer.path().join("link")).expect("symlink");

        let dir = StaticWebDir::open(&web_dir).expect("open web_dir");
        assert!(
            dir.contains_path(&outer.path().join("link/../state"))
                .unwrap()
        );
        assert!(
            dir.contains_path(&outer.path().join("link/../sub/deep"))
                .unwrap()
        );
        assert!(
            !dir.contains_path(&outer.path().join("link/../../outside_state"))
                .unwrap()
        );
    }

    #[test]
    fn inject_meta_inserts_and_replaces_without_leaking_html() {
        let raw = "<html><head><title>LIVA</title><meta name=\"liva-cup-token\" content=\"old\"></head><body></body></html>";
        let injected = inject_cup_token_meta(raw, "0123abcd").expect("inject");
        assert!(injected.contains(r#"<meta name="liva-cup-token" content="0123abcd">"#));
        assert!(!injected.contains("content=\"old\""));

        assert!(inject_cup_token_meta(raw, "bad\"token").is_err());
    }
}
