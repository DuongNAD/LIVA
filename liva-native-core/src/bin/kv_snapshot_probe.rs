//! `kv_snapshot_probe` — N27 bước (0): đo chụp KV của tiền tố persona so với
//! warm-up lại, trên cùng máy, cùng model.
//!
//! Ba phép đo (mỗi phép `--repeat` lần, in min/p50/max ms):
//! - (a) warm-up lại: xoá KV chuỗi 0 rồi prefill lại toàn bộ tiền tố persona;
//! - (b) chụp RAM: `state_seq_get` chuỗi 0, xoá KV, `state_seq_set` lại;
//! - (c) file: `state_seq_save_file` rồi `state_seq_load_file` (cơ chế của N16).
//!
//! Sau (b) và (c) kiểm tính đúng: sinh 1 bước từ cùng một đuôi prompt cố định và
//! so logits/token top-1 với bản tham chiếu lấy ngay sau warm-up.
//!
//! ```text
//! cargo run --release --bin kv_snapshot_probe -j 2 -- --model path/to/model.gguf --repeat 5
//! ```
//!
//! Chỉ là công cụ đo: không đổi hành vi của lõi, không ghi vào thư mục dữ liệu
//! của người dùng (file KV của phép (c) nằm trong thư mục tạm và bị xoá cuối chạy).

use liva_native_core::llm::engine::{
    LlamaRouterManager, SwapOutcome, persona_prefix_tokens, prefill_tail,
};
use liva_native_core::llm::kv_cache_file::{cache_path_in, temp_path_in};
use liva_native_core::llm::persona::PERSONA_LIVA;
use llama_cpp_2::context::LlamaContext;
use llama_cpp_2::context::session::LlamaStateSeqFlags;
use llama_cpp_2::model::AddBos;
use llama_cpp_2::token::LlamaToken;
use std::path::PathBuf;
use std::time::Instant;

/// Mặc định `n_ctx` của lõi (`boot.rs`, biến `LIVA_LLM_N_CTX`).
const N_CTX_MAC_DINH: usize = 4096;
const REPEAT_MAC_DINH: usize = 5;

/// Đuôi prompt cố định dùng để kiểm logits sau khi nạp lại KV.
const DUOI_KIEM: &str = "Xin chào, bạn khỏe không?";

#[derive(Debug, PartialEq, Eq)]
struct Args {
    model: PathBuf,
    n_ctx: usize,
    n_gpu_layers: Option<u32>,
    repeat: usize,
}

fn parse_args(args: &[String]) -> Result<Args, String> {
    let mut model: Option<PathBuf> = None;
    let mut n_ctx = N_CTX_MAC_DINH;
    let mut n_gpu_layers = None;
    let mut repeat = REPEAT_MAC_DINH;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut gia_tri = |ten: &str| {
            it.next()
                .cloned()
                .ok_or_else(|| format!("thiếu giá trị cho {ten}"))
        };
        match a.as_str() {
            "--model" => model = Some(PathBuf::from(gia_tri("--model")?)),
            "--n-ctx" => {
                n_ctx = gia_tri("--n-ctx")?
                    .parse()
                    .map_err(|_| "--n-ctx phải là số nguyên dương".to_string())?;
            }
            "--n-gpu-layers" => {
                n_gpu_layers = Some(
                    gia_tri("--n-gpu-layers")?
                        .parse()
                        .map_err(|_| "--n-gpu-layers phải là số nguyên không âm".to_string())?,
                );
            }
            "--repeat" => {
                repeat = gia_tri("--repeat")?
                    .parse()
                    .map_err(|_| "--repeat phải là số nguyên dương".to_string())?;
            }
            khac => return Err(format!("tham số không hiểu: {khac}")),
        }
    }
    if n_ctx == 0 {
        return Err("--n-ctx phải lớn hơn 0".to_string());
    }
    if repeat == 0 {
        return Err("--repeat phải lớn hơn 0".to_string());
    }
    Ok(Args {
        model: model.ok_or("thiếu --model <gguf>")?,
        n_ctx,
        n_gpu_layers,
        repeat,
    })
}

/// min / p50 / max (ms) của các mẫu; p50 là phần tử giữa sau khi sắp xếp
/// (với số mẫu chẵn lấy phần tử thấp hơn trong hai phần tử giữa).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Stats {
    min: f64,
    p50: f64,
    max: f64,
}

fn stats(mau: &[f64]) -> Stats {
    let mut s = mau.to_vec();
    s.sort_by(|a, b| a.total_cmp(b));
    Stats {
        min: s[0],
        p50: s[(s.len() - 1) / 2],
        max: s[s.len() - 1],
    }
}

