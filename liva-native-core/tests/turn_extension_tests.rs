//! R5-3: kéo dài lượt khi Smart Turn nói "chưa xong".
//!
//! Không cần model: VAD được giả lập bằng chuỗi `VadEvent`, Smart Turn giả lập
//! bằng `note_turn_incomplete` (đúng điểm coordinator gọi sau mỗi lần hỏi).

use liva_native_core::webrtc::session::{TurnAudioAction, TurnAudioBuffer};
use liva_native_core::webrtc::turn_taking::TURN_EXTEND_MAX_MS;
use liva_native_core::webrtc::vad::VadEvent;

const CHUNK: usize = 512; // 32 ms @ 16 kHz, đúng một khung VAD
const EXTEND_MS: u64 = 400; // khoảng chờ ngắn cho test, không phải giá trị chạy thật

fn buffer(enabled: bool) -> TurnAudioBuffer {
    let mut b = TurnAudioBuffer::new(1536);
    b.set_turn_extension(enabled, EXTEND_MS);
    b
}

fn speak(b: &mut TurnAudioBuffer, frames: usize) {
    let a = b.ingest(&vec![0.3; CHUNK], &[VadEvent::SpeechStart]);
    assert_eq!(a, vec![TurnAudioAction::Started]);
    for _ in 1..frames {
        assert!(b.ingest(&vec![0.3; CHUNK], &[]).is_empty());
    }
}

fn ended_count(actions: &[TurnAudioAction]) -> usize {
    actions
        .iter()
        .filter(|a| matches!(a, TurnAudioAction::Ended(_)))
        .count()
}

#[test]
fn incomplete_then_user_continues_yields_single_merged_turn() {
    let mut b = buffer(true);
    speak(&mut b, 10);
    b.note_turn_incomplete(true);

    // VAD báo hết lượt: không chốt, giữ lượt.
    let a = b.ingest(&vec![0.0; CHUNK], &[VadEvent::SpeechEnd]);
    assert!(a.is_empty(), "phải giữ lượt, không phát Ended: {a:?}");
    assert!(b.is_holding());

    // Im thêm một chút (dưới khoảng chờ), rồi nói tiếp: không có Started mới.
    assert!(b.ingest(&vec![0.0; CHUNK], &[]).is_empty());
    let a = b.ingest(&vec![0.3; CHUNK], &[VadEvent::SpeechStart]);
    assert!(a.is_empty(), "nói tiếp không được phát Started: {a:?}");
    assert!(!b.is_holding());
    for _ in 0..5 {
        assert!(b.ingest(&vec![0.3; CHUNK], &[]).is_empty());
    }

    // Lần này đã xong (không còn gợi ý "chưa xong"): chốt đúng một lượt gộp.
    let a = b.ingest(&vec![0.0; CHUNK], &[VadEvent::SpeechEnd]);
    assert_eq!(ended_count(&a), 1);
    let TurnAudioAction::Ended(audio) = &a[0] else {
        panic!("cần Ended");
    };
    // 10 khung đầu + SpeechEnd(1) + 1 khung im + 6 khung nói + SpeechEnd(1) = 19 khung.
    assert_eq!(audio.len(), 19 * CHUNK);
}

#[test]
fn incomplete_then_silence_ends_after_extension_window() {
    let mut b = buffer(true);
    speak(&mut b, 10);
    b.note_turn_incomplete(true);
    assert!(
        b.ingest(&vec![0.0; CHUNK], &[VadEvent::SpeechEnd])
            .is_empty()
    );

    // 400 ms = 12,5 khung 32 ms: 12 khung im vẫn giữ, khung thứ 13 chốt.
    let mut ended = Vec::new();
    for i in 1..=13 {
        let a = b.ingest(&vec![0.0; CHUNK], &[]);
        if i < 13 {
            assert!(a.is_empty(), "khung {i} chưa được chốt");
        } else {
            ended = a;
        }
    }
    assert_eq!(ended_count(&ended), 1);
    assert!(!b.is_holding());

    // Sau khi chốt, lượt mới bắt đầu bình thường.
    let a = b.ingest(&vec![0.3; CHUNK], &[VadEvent::SpeechStart]);
    assert_eq!(a, vec![TurnAudioAction::Started]);
}

#[test]
fn complete_verdict_ends_immediately_as_before() {
    let mut b = buffer(true);
    speak(&mut b, 10);
    b.note_turn_incomplete(false);
    let a = b.ingest(&vec![0.0; CHUNK], &[VadEvent::SpeechEnd]);
    assert_eq!(ended_count(&a), 1);
    assert!(!b.is_holding());
}

#[test]
fn no_model_verdict_ends_immediately() {
    // Không có model: coordinator không bao giờ gọi `note_turn_incomplete(true)`.
    let mut b = buffer(true);
    speak(&mut b, 10);
    let a = b.ingest(&vec![0.0; CHUNK], &[VadEvent::SpeechEnd]);
    assert_eq!(ended_count(&a), 1);
}

#[test]
fn disabled_flag_keeps_old_behaviour_even_when_incomplete() {
    let mut b = buffer(false);
    speak(&mut b, 10);
    b.note_turn_incomplete(true);
    let a = b.ingest(&vec![0.0; CHUNK], &[VadEvent::SpeechEnd]);
    assert_eq!(ended_count(&a), 1);
    assert!(!b.is_holding());
}

#[test]
fn hint_does_not_leak_into_next_turn() {
    let mut b = buffer(true);
    speak(&mut b, 10);
    b.note_turn_incomplete(true);
    // Người nói tiếp trước khi VAD chốt rồi kết thúc mà không hỏi lại: hint bị
    // xoá khi lượt kết thúc bằng đường khác (force_end của ImmediateCutoff).
    assert!(b.force_end().is_some());
    speak(&mut b, 10);
    let a = b.ingest(&vec![0.0; CHUNK], &[VadEvent::SpeechEnd]);
    assert_eq!(ended_count(&a), 1);
}

#[test]
fn default_extension_ceiling_is_named_and_bounded() {
    // Hằng số chưa đo: chỉ khẳng định nó có giới hạn hữu hạn và không rỗng.
    const { assert!(TURN_EXTEND_MAX_MS > 0) };
    const { assert!(TURN_EXTEND_MAX_MS <= 3000) };
}
