//! Test tích hợp K27 (`BL-02`): hẹn giờ, báo thức SQLite, vòng đếm giờ nền và bền qua khởi động lại.

use liva_native_core::AppState;
use liva_native_core::commands::timer::{
    self, format_cup_timer_countdown_detail, format_cup_timer_fired_detail,
};
use liva_native_core::db::DatabasePool;
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;

fn build_state_with_db(db: DatabasePool) -> Arc<AppState> {
    let mock_capturer = Arc::new(liva_native_core::vision::capture::MockScreenCapturer::new(
        64,
        64,
        liva_native_core::vision::capture::PixelFormat::Rgba,
    ));
    Arc::new(AppState {
        db,
        crypto: liva_native_core::crypto::EncryptionEngine::new("00000000000000000000000000000000"),
        stt: tokio::sync::Mutex::new(liva_native_core::stt::SttManager::new("non-existent-model")),
        tts: tokio::sync::Mutex::new(None),
        tts_player: liva_native_core::tts::audio::TtsAudioPlayer::new(None),
        llm: AppState::mock_llm(),
        vad: tokio::sync::Mutex::new(None),
        denoiser: tokio::sync::Mutex::new(None),
        turn_shadow: tokio::sync::Mutex::new(None),
        aec: tokio::sync::Mutex::new(None),
        mcp_server: Arc::new(liva_native_core::mcp::server::NativeMcpServer::new(
            "test_vault",
        )),
        vision: tokio::sync::Mutex::new(liva_native_core::vision::VisionManager::new(
            mock_capturer,
            liva_native_core::vision::VisionConfig::default(),
        )),
        embedder: AppState::empty_embedder(),
        active_recall: Arc::new(liva_native_core::active_recall::ActiveRecallManager::new()),
        cua: AppState::mock_cua(),
    })
}

#[tokio::test]
async fn k27_ipc_dat_liet_ke_va_huy_qua_handle() {
    assert!(timer::owns("timer:set"));
    assert!(timer::owns("timer:cancel"));
    assert!(timer::owns("timer:list"));
    assert!(!timer::owns("timer:unknown"));

    let state = build_state_with_db(DatabasePool::new_in_memory().expect("in-memory db"));

    // 1. Đặt hẹn giờ bằng tên đầy đủ `timer:set`
    let set_res = timer::handle(
        state.clone(),
        "timer:set",
        json!({
            "id": "ipc_t1",
            "duration_secs": 120,
            "label": "Đun nước"
        }),
    )
    .await
    .expect("timer:set phải thành công");
    assert_eq!(set_res["success"], true);
    assert_eq!(set_res["timer"]["id"], "ipc_t1");
    assert_eq!(set_res["timer"]["kind"], "timer");
    assert_eq!(set_res["timer"]["label"], "Đun nước");
    assert_eq!(set_res["timer"]["status"], "active");

    // 2. Liệt kê qua `timer:list`
    let list_res = timer::handle(state.clone(), "timer:list", json!({}))
        .await
        .expect("timer:list phải thành công");
    assert_eq!(list_res["count"], 1);
    assert_eq!(list_res["timers"][0]["id"], "ipc_t1");

    // 3. Huỷ qua động từ ngắn `cancel` (tương thích cả 2 kiểu định tuyến của lib.rs)
    let cancel_res = timer::handle(state.clone(), "cancel", json!({ "id": "ipc_t1" }))
        .await
        .expect("cancel phải thành công");
    assert_eq!(cancel_res["success"], true);
    assert_eq!(cancel_res["cancelled"], true);

    // 4. Sau huỷ: danh sách active trống, nhưng include_inactive vẫn thấy bản ghi cancelled
    let after = timer::handle(state.clone(), "timer:list", json!({}))
        .await
        .expect("list active");
    assert_eq!(after["count"], 0);

    let history = timer::handle(
        state.clone(),
        "timer:list",
        json!({ "include_inactive": true }),
    )
    .await
    .expect("list include_inactive");
    assert_eq!(history["count"], 1);
    assert_eq!(history["timers"][0]["status"], "cancelled");

    // 5. Lệnh lạ phải trả lỗi
    assert!(
        timer::handle(state, "timer:drop_all", json!({}))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn k27_vong_dem_gio_nen_phat_su_kien_khi_het_gio() {
    let state = build_state_with_db(DatabasePool::new_in_memory().expect("in-memory db"));
    let mut rx = timer::subscribe_timer_events();

    // Đặt hẹn giờ 120 ms trong tương lai; chạy vòng nền với tick 200 ms (bật tạm env dưới khoá)
    let created = timer::handle(
        state.clone(),
        "timer:set",
        json!({
            "id": "loop_fire_1",
            "duration_ms": 120,
            "label": "Xong việc nhỏ"
        }),
    )
    .await
    .expect("set short timer");
    assert_eq!(created["timer"]["id"], "loop_fire_1");

    let handle = {
        let _guard = crate::common::TEST_ENV_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let prev = std::env::var(timer::TIMER_TICK_MS_ENV).ok();
        // SAFETY: được bảo vệ bởi `TEST_ENV_LOCK`, chỉ đổi trong thân khởi tạo task.
        unsafe {
            std::env::set_var(timer::TIMER_TICK_MS_ENV, "200");
        }
        let h = timer::spawn_timer_loop(state.clone());
        // SAFETY: khôi phục biến môi trường ngay trong cùng lock guard.
        unsafe {
            match prev {
                Some(v) => std::env::set_var(timer::TIMER_TICK_MS_ENV, v),
                None => std::env::remove_var(timer::TIMER_TICK_MS_ENV),
            }
        }
        h
    };

    let fired_ev = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            match rx.recv().await {
                Ok(ev) if ev.id == "loop_fire_1" => return ev,
                Ok(_) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(e) => panic!("timer event channel closed: {e}"),
            }
        }
    })
    .await
    .expect("vòng đếm giờ nền phải phát sự kiện trong 3 giây");

    handle.abort();

    assert_eq!(fired_ev.id, "loop_fire_1");
    assert_eq!(fired_ev.kind, "timer");
    assert_eq!(fired_ev.label, "Xong việc nhỏ");
    assert_eq!(
        fired_ev.cup_detail,
        format_cup_timer_fired_detail("loop_fire_1", "timer", "Xong việc nhỏ")
    );
    assert_eq!(
        format_cup_timer_countdown_detail("loop_fire_1", 65_000, "Xong việc nhỏ"),
        "timer_countdown:loop_fire_1|65000|Xong việc nhỏ"
    );

    // Sau khi đã nổ, danh sách active không còn hẹn giờ này
    let active = timer::handle(state, "timer:list", json!({}))
        .await
        .expect("list after fire");
    assert_eq!(active["count"], 0);
}

