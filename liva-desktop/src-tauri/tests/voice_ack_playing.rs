//! Kiểm thử N23c phía vỏ desktop: `native_ipc_call` chặn `voice:ack_playing`
//! và chuyển thẳng tới `VoiceCoordinator::ack_playing`, không đi qua `handle_command_as`.

use liva_desktop_lib::{
    dispatch_voice_ack_playing, parse_voice_ack_playing_request, VoiceCoordinatorState,
    VOICE_ACK_PLAYING_COMMAND,
};
use liva_native_core::crypto::EncryptionEngine;
use liva_native_core::{db, stt, tts, AppState, VoiceCoordinator};
use serde_json::json;
use std::sync::Arc;

fn minimal_test_state() -> Arc<AppState> {
    let db = db::DatabasePool::new_in_memory().expect("in-memory database");
    let stt_manager = stt::SttManager::new("non-existent-model");
    let mock_capturer = Arc::new(liva_native_core::vision::capture::MockScreenCapturer::new(
        16,
        16,
        liva_native_core::vision::capture::PixelFormat::Rgba,
    ));

    Arc::new(AppState {
        db,
        crypto: EncryptionEngine::new("00000000000000000000000000000000"),
        stt: tokio::sync::Mutex::new(stt_manager),
        tts: tokio::sync::Mutex::new(None),
        tts_player: tts::audio::TtsAudioPlayer::new(None),
        llm: AppState::mock_llm(),
        vad: tokio::sync::Mutex::new(None),
        denoiser: tokio::sync::Mutex::new(None),
        turn_shadow: tokio::sync::Mutex::new(None),
        aec: tokio::sync::Mutex::new(None),
        mcp_server: Arc::new(liva_native_core::mcp::server::NativeMcpServer::new(
            "test_vault",
        )),
        embedder: AppState::empty_embedder(),
        vision: tokio::sync::Mutex::new(liva_native_core::vision::VisionManager::new(
            mock_capturer,
            liva_native_core::vision::VisionConfig::default(),
        )),
        active_recall: Arc::new(liva_native_core::active_recall::ActiveRecallManager::new()),
        cua: AppState::mock_cua(),
    })
}

#[test]
fn parse_voice_ack_playing_hop_le_tu_cua_so_widget() {
    assert_eq!(
        parse_voice_ack_playing_request("widget", &json!({ "turn_epoch": 0, "seq_id": 0 }))
            .expect("zero bounds"),
        (0, 0)
    );
    assert_eq!(
        parse_voice_ack_playing_request("widget", &json!({ "turn_epoch": 7, "seq_id": 42 }))
            .expect("typical values"),
        (7, 42)
    );
    assert_eq!(
        parse_voice_ack_playing_request(
            "widget",
            &json!({ "turn_epoch": u32::MAX, "seq_id": u32::MAX })
        )
        .expect("u32::MAX bounds"),
        (u32::MAX, u32::MAX)
    );
}

#[test]
fn parse_voice_ack_playing_tu_choi_cua_so_khac_widget() {
    let valid_payload = json!({ "turn_epoch": 1, "seq_id": 2 });
    for label in ["dashboard", "setup", "", "Widget", "unknown", "widget-2"] {
        let err = parse_voice_ack_playing_request(label, &valid_payload)
            .expect_err(&format!("cửa sổ '{label}' phải bị từ chối"));
        assert!(
            err.contains("widget"),
            "thông báo lỗi cho '{label}' phải nêu rõ chỉ cửa sổ widget: {err}"
        );
    }
}

