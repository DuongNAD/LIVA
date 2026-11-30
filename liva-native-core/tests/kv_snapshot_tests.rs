//! N27: quyết định và guard chụp/khôi phục KV chuỗi chính (ngữ cảnh giả, không cần model).

use liva_native_core::llm::engine::{
    KvSeqOps, kv_snapshot_enabled_from, restore_kv_snapshot, should_snapshot, take_kv_snapshot,
};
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

#[test]
fn chup_loi_tra_none() {
    let mut ctx = FakeCtx {
        kv: vec![1],
        fail_snapshot: true,
        ..Default::default()
    };
    assert!(take_kv_snapshot(&mut ctx, &toks(&[1]), 1).is_none());
}
