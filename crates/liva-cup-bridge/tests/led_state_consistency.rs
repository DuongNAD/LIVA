#![forbid(unsafe_code)]
//! Kiểm tra nhất quán bảng trạng thái LED trong
//! `docs/03-phat-trien-van-hanh/06-huong-dan-nguoi-dung-coc-lyra.md` (§3.5)
//! với payload WLED thực tế mà `crates/liva-cup-bridge/src/wled.rs` tạo ra (Thẻ K4).

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use liva_cup_bridge::wled::{
    DEFAULT_WLED_MAX_BRIGHTNESS, WLED_ALLOWED_PATHS, WLED_ALLOWED_PRESETS, build_wled_state_payload,
};
use serde_json::{Map, Value, json};

#[derive(Debug, Clone, PartialEq, Eq)]
struct DocLedRow {
    preset: String,
    on: bool,
    bri: u64,
    rgb: Option<[u64; 3]>,
    fx: Option<u64>,
}

fn extract_first_backtick(cell: &str) -> Option<&str> {
    let start = cell.find('`')?;
    let rest = &cell[start + 1..];
    let end = rest.find('`')?;
    Some(rest[..end].trim())
}

fn parse_rgb_cell(cell: &str) -> Result<Option<[u64; 3]>, String> {
    let trimmed = cell.trim();
    if trimmed.starts_with('—') || trimmed.starts_with('-') {
        return Ok(None);
    }
    let inner = extract_first_backtick(trimmed)
        .ok_or_else(|| format!("ô màu thiếu dấu backtick `[R, G, B]`: {trimmed:?}"))?;
    let stripped = inner
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .ok_or_else(|| format!("ô màu không đúng dạng [R, G, B]: {inner:?}"))?;
    let parts: Vec<&str> = stripped.split(',').map(str::trim).collect();
    if parts.len() != 3 {
        return Err(format!("ô màu phải có đúng 3 kênh RGB: {inner:?}"));
    }
    let r = parts[0]
        .parse::<u64>()
        .map_err(|e| format!("kênh R không hợp lệ ({inner:?}): {e}"))?;
    let g = parts[1]
        .parse::<u64>()
        .map_err(|e| format!("kênh G không hợp lệ ({inner:?}): {e}"))?;
    let b = parts[2]
        .parse::<u64>()
        .map_err(|e| format!("kênh B không hợp lệ ({inner:?}): {e}"))?;
    Ok(Some([r, g, b]))
}

fn parse_fx_cell(cell: &str) -> Result<Option<u64>, String> {
    let trimmed = cell.trim();
    if trimmed.starts_with('—') || trimmed.starts_with('-') {
        return Ok(None);
    }
    let inner = extract_first_backtick(trimmed)
        .ok_or_else(|| format!("ô hiệu ứng thiếu dấu backtick `<fx>`: {trimmed:?}"))?;
    let fx = inner
        .parse::<u64>()
        .map_err(|e| format!("mã hiệu ứng fx không hợp lệ ({inner:?}): {e}"))?;
    Ok(Some(fx))
}