fn in_stats(nhan: &str, s: Stats) {
    println!(
        "  {nhan:<28} min {:>9.1} · p50 {:>9.1} · max {:>9.1} ms",
        s.min, s.p50, s.max
    );
}

fn stats_json(s: Stats) -> serde_json::Value {
    serde_json::json!({ "min_ms": s.min, "p50_ms": s.p50, "max_ms": s.max })
}

/// Dấu mốc ra stderr trước/sau mỗi bước: nếu tiến trình chết (SIGSEGV trong
/// llama.cpp không có backtrace), dòng cuối cùng cho biết chết ở bước nào.
fn moc(buoc: &str, pha: &str) {
    eprintln!("[probe] {buoc} {pha}");
}

fn ms_since(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

/// Kết quả một lần sinh 1 bước từ đuôi kiểm.
struct Buoc {
    top1: i32,
    /// Toàn bộ logits của bước kế (so max |diff| trên cả vocab).
    logits: Vec<f32>,
}

/// Decode `duoi` ngay sau `tien_to` (đã có trong KV) bằng đúng `prefill_tail` của
/// vòng sinh (logits chỉ ở token cuối của khúc cuối), đọc logits ở chỉ số đó, rồi
/// cắt phần đuôi khỏi KV để KV trở lại đúng `tien_to.len()` token.
fn sinh_mot_buoc(
    ctx: &mut LlamaContext,
    tien_to: &[LlamaToken],
    duoi: &[LlamaToken],
) -> Result<Buoc, String> {
    let n = tien_to.len();
    let tat_ca: Vec<LlamaToken> = tien_to.iter().chain(duoi).copied().collect();
    let mut ghi = Vec::new();
    moc("step.prefill_tail", "begin");
    let idx = prefill_tail(ctx, &mut ghi, &tat_ca, n, "Decode đuôi kiểm lỗi")?;
    moc("step.prefill_tail", "end");
    if idx < 0 {
        return Err("đuôi kiểm rỗng, không có logits".to_string());
    }
    moc("step.logits", "begin");
    let logits = ctx.get_logits_ith(idx).to_vec();
    let top1 = logits
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .map(|(i, _)| i as i32)
        .ok_or("logits rỗng")?;
    moc("step.logits", "end");
    moc("step.trim", "begin");
    match ctx.clear_kv_cache_seq(Some(0), Some(n as u32), None) {
        Ok(true) => {}
        Ok(false) => return Err("cắt đuôi kiểm khỏi KV thất bại (trả false)".to_string()),
        Err(e) => return Err(format!("cắt đuôi kiểm khỏi KV lỗi: {e:?}")),
    }
    moc("step.trim", "end");
    Ok(Buoc { top1, logits })
}

fn so_sanh(nhan: &str, tham_chieu: &Buoc, thu: &Buoc) -> serde_json::Value {
    let max_abs_diff = tham_chieu
        .logits
        .iter()
        .zip(&thu.logits)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0_f32, f32::max);
    let top1_khop = tham_chieu.top1 == thu.top1;
    println!(
        "  kiểm {nhan}: top-1 {} (tham chiếu {} / thử {}) · max|Δlogit| = {max_abs_diff:e}",
        if top1_khop { "KHỚP" } else { "LỆCH" },
        tham_chieu.top1,
        thu.top1
    );
    serde_json::json!({
        "top1_match": top1_khop,
        "top1_reference": tham_chieu.top1,
        "top1_tested": thu.top1,
        "max_abs_logit_diff": max_abs_diff,
    })
}