#[test]
fn parse_voice_ack_playing_tu_choi_thieu_truong_sai_kieu_va_vuot_u32() {
    let invalid_cases = [
        ("null payload", json!(null)),
        ("array payload", json!([1, 2])),
        ("string payload", json!("1:2")),
        ("number payload", json!(42)),
        ("empty object", json!({})),
        ("missing seq_id", json!({ "turn_epoch": 1 })),
        ("missing turn_epoch", json!({ "seq_id": 2 })),
        (
            "turn_epoch string",
            json!({ "turn_epoch": "1", "seq_id": 2 }),
        ),
        ("seq_id string", json!({ "turn_epoch": 1, "seq_id": "2" })),
        (
            "turn_epoch float",
            json!({ "turn_epoch": 1.5, "seq_id": 2 }),
        ),
        ("seq_id float", json!({ "turn_epoch": 1, "seq_id": 2.0 })),
        (
            "turn_epoch negative",
            json!({ "turn_epoch": -1, "seq_id": 2 }),
        ),
        ("seq_id negative", json!({ "turn_epoch": 1, "seq_id": -5 })),
        (
            "turn_epoch bool",
            json!({ "turn_epoch": true, "seq_id": 2 }),
        ),
        ("seq_id null", json!({ "turn_epoch": 1, "seq_id": null })),
        (
            "turn_epoch overflow u32",
            json!({ "turn_epoch": u64::from(u32::MAX) + 1, "seq_id": 1 }),
        ),
        (
            "seq_id overflow u32",
            json!({ "turn_epoch": 1, "seq_id": u64::from(u32::MAX) + 1 }),
        ),
        (
            "u64::MAX overflow",
            json!({ "turn_epoch": u64::MAX, "seq_id": u64::MAX }),
        ),
    ];

    for (case_name, payload) in invalid_cases {
        let err = parse_voice_ack_playing_request("widget", &payload)
            .expect_err(&format!("ca '{case_name}' phải trả Err, không panic"));
        assert!(
            !err.is_empty(),
            "ca '{case_name}' phải trả thông báo lỗi rõ ràng"
        );
    }
}

#[tokio::test]
async fn dispatch_voice_ack_playing_tu_choi_khi_chua_co_coordinator_va_chuyen_duoc_khi_san_sang() {
    let empty_state = VoiceCoordinatorState(Arc::new(tokio::sync::Mutex::new(None)));

    // 1. Cửa sổ khác widget phải bị chặn trước khi chạm coordinator.
    let err_window = dispatch_voice_ack_playing(
        "dashboard",
        &json!({ "turn_epoch": 1, "seq_id": 1 }),
        &empty_state,
    )
    .await
    .expect_err("dashboard phải bị từ chối");
    assert!(err_window.contains("widget"));

    // 2. Cửa sổ widget nhưng chưa voice_subscribe -> báo VoiceCoordinator chưa sẵn sàng.
    let err_missing = dispatch_voice_ack_playing(
        "widget",
        &json!({ "turn_epoch": 1, "seq_id": 1 }),
        &empty_state,
    )
    .await
    .expect_err("coordinator None phải báo lỗi rõ");
    assert!(err_missing.contains("VoiceCoordinator"));

    // 3. Khi coordinator sẵn sàng -> chuyển thẳng tới VoiceCoordinator::ack_playing.
    let coordinator = Arc::new(
        VoiceCoordinator::new(minimal_test_state(), "n23c-ack-playing-test".to_string()).await,
    );
    let ready_state = VoiceCoordinatorState(Arc::new(tokio::sync::Mutex::new(Some(coordinator))));
    let res = dispatch_voice_ack_playing(
        "widget",
        &json!({ "turn_epoch": 5, "seq_id": 12 }),
        &ready_state,
    )
    .await
    .expect("ack_playing từ widget phải thành công");

    assert_eq!(res, json!({ "ok": true, "turn_epoch": 5, "seq_id": 12 }));
}

#[test]
fn native_ipc_call_chan_voice_ack_playing_truoc_handle_command_as() {
    assert_eq!(VOICE_ACK_PLAYING_COMMAND, "voice:ack_playing");
    let src = include_str!("../src/lib.rs");
    let fn_start = src
        .find("async fn native_ipc_call(")
        .expect("native_ipc_call phải tồn tại trong src/lib.rs");
    let fn_slice = &src[fn_start..(fn_start + 600).min(src.len())];
    let intercept_pos = fn_slice
        .find("VOICE_ACK_PLAYING_COMMAND")
        .expect("native_ipc_call phải chặn VOICE_ACK_PLAYING_COMMAND");
    let dispatch_pos = fn_slice
        .find("dispatch_voice_ack_playing(")
        .expect("native_ipc_call phải gọi dispatch_voice_ack_playing");
    let core_pos = fn_slice
        .find("handle_command_as(")
        .expect("native_ipc_call phải giữ đường handle_command_as cho lệnh khác");

    assert!(
        intercept_pos < dispatch_pos && dispatch_pos < core_pos,
        "voice:ack_playing phải được chặn và chuyển tới VoiceCoordinator trước handle_command_as"
    );
}