fn parse_led_table_from_markdown(md: &str) -> Result<Vec<DocLedRow>, String> {
    let mut in_section = false;
    let mut in_table = false;
    let mut rows = Vec::new();

    for raw_line in md.lines() {
        let line = raw_line.trim();
        if line.starts_with("### 3.5 ") {
            in_section = true;
            continue;
        }
        if in_section && (line.starts_with("## ") || line.starts_with("### ")) {
            break;
        }
        if !in_section {
            continue;
        }

        if !in_table {
            if line.starts_with("| Preset (`preset`)") {
                in_table = true;
            }
            continue;
        }

        if !line.starts_with('|') {
            if !rows.is_empty() {
                break;
            }
            continue;
        }

        let cells: Vec<&str> = line.trim_matches('|').split('|').map(str::trim).collect();
        if cells.len() != 5 {
            return Err(format!("hàng bảng LED phải có đúng 5 cột: {line:?}"));
        }
        // Bỏ qua dòng phân cách `|---|---|---|---|---|`
        if cells
            .iter()
            .all(|c| c.chars().all(|ch| ch == '-' || ch == ':'))
        {
            continue;
        }

        let preset = extract_first_backtick(cells[0])
            .ok_or_else(|| format!("ô preset thiếu backtick: {:?}", cells[0]))?
            .to_string();
        let on_str = extract_first_backtick(cells[1])
            .ok_or_else(|| format!("ô on thiếu backtick cho preset '{preset}': {:?}", cells[1]))?;
        let on = match on_str {
            "true" => true,
            "false" => false,
            other => {
                return Err(format!(
                    "giá trị on không hợp lệ cho preset '{preset}': {other:?}"
                ));
            }
        };
        let bri_str = extract_first_backtick(cells[2])
            .ok_or_else(|| format!("ô bri thiếu backtick cho preset '{preset}': {:?}", cells[2]))?;
        let bri = bri_str.parse::<u64>().map_err(|e| {
            format!("giá trị bri không hợp lệ cho preset '{preset}' ({bri_str:?}): {e}")
        })?;
        let rgb = parse_rgb_cell(cells[3]).map_err(|e| format!("preset '{preset}': {e}"))?;
        let fx = parse_fx_cell(cells[4]).map_err(|e| format!("preset '{preset}': {e}"))?;

        rows.push(DocLedRow {
            preset,
            on,
            bri,
            rgb,
            fx,
        });
    }

    if !in_section {
        return Err("không tìm thấy mục `### 3.5` trong tài liệu Cốc Lyra".to_string());
    }
    if !in_table || rows.is_empty() {
        return Err("không tìm thấy bảng preset LED trong mục `### 3.5`".to_string());
    }
    Ok(rows)
}

fn verify_doc_matches_wled(md: &str) -> Result<(), String> {
    let rows = parse_led_table_from_markdown(md)?;

    let mut by_preset: BTreeMap<String, DocLedRow> = BTreeMap::new();
    for row in rows {
        if by_preset.insert(row.preset.clone(), row.clone()).is_some() {
            return Err(format!("trùng preset '{}' trong bảng tài liệu", row.preset));
        }
    }

    let doc_presets: BTreeSet<&str> = by_preset.keys().map(String::as_str).collect();
    let code_presets: BTreeSet<&str> = WLED_ALLOWED_PRESETS.iter().copied().collect();
    if doc_presets != code_presets {
        return Err(format!(
            "tập preset trong tài liệu ({doc_presets:?}) lệch với WLED_ALLOWED_PRESETS ({code_presets:?})"
        ));
    }

    for &preset in WLED_ALLOWED_PRESETS {
        let doc_row = &by_preset[preset];
        let mut args = Map::new();
        args.insert("preset".to_string(), Value::String(preset.to_string()));
        let actual = build_wled_state_payload(&args, DEFAULT_WLED_MAX_BRIGHTNESS)
            .map_err(|e| format!("build_wled_state_payload lỗi với preset '{preset}': {e}"))?;

        let actual_on = actual.get("on").and_then(Value::as_bool);
        if actual_on != Some(doc_row.on) {
            return Err(format!(
                "preset '{preset}': tài liệu ghi on={}, mã gửi {actual_on:?}",
                doc_row.on
            ));
        }

        let actual_bri = actual.get("bri").and_then(Value::as_u64);
        if actual_bri != Some(doc_row.bri) {
            return Err(format!(
                "preset '{preset}': tài liệu ghi bri={}, mã gửi {actual_bri:?}",
                doc_row.bri
            ));
        }

        match (doc_row.rgb, doc_row.fx) {
            (Some([r, g, b]), Some(fx)) => {
                let seg0 = actual
                    .get("seg")
                    .and_then(Value::as_array)
                    .and_then(|arr| arr.first())
                    .ok_or_else(|| {
                        format!(
                            "preset '{preset}': tài liệu ghi màu/fx nhưng payload không có seg[0]: {actual}"
                        )
                    })?;
                let expected_col = json!([[r, g, b]]);
                if seg0.get("col") != Some(&expected_col) {
                    return Err(format!(
                        "preset '{preset}': tài liệu ghi col={expected_col}, mã gửi {:?}",
                        seg0.get("col")
                    ));
                }
                if seg0.get("fx").and_then(Value::as_u64) != Some(fx) {
                    return Err(format!(
                        "preset '{preset}': tài liệu ghi fx={fx}, mã gửi {:?}",
                        seg0.get("fx")
                    ));
                }
            }
            (None, None) => {
                if actual.get("seg").is_some() {
                    return Err(format!(
                        "preset '{preset}': tài liệu ghi không gửi seg, nhưng mã gửi {:?}",
                        actual.get("seg")
                    ));
                }
            }
            (rgb, fx) => {
                return Err(format!(
                    "preset '{preset}': tài liệu ghi thiếu màu hoặc fx không đồng bộ (rgb={rgb:?}, fx={fx:?})"
                ));
            }
        }
    }

    let ceiling_token = format!("`{DEFAULT_WLED_MAX_BRIGHTNESS}`");
    if !md.contains(&ceiling_token) {
        return Err(format!(
            "tài liệu không nhắc đúng trần độ sáng mặc định {ceiling_token}"
        ));
    }
    for path in WLED_ALLOWED_PATHS {
        if !md.contains(path) {
            return Err(format!("tài liệu thiếu đường dẫn WLED được phép '{path}'"));
        }
    }

    Ok(())
}