fn chay(args: &Args) -> Result<serde_json::Value, String> {
    moc("load", "begin");
    let mut mgr = LlamaRouterManager::new(args.n_ctx, 0)?;
    let ngl = args
        .n_gpu_layers
        .or_else(|| {
            std::env::var("LIVA_LLM_N_GPU_LAYERS")
                .ok()
                .and_then(|v| v.parse().ok())
        })
        .unwrap_or_else(liva_native_core::boot::gpu_layers_mac_dinh);
    eprintln!(
        "[bước] nạp {:?} (n_ctx={}, ngl={ngl})",
        args.model, args.n_ctx
    );
    match mgr.swap_model_blocking(&args.model, Some(args.n_ctx), Some(ngl), Some(false))? {
        SwapOutcome::Target => {}
        SwapOutcome::RolledBack(l) => return Err(format!("nạp model lỗi: {l}")),
    }
    let engine = mgr.engine.as_mut().ok_or("không có engine sau khi nạp")?;
    moc("load", "end");

    let tokens = persona_prefix_tokens(&engine.model, PERSONA_LIVA)?;
    let n = tokens.len();
    if n + 64 >= args.n_ctx {
        return Err(format!(
            "tiền tố persona {n} token không lọt n_ctx={} (cần chừa chỗ cho đuôi kiểm)",
            args.n_ctx
        ));
    }
    let duoi = engine
        .model
        .str_to_token(DUOI_KIEM, AddBos::Never)
        .map_err(|e| format!("StringToTokenError: {e:?}"))?;
    println!("persona: {n} token · đuôi kiểm: {} token", duoi.len());

    let warm = |ctx: &mut LlamaContext| -> Result<(), String> {
        ctx.clear_kv_cache();
        let mut ghi = Vec::new();
        prefill_tail(ctx, &mut ghi, &tokens, 0, "Decode failed").map(|_| ())
    };

    // Khởi động nguội một lần (không tính): lần decode đầu thường chậm do cấp phát.
    moc("warmup#cold", "begin");
    warm(&mut engine.context)?;
    moc("warmup#cold", "end");

    // (a) warm-up lại.
    let mut mau_a = Vec::new();
    for i in 0..args.repeat {
        let nhan = format!("warmup#{i}");
        moc(&nhan, "begin");
        let t = Instant::now();
        warm(&mut engine.context)?;
        mau_a.push(ms_since(t));
        moc(&nhan, "end");
    }
    moc("reference", "begin");
    let tham_chieu = sinh_mot_buoc(&mut engine.context, &tokens, &duoi)?;
    moc("reference", "end");

    // (b) chụp RAM.
    let (mut get_ms, mut set_ms, mut tong_ms) = (Vec::new(), Vec::new(), Vec::new());
    let mut bytes_ram = 0usize;
    for _ in 0..args.repeat {
        moc("seq_get", "begin");
        let t0 = Instant::now();
        let snap = engine
            .context
            .state_seq_get(0, LlamaStateSeqFlags::empty())
            .map_err(|e| format!("state_seq_get: {e:?}"))?;
        let g = ms_since(t0);
        bytes_ram = snap.byte_len();
        moc("seq_get", "end");
        moc("clear", "begin");
        engine.context.clear_kv_cache();
        moc("clear", "end");
        moc("seq_set", "begin");
        let t1 = Instant::now();
        engine
            .context
            .state_seq_set(&snap, 0)
            .map_err(|e| format!("state_seq_set: {e:?}"))?;
        let s = ms_since(t1);
        moc("seq_set", "end");
        get_ms.push(g);
        set_ms.push(s);
        tong_ms.push(g + s);
    }
    moc("check", "begin");
    let kiem_ram = so_sanh(
        "RAM",
        &tham_chieu,
        &sinh_mot_buoc(&mut engine.context, &tokens, &duoi)?,
    );
    moc("check", "end");

    // (c) file (hàm N16: state_seq_save_file / state_seq_load_file), trong thư mục tạm.
    let dir = std::env::temp_dir().join(format!("liva_kv_snapshot_probe_{}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| format!("tạo thư mục tạm: {e}"))?;
    let path = cache_path_in(&dir, "probe");
    let tmp = temp_path_in(&dir, "probe");
    let (mut save_ms, mut load_ms, mut file_tong_ms) = (Vec::new(), Vec::new(), Vec::new());
    let mut bytes_file = 0usize;
    let ket_qua_file = (|| -> Result<serde_json::Value, String> {
        for _ in 0..args.repeat {
            moc("file_save", "begin");
            let t0 = Instant::now();
            bytes_file = engine
                .context
                .state_seq_save_file(&tmp, 0, &tokens)
                .map_err(|e| format!("state_seq_save_file: {e}"))?;
            std::fs::rename(&tmp, &path).map_err(|e| format!("rename: {e}"))?;
            let sv = ms_since(t0);
            moc("file_save", "end");
            moc("clear", "begin");
            engine.context.clear_kv_cache();
            moc("clear", "end");
            moc("file_load", "begin");
            let t1 = Instant::now();
            let (doc, _) = engine
                .context
                .state_seq_load_file(&path, 0, n)
                .map_err(|e| format!("state_seq_load_file: {e}"))?;
            let ld = ms_since(t1);
            moc("file_load", "end");
            if doc != tokens {
                return Err("dãy token trong file không trùng tiền tố persona".to_string());
            }
            save_ms.push(sv);
            load_ms.push(ld);
            file_tong_ms.push(sv + ld);
        }
        moc("check_file", "begin");
        let kq = so_sanh(
            "file",
            &tham_chieu,
            &sinh_mot_buoc(&mut engine.context, &tokens, &duoi)?,
        );
        moc("check_file", "end");
        Ok(kq)
    })();
    let _ = std::fs::remove_dir_all(&dir);
    let kiem_file = ket_qua_file?;

    println!("\n=== Kết quả ({} lần mỗi phép) ===", args.repeat);
    let sa = stats(&mau_a);
    in_stats("(a) warm-up lại", sa);
    in_stats("(b) RAM state_seq_get", stats(&get_ms));
    in_stats("(b) RAM state_seq_set", stats(&set_ms));
    let sb = stats(&tong_ms);
    in_stats("(b) RAM get+set", sb);
    in_stats("(c) file save", stats(&save_ms));
    in_stats("(c) file load", stats(&load_ms));
    let sc = stats(&file_tong_ms);
    in_stats("(c) file save+load", sc);
    println!("  kích thước chụp RAM : {bytes_ram} byte");
    println!("  kích thước file KV  : {bytes_file} byte");
    println!(
        "  p50 RAM get+set / warm-up = {:.3}× · p50 file save+load / warm-up = {:.3}×",
        sb.p50 / sa.p50,
        sc.p50 / sa.p50
    );

    Ok(serde_json::json!({
        "probe": "kv_snapshot_probe",
        "model": args.model.to_string_lossy(),
        "n_ctx": args.n_ctx,
        "n_gpu_layers": ngl,
        "repeat": args.repeat,
        "persona_tokens": n,
        "warmup": stats_json(sa),
        "ram_get": stats_json(stats(&get_ms)),
        "ram_set": stats_json(stats(&set_ms)),
        "ram_get_set": stats_json(sb),
        "ram_bytes": bytes_ram,
        "ram_verify": kiem_ram,
        "file_save": stats_json(stats(&save_ms)),
        "file_load": stats_json(stats(&load_ms)),
        "file_save_load": stats_json(sc),
        "file_bytes": bytes_file,
        "file_verify": kiem_file,
        "ram_over_warmup_p50": sb.p50 / sa.p50,
        "file_over_warmup_p50": sc.p50 / sa.p50,
    }))
}

fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let args = match parse_args(&argv) {
        Ok(a) => a,
        Err(e) => {
            eprintln!(
                "{e}\ncách dùng: kv_snapshot_probe --model <gguf> [--n-ctx N] [--n-gpu-layers N] [--repeat N]"
            );
            std::process::exit(2);
        }
    };
    match chay(&args) {
        Ok(j) => println!("{j}"),
        Err(e) => {
            eprintln!("kv_snapshot_probe lỗi: {e}");
            std::process::exit(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn mac_dinh_khi_chi_co_model() {
        let a = parse_args(&v(&["--model", "m.gguf"])).unwrap();
        assert_eq!(a.model, PathBuf::from("m.gguf"));
        assert_eq!(a.n_ctx, N_CTX_MAC_DINH);
        assert_eq!(a.repeat, REPEAT_MAC_DINH);
        assert_eq!(a.n_gpu_layers, None);
    }

    #[test]
    fn doc_du_tham_so() {
        let a = parse_args(&v(&[
            "--model",
            "m.gguf",
            "--n-ctx",
            "8192",
            "--repeat",
            "3",
            "--n-gpu-layers",
            "99",
        ]))
        .unwrap();
        assert_eq!((a.n_ctx, a.repeat, a.n_gpu_layers), (8192, 3, Some(99)));
    }

    #[test]
    fn tu_choi_tham_so_sai() {
        assert!(parse_args(&v(&[])).is_err());
        assert!(parse_args(&v(&["--model"])).is_err());
        assert!(parse_args(&v(&["--model", "m", "--repeat", "0"])).is_err());
        assert!(parse_args(&v(&["--model", "m", "--n-ctx", "x"])).is_err());
        assert!(parse_args(&v(&["--model", "m", "--la"])).is_err());
    }

    #[test]
    fn thong_ke_min_p50_max() {
        let s = stats(&[5.0, 1.0, 3.0]);
        assert_eq!((s.min, s.p50, s.max), (1.0, 3.0, 5.0));
        let s = stats(&[4.0, 1.0, 2.0, 3.0]);
        assert_eq!(s.p50, 2.0);
        assert_eq!(stats(&[7.0]).p50, 7.0);
    }
}
