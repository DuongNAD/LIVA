//! Kiểm thử M51 (`N2-T2`): đường chat gõ chữ tái sử dụng `state.embedder` khi phân loại độ khó.
//!
//! Khóa hành vi không cần trọng số ONNX:
//! 1. Có `embedder`: thực sự đi đường `phan_loai_do_kho_with_embedder` (gọi `embed_query_vec`
//!    và phân loại được câu trung tính ngắn sang `DoKho::Kho` theo centroid).
//! 2. Không có `embedder` (`None`): kết quả giống hệt `phan_loai_do_kho` trước đó.
//! 3. `embedder` trả lỗi: rơi về heuristic an toàn, không panic.
//! 4. `handle_chat_completion_scoped` nối dây `state.embedder` vào `phan_loai_do_kho_chat`
//!    (không còn gọi `phan_loai_do_kho(&last_user_text)` trần).

use liva_native_core::agent::graph::{ComplexityCentroids, DoKho, phan_loai_do_kho};
use liva_native_core::llm::tool_calling::ToolEmbedder;
use liva_native_core::phan_loai_do_kho_chat;
use std::sync::atomic::{AtomicUsize, Ordering};

struct SpyEmbedder {
    calls: AtomicUsize,
    target_query: &'static str,
}

impl SpyEmbedder {
    fn new(target_query: &'static str) -> Self {
        Self {
            calls: AtomicUsize::new(0),
            target_query,
        }
    }

    fn call_count(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    fn is_complex_anchor(text: &str) -> bool {
        const COMPLEX_MARKERS: &[&str] = &[
            "Phân tích kiến trúc",
            "thuật toán tìm kiếm nhị phân",
            "CI/CD",
            "deadlock",
            "Chứng minh công thức",
            "distributed consensus",
            "binary search tree",
            "zero-trust",
            "memory corruption",
            "bottleneck",
        ];
        COMPLEX_MARKERS.iter().any(|m| text.contains(m))
    }
}

impl ToolEmbedder for SpyEmbedder {
    fn embed_query_vec(&self, text: &str) -> Result<Vec<f32>, String> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let canonical = ComplexityCentroids::canonical();
        if text == self.target_query || Self::is_complex_anchor(text) {
            Ok(canonical.complex.to_vec())
        } else {
            Ok(canonical.simple.to_vec())
        }
    }

    fn embed_passage_vec(&self, text: &str) -> Result<Vec<f32>, String> {
        self.embed_query_vec(text)
    }
}

struct FailingEmbedder {
    calls: AtomicUsize,
}

impl ToolEmbedder for FailingEmbedder {
    fn embed_query_vec(&self, _text: &str) -> Result<Vec<f32>, String> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Err("simulated embedder failure".to_string())
    }

    fn embed_passage_vec(&self, text: &str) -> Result<Vec<f32>, String> {
        self.embed_query_vec(text)
    }
}

#[test]
fn n2_t2_co_embedder_thi_di_duong_embedder() {
    // Câu ngắn trung tính: heuristic thuần luôn trả DoKho::Thuong.
    let query = "nhờ xem giúp câu này một chút";
    assert_eq!(
        phan_loai_do_kho(query),
        DoKho::Thuong,
        "precondition: heuristic thuần phải phân loại câu mẫu là DoKho::Thuong"
    );

    let spy = SpyEmbedder::new(query);
    let result = phan_loai_do_kho_chat(query, Some(&spy));

    assert!(
        spy.call_count() >= 1,
        "khi có embedder, phan_loai_do_kho_chat phải gọi embed_query_vec"
    );
    assert_eq!(
        result,
        DoKho::Kho,
        "khi vector truy vấn trùng centroid phức tạp, đường embedder phải trả DoKho::Kho"
    );
}

#[test]
fn n2_t2_khong_co_embedder_giu_nguyen_ket_qua_nhu_truoc() {
    let long_prompt = "a".repeat(285);
    let cases = [
        "",
        "   ",
        "🎉",
        "Xin chào LIVA",
        "nhờ xem giúp câu này một chút",
        "Phân tích kiến trúc hệ thống và so sánh ưu nhược điểm từng bước",
        "```rust\nfn main() {}\n```",
        long_prompt.as_str(),
    ];

    for q in cases {
        assert_eq!(
            phan_loai_do_kho_chat(q, None),
            phan_loai_do_kho(q),
            "khi embedder là None, kết quả phải khớp hệt phan_loai_do_kho cho input={q:?}"
        );
    }
}

#[test]
fn n2_t2_embedder_loi_roi_ve_heuristic_khong_panic() {
    let failing = FailingEmbedder {
        calls: AtomicUsize::new(0),
    };
    let simple = "Xin chào LIVA";
    let complex = "Phân tích kiến trúc hệ thống và so sánh ưu nhược điểm từng bước";

    assert_eq!(
        phan_loai_do_kho_chat(simple, Some(&failing)),
        phan_loai_do_kho(simple)
    );
    assert_eq!(
        phan_loai_do_kho_chat(complex, Some(&failing)),
        phan_loai_do_kho(complex)
    );
    assert!(
        failing.calls.load(Ordering::SeqCst) >= 2,
        "embedder lỗi vẫn phải được thử gọi trước khi rơi về heuristic"
    );
}

#[test]
fn n2_t2_handle_chat_completion_scoped_truyen_state_embedder() {
    let src = include_str!("../src/lib.rs");
    let fn_start = src
        .find("pub async fn handle_chat_completion_scoped(")
        .expect("handle_chat_completion_scoped must exist in src/lib.rs");
    let tail = &src[fn_start..];
    // Giới hạn thân hàm tới hàm pub kế tiếp trong src/lib.rs.
    let fn_end = tail[1..]
        .find("\npub ")
        .map(|i| i + 1)
        .unwrap_or(tail.len());
    let body = &tail[..fn_end];

    assert!(
        !body.contains("phan_loai_do_kho(&"),
        "handle_chat_completion_scoped không được gọi phan_loai_do_kho(&...) trần bỏ qua state.embedder"
    );
    assert!(
        body.contains("state")
            && body.contains(".embedder")
            && (body.contains("phan_loai_do_kho_chat(")
                || body.contains("phan_loai_do_kho_with_embedder(")),
        "handle_chat_completion_scoped phải truyền state.embedder vào bộ phân loại độ khó"
    );
}
