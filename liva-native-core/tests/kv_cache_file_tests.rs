//! N16: khoá, đường dẫn và quyết định dùng/bỏ file KV persona (không cần model).

use liva_native_core::llm::kv_cache_file::{
    KvCacheKey, LoadDecision, cache_dir, cache_path_in, decide_loaded, enabled_from, hash_tokens,
    temp_path_in,
};
use llama_cpp_2::token::LlamaToken;
use std::path::Path;

fn toks(v: &[i32]) -> Vec<LlamaToken> {
    v.iter().map(|&i| LlamaToken::new(i)).collect()
}

fn base_key() -> KvCacheKey {
    KvCacheKey {
        model_path: "models/a.gguf".into(),
        model_size: 100,
        model_mtime_secs: 200,
        persona_hash: hash_tokens(&toks(&[1, 2, 3])),
        kv_type: "Q8_0".into(),
        n_ctx: 4096,
        crate_version: "0.1.0".into(),
    }
}

#[test]
fn key_changes_with_every_component() {
    let base = base_key().digest();
    assert_eq!(base, base_key().digest());
    let variants = [
        KvCacheKey {
            model_path: "models/b.gguf".into(),
            ..base_key()
        },
        KvCacheKey {
            model_size: 101,
            ..base_key()
        },
        KvCacheKey {
            model_mtime_secs: 201,
            ..base_key()
        },
        KvCacheKey {
            persona_hash: hash_tokens(&toks(&[1, 2, 4])),
            ..base_key()
        },
        KvCacheKey {
            kv_type: "F16".into(),
            ..base_key()
        },
        KvCacheKey {
            n_ctx: 8192,
            ..base_key()
        },
        KvCacheKey {
            crate_version: "0.2.0".into(),
            ..base_key()
        },
    ];
    for v in variants {
        assert_ne!(v.digest(), base);
    }
}

#[test]
fn token_hash_depends_on_order_and_length() {
    assert_ne!(hash_tokens(&toks(&[1, 2])), hash_tokens(&toks(&[2, 1])));
    assert_ne!(hash_tokens(&toks(&[1])), hash_tokens(&toks(&[1, 0])));
}

#[test]
fn hostile_keys_stay_inside_dir() {
    let dir = Path::new("data").join("kv_cache");
    for key in [
        "..",
        "../../etc/passwd",
        "..\\..\\x",
        "a/b/c",
        "C:\\Windows\\x",
        "",
        "/abs/path",
        "ké\0y",
    ] {
        for p in [cache_path_in(&dir, key), temp_path_in(&dir, key)] {
            assert_eq!(p.parent(), Some(dir.as_path()), "key {key:?} -> {p:?}");
            let name = p.file_name().unwrap().to_string_lossy().into_owned();
            assert!(
                !name.starts_with('.') && !name.contains(['/', '\\']),
                "{name}"
            );
        }
    }
}

#[test]
fn normal_digest_maps_to_flat_file() {
    let dir = Path::new("d");
    let k = base_key().digest();
    assert_eq!(cache_path_in(dir, &k), dir.join(format!("{k}.kvseq")));
}

#[test]
fn cache_dir_is_under_data_dir() {
    // `paths` là module riêng của crate; ở đây chỉ kiểm tên thư mục con cố định.
    assert_eq!(cache_dir().file_name().unwrap(), "kv_cache");
}

#[test]
fn decide_uses_only_exact_match() {
    let exp = toks(&[1, 2, 3]);
    assert_eq!(decide_loaded(&exp, &toks(&[1, 2, 3])), LoadDecision::Use(3));
    assert_eq!(decide_loaded(&exp, &toks(&[1, 2])), LoadDecision::Discard);
    assert_eq!(
        decide_loaded(&exp, &toks(&[1, 2, 3, 4])),
        LoadDecision::Discard
    );
    assert_eq!(
        decide_loaded(&exp, &toks(&[1, 2, 9])),
        LoadDecision::Discard
    );
    assert_eq!(decide_loaded(&exp, &[]), LoadDecision::Discard);
    assert_eq!(decide_loaded(&[], &[]), LoadDecision::Discard);
}

#[test]
fn env_switch() {
    assert!(enabled_from(None));
    assert!(enabled_from(Some("1")));
    assert!(enabled_from(Some("")));
    assert!(!enabled_from(Some("0")));
    assert!(!enabled_from(Some(" 0 ")));
}
