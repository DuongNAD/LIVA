#![forbid(unsafe_code)]
//! Kiểm thử tích hợp `SEC-CUP-06`: `liva-sim --tls --pair` mặc định KHÔNG in PIN hay `qr_uri`
//! ra `tracing::info!` / stdout / stderr; chỉ in ra `stderr` khi truyền tường minh `--print-pin`.

use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

fn run_liva_sim_capture(extra_args: &[&str]) -> (String, String) {
    let bin = env!("CARGO_BIN_EXE_liva-sim");
    let mut child = Command::new(bin)
        .args(["--bind", "127.0.0.1:0", "--tls", "--pair"])
        .args(extra_args)
        .env("RUST_LOG", "info")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn liva-sim");

    let stdout_pipe = child.stdout.take().expect("stdout pipe");
    let stderr_pipe = child.stderr.take().expect("stderr pipe");
    let ready = Arc::new(AtomicBool::new(false));
    let ready_out = Arc::clone(&ready);
    let ready_err = Arc::clone(&ready);

    let out_thread = std::thread::spawn(move || {
        let mut s = String::new();
        let mut reader = BufReader::new(stdout_pipe);
        let mut line = String::new();
        while reader.read_line(&mut line).unwrap_or(0) > 0 {
            if line.contains("liva-sim sẵn sàng") {
                ready_out.store(true, Ordering::Release);
            }
            s.push_str(&line);
            line.clear();
        }
        s
    });
    let err_thread = std::thread::spawn(move || {
        let mut s = String::new();
        let mut reader = BufReader::new(stderr_pipe);
        let mut line = String::new();
        while reader.read_line(&mut line).unwrap_or(0) > 0 {
            if line.contains("liva-sim sẵn sàng") {
                ready_err.store(true, Ordering::Release);
            }
            s.push_str(&line);
            line.clear();
        }
        s
    });

    // Chờ liva-sim xuất log sẵn sàng (tối đa 5 giây cho runner Windows/CI chậm).
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if ready.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_millis(80));
            break;
        }
        if child.try_wait().expect("try_wait").is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    let _ = child.kill();
    let _ = child.wait();

    let stdout = out_thread.join().expect("join stdout");
    let stderr = err_thread.join().expect("join stderr");
    (stdout, stderr)
}

fn contains_six_digit_pin(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.len() < 7 {
        return false;
    }
    for w in bytes.windows(7) {
        if w[0].is_ascii_digit()
            && w[1].is_ascii_digit()
            && w[2].is_ascii_digit()
            && w[3] == b'-'
            && w[4].is_ascii_digit()
            && w[5].is_ascii_digit()
            && w[6].is_ascii_digit()
        {
            return true;
        }
    }
    false
}

#[test]
fn sec_cup_06_liva_sim_pair_hides_pin_without_flag_and_prints_with_print_pin() {
    let (stdout_default, stderr_default) = run_liva_sim_capture(&[]);
    let combined_default = format!("{stdout_default}\n{stderr_default}");
    assert!(
        combined_default.contains("liva-sim sẵn sàng")
            || combined_default.contains("cửa sổ ghép đôi SPAKE2"),
        "liva-sim phải khởi động và ghi log sẵn sàng; nhận:\n{combined_default}"
    );
    assert!(
        !combined_default.contains("pairing_code="),
        "mặc định không được in pairing_code= khi chưa bật --print-pin:\n{combined_default}"
    );
    assert!(
        !combined_default.contains("liva-pair://"),
        "mặc định không được in qr_uri khi chưa bật --print-pin:\n{combined_default}"
    );
    assert!(
        !contains_six_digit_pin(&combined_default),
        "mặc định không được rò mã PIN XXX-XXX vào log:\n{combined_default}"
    );

    let (stdout_with_flag, stderr_with_flag) = run_liva_sim_capture(&["--print-pin"]);
    assert!(
        !stdout_with_flag.contains("pairing_code="),
        "PIN không được in vào stdout tracing::info!:\n{stdout_with_flag}"
    );
    assert!(
        stderr_with_flag.contains("[DEV-SIM-ONLY]")
            && stderr_with_flag.contains("pairing_code=")
            && stderr_with_flag.contains("qr_uri=liva-pair://")
            && contains_six_digit_pin(&stderr_with_flag),
        "khi có --print-pin phải in rõ dòng [DEV-SIM-ONLY] pairing_code=... qr_uri=... ra stderr:\n{stderr_with_flag}"
    );
}