#[test]
fn cup_user_guide_led_table_matches_wled_rs_payloads() {
    let doc_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/03-phat-trien-van-hanh/06-huong-dan-nguoi-dung-coc-lyra.md");
    let content = std::fs::read_to_string(&doc_path).unwrap_or_else(|e| {
        panic!(
            "không đọc được tài liệu hướng dẫn Cốc Lyra tại {}: {e}",
            doc_path.display()
        )
    });

    if let Err(err) = verify_doc_matches_wled(&content) {
        panic!(
            "Bảng LED trong {} lệch với wled.rs: {err}",
            doc_path.display()
        );
    }
}

#[test]
fn led_consistency_checker_catches_drifted_effect_brightness_color_or_missing_preset() {
    let doc_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/03-phat-trien-van-hanh/06-huong-dan-nguoi-dung-coc-lyra.md");
    let valid = std::fs::read_to_string(&doc_path).expect("read valid cup user guide");
    assert!(verify_doc_matches_wled(&valid).is_ok());

    let bad_fx = valid.replace("| `11` (Scan) |", "| `99` (Wrong) |");
    assert_ne!(bad_fx, valid);
    let err_fx = verify_doc_matches_wled(&bad_fx).expect_err("phải bắt lệch mã hiệu ứng fx");
    assert!(
        err_fx.contains("thinking") && err_fx.contains("fx"),
        "{err_fx}"
    );

    let bad_bri = valid.replace("| `alert` | `true` | `128`", "| `alert` | `true` | `160`");
    assert_ne!(bad_bri, valid);
    let err_bri = verify_doc_matches_wled(&bad_bri).expect_err("phải bắt lệch độ sáng đã kẹp trần");
    assert!(
        err_bri.contains("alert") && err_bri.contains("bri"),
        "{err_bri}"
    );

    let bad_color = valid.replace("`[40, 220, 180]`", "`[1, 2, 3]`");
    assert_ne!(bad_color, valid);
    let err_color = verify_doc_matches_wled(&bad_color).expect_err("phải bắt lệch màu RGB");
    assert!(
        err_color.contains("listening") && err_color.contains("col"),
        "{err_color}"
    );

    let missing_preset = valid
        .lines()
        .filter(|l| !l.trim_start().starts_with("| `sleep` |"))
        .collect::<Vec<_>>()
        .join("\n");
    let err_missing =
        verify_doc_matches_wled(&missing_preset).expect_err("phải bắt thiếu hàng preset");
    assert!(
        err_missing.contains("WLED_ALLOWED_PRESETS"),
        "{err_missing}"
    );
}
