//! N27: quyết định và guard chụp/khôi phục KV chuỗi chính (ngữ cảnh giả, không cần model).

use liva_native_core::llm::engine::{
    KvSeqOps, kv_snapshot_enabled_from, restore_kv_snapshot, should_snapshot, snapshot_key_tokens,
    snapshot_still_valid, take_kv_snapshot,
};
use liva_native_core::llm::kv_cache_file::KvCacheKey;
use llama_cpp_2::token::LlamaToken;

fn toks(v: &[i32]) -> Vec<LlamaToken> {
    v.iter().map(|&i| LlamaToken::new(i)).collect()
}

/// Context giả: KV là một dãy số nguyên.
#[derive(Default)]
struct FakeCtx {
    kv: Vec<i32>,
    fail_snapshot: bool,
    fail_restore: bool,
}

impl KvSeqOps for FakeCtx {
    type Snap = Vec<i32>;
    fn kv_snapshot(&mut self) -> Result<(Vec<i32>, usize), String> {
        if self.fail_snapshot {
            return Err("get lỗi".into());
        }
        Ok((self.kv.clone(), self.kv.len() * 4))
    }
    fn kv_restore(&mut self, snap: &Vec<i32>) -> Result<(), String> {
        self.kv.clear();
        if self.fail_restore {
            self.kv.push(-1); // nạp dở dang
            return Err("set lỗi".into());
        }
        self.kv = snap.clone();
        Ok(())
    }
    fn kv_clear(&mut self) {
        self.kv.clear();
    }
}

#[test]
fn bat_tat_theo_bien_moi_truong() {
    assert!(kv_snapshot_enabled_from(None));
    assert!(kv_snapshot_enabled_from(Some("1")));
    assert!(kv_snapshot_enabled_from(Some("")));
    assert!(!kv_snapshot_enabled_from(Some("0")));
    assert!(!kv_snapshot_enabled_from(Some(" OFF ")));
    assert!(!kv_snapshot_enabled_from(Some("false")));
}

#[test]
fn quyet_dinh_chup() {
    assert!(should_snapshot(true, false, 10));
    assert!(!should_snapshot(false, false, 10));
    assert!(!should_snapshot(true, true, 10));
    assert!(!should_snapshot(true, false, 0));
}

#[test]
fn khoi_phuc_sau_loi_goi_phu_dua_last_tokens_ve_persona() {
    let persona = toks(&[1, 2, 3]);
    let mut ctx = FakeCtx {
        kv: vec![1, 2, 3],
        ..Default::default()
    };
    let mut last = persona.clone();
    let mut warm = 3usize;

    let saved = take_kv_snapshot(&mut ctx, &last, warm).expect("chụp được");
    assert_eq!(saved.bytes, 12);

    // Lời gọi phụ ghi đè KV rồi "lỗi".
    ctx.kv = vec![9, 9];
    last = toks(&[9, 9]);
    warm = 0;

    restore_kv_snapshot(&mut ctx, saved, &mut last, &mut warm);
    assert_eq!(ctx.kv, vec![1, 2, 3]);
    assert_eq!(last, persona);
    assert_eq!(warm, 3);
}

#[test]
fn khoi_phuc_loi_xoa_kv_va_last_tokens() {
    let mut ctx = FakeCtx {
        kv: vec![1, 2, 3],
        ..Default::default()
    };
    let mut last = toks(&[1, 2, 3]);
    let mut warm = 3usize;
    let saved = take_kv_snapshot(&mut ctx, &last, warm).expect("chụp được");

    ctx.kv = vec![7];
    ctx.fail_restore = true;
    restore_kv_snapshot(&mut ctx, saved, &mut last, &mut warm);

    // Không bao giờ để last_tokens khác nội dung KV thật.
    assert!(ctx.kv.is_empty());
    assert!(last.is_empty());
    assert_eq!(warm, 0);
}

// ---- N27g: quyết định khôi phục dùng chung khoá N16 ----

fn khoa() -> KvCacheKey {
    KvCacheKey {
        model_path: "/m/a.gguf".into(),
        model_size: 100,
        model_mtime_secs: 5,
        persona_hash: "h1".into(),
        kv_type: "f16".into(),
        n_ctx: 4096,
        crate_version: "0.0.0".into(),
    }
}

#[test]
fn khoa_bang_nhau_thi_khoi_phuc() {
    let k = khoa();
    // Khoá bằng nhau thắng cả khi cờ đường dẫn/n_ctx nói khác.
    assert!(snapshot_still_valid(Some(&k), Some(&k.clone()), false));
}

#[test]
fn khoa_khac_thi_bo() {
    let k = khoa();
    let mut size = k.clone();
    size.model_size += 1;
    let mut ctx = k.clone();
    ctx.n_ctx = 8192;
    let mut persona = k.clone();
    persona.persona_hash = "h2".into();
    for khac in [size, ctx, persona] {
        assert!(!snapshot_still_valid(Some(&k), Some(&khac), true));
    }
}

#[test]
fn thieu_khoa_thi_theo_duong_dan_va_n_ctx() {
    let k = khoa();
    for (b, a) in [(None, Some(&k)), (Some(&k), None), (None, None)] {
        assert!(snapshot_still_valid(b, a, true));
        assert!(!snapshot_still_valid(b, a, false));
    }
}

#[test]
fn token_khoa_theo_warm() {
    let t = toks(&[1, 2, 3, 4]);
    assert_eq!(snapshot_key_tokens(&t, 0), &t[..]);
    assert_eq!(snapshot_key_tokens(&t, 2), &t[..2]);
    assert_eq!(snapshot_key_tokens(&t, 9), &t[..]);
}

#[test]
fn chup_loi_tra_none() {
    let mut ctx = FakeCtx {
        kv: vec![1],
        fail_snapshot: true,
        ..Default::default()
    };
    assert!(take_kv_snapshot(&mut ctx, &toks(&[1]), 1).is_none());
}
