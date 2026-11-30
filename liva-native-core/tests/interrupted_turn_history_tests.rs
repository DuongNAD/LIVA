//! N23 (R1-1): hàm thuần cắt câu trả lời về phần người dùng đã nghe.

use liva_native_core::agent::graph::{HeardReply, SpokenClause, heard_assistant_message};

#[test]
fn ham_thuan_chi_tra_phan_da_nghe() {
    let clauses = vec![
        SpokenClause::new("Ngày xưa có một cô bé,", Some(2)),
        SpokenClause::new("tên là Lọ Lem.", Some(5)),
        SpokenClause::new("Cô sống với dì ghẻ.", Some(9)),
    ];
    // Mốc đã phát = 5: hai mệnh đề đầu.
    let HeardReply {
        message,
        clauses: k,
    } = heard_assistant_message(&clauses, Some(5)).expect("k >= 1");
    assert_eq!(k, 2);
    assert_eq!(message["role"], "assistant");
    assert_eq!(message["content"], "Ngày xưa có một cô bé, tên là Lọ Lem.");
    // Nội dung không chứa chữ đánh dấu; cờ nằm ngoài tin.
    assert!(message.get("interrupted").is_none());
    // Chưa phát gì / mốc trước mệnh đề đầu: không có tin.
    assert!(heard_assistant_message(&clauses, None).is_none());
    assert!(heard_assistant_message(&clauses, Some(1)).is_none());
    // Mệnh đề chưa có seq cuối (chưa tổng hợp xong) thì không tính.
    let chua = vec![SpokenClause::new("chưa xong", None)];
    assert!(heard_assistant_message(&chua, Some(100)).is_none());
    // Mệnh đề chỉ có khoảng trắng không đếm.
    let trong = vec![SpokenClause::new("   ", Some(0))];
    assert!(heard_assistant_message(&trong, Some(0)).is_none());
}