#[tokio::test]
async fn k27_bao_thuc_ton_tai_sau_khoi_dong_lai_qua_handle_db_tam() {
    let dir = tempfile::tempdir().expect("tempdir");
    let db_path = dir.path().join("k27_alarm_handle_restart.sqlite");
    let db_path_str = db_path.to_string_lossy().to_string();
    let target_fire_ms = timer::now_ms() + 600_000;

    // Lần khởi động 1: đặt báo thức qua IPC handler rồi giải phóng hoàn toàn AppState + DB
    {
        let db1 = DatabasePool::new(&db_path_str).expect("open db1");
        let state1 = build_state_with_db(db1.clone());
        let res = timer::handle(
            state1,
            "timer:set",
            json!({
                "id": "alarm_reboot_42",
                "fire_at_ms": target_fire_ms,
                "label": "Uống nước"
            }),
        )
        .await
        .expect("set alarm in session 1");
        assert_eq!(res["timer"]["kind"], "alarm");
        db1.flush().await.expect("flush session 1");
    }

    // Lần khởi động 2: dựng AppState mới từ đúng file SQLite cũ
    {
        let db2 = DatabasePool::new(&db_path_str).expect("reopen db2");
        let state2 = build_state_with_db(db2.clone());
        let listed = timer::handle(state2, "timer:list", json!({}))
            .await
            .expect("list after restart");
        assert_eq!(listed["count"], 1);
        assert_eq!(listed["timers"][0]["id"], "alarm_reboot_42");
        assert_eq!(listed["timers"][0]["kind"], "alarm");
        assert_eq!(listed["timers"][0]["label"], "Uống nước");
        assert_eq!(listed["timers"][0]["fire_at_ms"], target_fire_ms);

        // Quá hạn sau khởi động lại vẫn nổ đúng 1 lần
        let events = timer::tick_due_timers(&db2, target_fire_ms)
            .await
            .expect("tick persisted alarm");
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].id, "alarm_reboot_42");
    }
}
