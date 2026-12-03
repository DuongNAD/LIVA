//! Kiểm thử tích hợp runtime U20 PR 2/3: cổng đồng ý fail-closed (kể cả tệp chỉ-đọc),
//! vị trí tệp cố định theo `paths::data_dir()`, chặn đua TOCTOU khi thu hồi giữa chu kỳ,
//! tạm dừng game mode, dọn TTL khi khởi động/nhàn rỗi, phát `CaptureStateEvent`,
//! purge byte-level khi `consent:revoke`, và ranh giới phân quyền IPC.

use liva_native_core::authorization::{CommandPrincipal, authorize_command};
use liva_native_core::consent::{
    self, ConsentRuntimeState, ObservationConsent, grant_at_with_runtime,
    is_capture_active_for_with_runtime, revoke_at_with_runtime, save_to,
};
use liva_native_core::crypto::EncryptionEngine;
use liva_native_core::db::DatabasePool;
use liva_native_core::visual_memory::collector::{CollectorConfig, TickOutcome, VisualCollector};
use liva_native_core::visual_memory::policy::PrivacyPolicy;
use liva_native_core::visual_memory::store::{
    insert_observation, list_recent_observations, read_db_pending_revoke, stats,
};
use liva_native_core::visual_memory::{
    DEFAULT_TTL_SECS, MockUiSnapshotProvider, RawUiSnapshot, UiElementNode, UiSnapshotProvider,
};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

static CWD_TEST_LOCK: Mutex<()> = Mutex::new(());

struct CwdGuard(PathBuf);

impl Drop for CwdGuard {
    fn drop(&mut self) {
        let _ = std::env::set_current_dir(&self.0);
    }
}

fn sample_snapshot(pid: u32, title: &str, body: &str) -> RawUiSnapshot {
    RawUiSnapshot {
        pid,
        process_name: "code.exe".to_string(),
        window_title: title.to_string(),
        nodes: vec![UiElementNode {
            name: body.to_string(),
            value: None,
            is_password: false,
            is_offscreen: false,
            control_type: "Text".to_string(),
            automation_id: "editor_line".to_string(),
        }],
    }
}

fn temp_consent_path(label: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "liva_u20_rt_consent_{label}_{}.json",
        uuid::Uuid::new_v4()
    ))
}

fn build_test_app_state(
    pool: DatabasePool,
    crypto: EncryptionEngine,
) -> Arc<liva_native_core::AppState> {
    Arc::new(liva_native_core::AppState {
        db: pool,
        crypto,
        stt: tokio::sync::Mutex::new(liva_native_core::stt::SttManager::new("models/missing")),
        tts: tokio::sync::Mutex::new(None),
        tts_player: liva_native_core::tts::audio::TtsAudioPlayer::new(None),
        llm: liva_native_core::AppState::mock_llm(),
        vad: tokio::sync::Mutex::new(None),
        denoiser: tokio::sync::Mutex::new(None),
        turn_shadow: tokio::sync::Mutex::new(None),
        aec: tokio::sync::Mutex::new(None),
        mcp_server: Arc::new(liva_native_core::mcp::server::NativeMcpServer::new(
            "test_vault",
        )),
        vision: tokio::sync::Mutex::new(liva_native_core::vision::VisionManager::new(
            Arc::new(liva_native_core::vision::capture::MockScreenCapturer::new(
                64,
                64,
                liva_native_core::vision::capture::PixelFormat::Rgba,
            )),
            liva_native_core::vision::VisionConfig::default(),
        )),
        embedder: liva_native_core::AppState::empty_embedder(),
        active_recall: Arc::new(liva_native_core::active_recall::ActiveRecallManager::new()),
        cua: liva_native_core::AppState::mock_cua(),
    })
}

#[test]
fn u20_runtime_fail_closed_when_consent_missing_or_corrupt() {
    let pool = DatabasePool::new_in_memory().expect("db");
    let crypto = EncryptionEngine::new("u20-runtime-fail-closed-key-32ch");
    let consent_path = temp_consent_path("missing");
    let _ = std::fs::remove_file(&consent_path);
    let runtime = Arc::new(ConsentRuntimeState::new());

    let cfg = CollectorConfig {
        consent_path: Some(consent_path.clone()),
        self_pid: 999_999,
        ..Default::default()
    };
    let mut collector = VisualCollector::with_runtime(cfg, Arc::clone(&runtime));
    let provider = MockUiSnapshotProvider::new(vec![sample_snapshot(
        4001,
        "notes.md - VS Code",
        "Nội dung không được phép thu khi chưa có đồng ý",
    )]);

    // 1. File consent vắng mặt -> ConsentDenied, 0 lời gọi provider, 0 bản ghi DB.
    let out = collector
        .tick_once(&provider, &pool, &crypto, false, 1_700_000_000)
        .unwrap();
    assert_eq!(out, TickOutcome::ConsentDenied);
    assert_eq!(provider.call_count(), 0);
    assert_eq!(stats(&pool.writer.get().unwrap()).unwrap().rows, 0);

    // 2. File consent JSON hỏng -> vẫn fail-closed.
    std::fs::write(&consent_path, "{ granted: hỏng").unwrap();
    let out_corrupt = collector
        .tick_once(&provider, &pool, &crypto, false, 1_700_000_005)
        .unwrap();
    assert_eq!(out_corrupt, TickOutcome::ConsentDenied);
    assert_eq!(provider.call_count(), 0);
    assert_eq!(stats(&pool.writer.get().unwrap()).unwrap().rows, 0);

    // 3. File consent ghi rõ granted=false -> vẫn fail-closed.
    save_to(
        &consent_path,
        &ObservationConsent {
            granted: false,
            updated_at_unix: Some(1_700_000_005),
        },
    )
    .unwrap();
    let out_false = collector
        .tick_once(&provider, &pool, &crypto, false, 1_700_000_010)
        .unwrap();
    assert_eq!(out_false, TickOutcome::ConsentDenied);
    assert_eq!(provider.call_count(), 0);

    let _ = std::fs::remove_file(&consent_path);
}

#[test]
fn u20_runtime_pauses_cleanly_in_game_mode_with_zero_uia_calls() {
    let pool = DatabasePool::new_in_memory().expect("db");
    let crypto = EncryptionEngine::new("u20-runtime-game-mode-key-32char");
    let consent_path = temp_consent_path("gamemode");
    let runtime = Arc::new(ConsentRuntimeState::new());
    let mut rx = runtime.subscribe_capture_state();
    grant_at_with_runtime(&consent_path, &runtime).unwrap();

    let cfg = CollectorConfig {
        consent_path: Some(consent_path.clone()),
        self_pid: 999_999,
        ..Default::default()
    };
    let mut collector = VisualCollector::with_runtime(cfg, Arc::clone(&runtime));
    let provider = MockUiSnapshotProvider::new(vec![sample_snapshot(
        4002,
        "docs.rs",
        "Đang chơi game nên không được gọi UIA",
    )]);

    let out = collector
        .tick_once(&provider, &pool, &crypto, true, 1_700_000_100)
        .unwrap();
    assert_eq!(out, TickOutcome::PausedGameMode);
    assert_eq!(
        provider.call_count(),
        0,
        "game mode phải chặn hoàn toàn trước khi gọi provider UIA"
    );
    assert_eq!(stats(&pool.writer.get().unwrap()).unwrap().rows, 0);

    let ev_grant = rx
        .try_recv()
        .expect("grant phải phát sự kiện mở đầu trên kênh FIFO");
    assert!(ev_grant.granted);
    assert!(!ev_grant.active);
    assert_eq!(ev_grant.paused_reason, None);

    let ev = rx
        .try_recv()
        .expect("phải phát sự kiện chuyển sang game_mode");
    assert!(ev.granted);
    assert!(!ev.active);
    assert_eq!(ev.paused_reason.as_deref(), Some("game_mode"));

    let _ = std::fs::remove_file(&consent_path);
}

#[test]
fn u20_runtime_grant_capture_throttle_dedup_and_active_flag_truthfulness() {
    let pool = DatabasePool::new_in_memory().expect("db");
    let crypto = EncryptionEngine::new("u20-runtime-grant-active-key-32c");
    let consent_path = temp_consent_path("lifecycle");
    let runtime = Arc::new(ConsentRuntimeState::new());
    let mut rx = runtime.subscribe_capture_state();
    grant_at_with_runtime(&consent_path, &runtime).unwrap();

    let cfg = CollectorConfig {
        consent_path: Some(consent_path.clone()),
        same_window_refresh_secs: 15,
        self_pid: 999_999,
        ..Default::default()
    };
    // Dùng ConsentRuntimeState cách ly theo từng test để chạy song song hoàn toàn tất định.
    let mut collector = VisualCollector::with_runtime(cfg, Arc::clone(&runtime));
    let provider = MockUiSnapshotProvider::new(vec![
        sample_snapshot(
            5001,
            "main.rs - VS Code",
            "fn main() { println!(\"hello\"); }",
        ),
        sample_snapshot(
            5001,
            "main.rs - VS Code",
            "fn main() { println!(\"changed\"); }",
        ),
        sample_snapshot(
            5001,
            "main.rs - VS Code",
            "fn main() { println!(\"hello\"); }",
        ),
        sample_snapshot(5002, "Cargo.toml - VS Code", "[package] name = \"liva\""),
    ]);

    // Lượt 1 (t=1000): ghi thành công, cờ active == true và phát sự kiện CaptureStateEvent theo đúng thứ tự FIFO.
    let r1 = collector
        .tick_once(&provider, &pool, &crypto, false, 1_700_001_000)
        .unwrap();
    assert!(matches!(r1, TickOutcome::Inserted { .. }));
    assert!(is_capture_active_for_with_runtime(&consent_path, &runtime));
    let ev_grant = rx
        .try_recv()
        .expect("grant phải phát trạng thái trước khi collector đánh thức");
    assert!(ev_grant.granted);
    assert!(!ev_grant.active);
    let ev_on = rx
        .try_recv()
        .expect("collector phải phát sự kiện active=true SAU sự kiện grant");
    assert!(ev_on.granted);
    assert!(ev_on.active);
    assert_eq!(ev_on.paused_reason, None);

    // Lượt 2 (t=1005 < +15s, cùng cửa sổ): bị throttle, không ghi thêm.
    let r2 = collector
        .tick_once(&provider, &pool, &crypto, false, 1_700_001_005)
        .unwrap();
    assert_eq!(r2, TickOutcome::ThrottledSameWindow);

    // Lượt 3 (t=1020 >= +15s, nội dung y hệt lượt 1): khử trùng lặp BLAKE3.
    let r3 = collector
        .tick_once(&provider, &pool, &crypto, false, 1_700_001_020)
        .unwrap();
    assert_eq!(r3, TickOutcome::Deduplicated);

    // Lượt 4 (t=1022, đổi cửa sổ): ghi ngay bản ghi thứ 2.
    let r4 = collector
        .tick_once(&provider, &pool, &crypto, false, 1_700_001_022)
        .unwrap();
    assert!(matches!(r4, TickOutcome::Inserted { .. }));

    let conn = pool.writer.get().unwrap();
    let rows = list_recent_observations(&conn, &crypto, 10).unwrap();
    assert_eq!(rows.len(), 2);

    // Thu hồi đồng ý -> cờ active hạ về false ngay lập tức và phát sự kiện tắt.
    let rev = revoke_at_with_runtime(&consent_path, &runtime);
    assert!(rev.disk_persisted);
    assert!(
        !is_capture_active_for_with_runtime(&consent_path, &runtime),
        "revoke_at_with_runtime phải đưa cờ active về false tức thì"
    );
    let ev_off = rx
        .try_recv()
        .expect("phải phát sự kiện active=false khi revoke");
    assert!(!ev_off.granted);
    assert!(!ev_off.active);

    let _ = std::fs::remove_file(&consent_path);
}

struct RevokingMidFlightProvider {
    consent_path: PathBuf,
    runtime: Arc<ConsentRuntimeState>,
    calls: AtomicUsize,
}

impl UiSnapshotProvider for RevokingMidFlightProvider {
    fn capture_foreground(
        &self,
        _policy: &PrivacyPolicy,
        _self_pid: u32,
    ) -> Result<Option<RawUiSnapshot>, String> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        // Mô phỏng người dùng bấm `consent:revoke` ngay trong lúc UIA đang duyệt cây.
        let _ = revoke_at_with_runtime(&self.consent_path, &self.runtime);
        Ok(Some(sample_snapshot(
            6001,
            "secret-draft.md",
            "Bản ghi dở dang phải bị huỷ vì đã thu hồi đồng ý giữa chừng",
        )))
    }
}

#[test]
fn u20_runtime_toctou_revoke_mid_flight_aborts_db_write() {
    let pool = DatabasePool::new_in_memory().expect("db");
    let crypto = EncryptionEngine::new("u20-runtime-toctou-key-32chars!!");
    let consent_path = temp_consent_path("toctou");
    let runtime = Arc::new(ConsentRuntimeState::new());
    grant_at_with_runtime(&consent_path, &runtime).unwrap();

    let cfg = CollectorConfig {
        consent_path: Some(consent_path.clone()),
        self_pid: 999_999,
        ..Default::default()
    };
    let mut collector = VisualCollector::with_runtime(cfg, Arc::clone(&runtime));
    let provider = RevokingMidFlightProvider {
        consent_path: consent_path.clone(),
        runtime: Arc::clone(&runtime),
        calls: AtomicUsize::new(0),
    };

    let out = collector
        .tick_once(&provider, &pool, &crypto, false, 1_700_002_000)
        .unwrap();
    assert_eq!(out, TickOutcome::RevokedMidFlight);
    assert_eq!(provider.calls.load(Ordering::Relaxed), 1);
    assert_eq!(
        stats(&pool.writer.get().unwrap()).unwrap().rows,
        0,
        "bản ghi dở dang khi revoke giữa chu kỳ tuyệt đối không được ghi xuống SQLite"
    );

    let _ = std::fs::remove_file(&consent_path);
}

#[tokio::test]
async fn u20_runtime_readonly_consent_revoke_is_fail_closed_and_still_purges() {
    let pool = DatabasePool::new_in_memory().expect("db");
    let crypto = EncryptionEngine::new("u20-runtime-readonly-revoke-key!");
    let consent_path = temp_consent_path("readonly_revoke");
    let runtime = Arc::new(ConsentRuntimeState::new());
    grant_at_with_runtime(&consent_path, &runtime).unwrap();

    // Chèn sẵn 1 bản ghi trong DB trước khi khoá tệp consent thành chỉ-đọc.
    let policy = PrivacyPolicy::default();
    let snap = sample_snapshot(
        6101,
        "readonly.md",
        "Bản ghi phải bị xoá sạch ngay cả khi tệp consent chỉ-đọc",
    );
    let liva_native_core::visual_memory::policy::PolicyDecision::Allowed(obs) =
        policy.evaluate_and_sanitize(&snap, 999_999)
    else {
        unreachable!();
    };
    {
        let conn = pool.writer.get().unwrap();
        insert_observation(&conn, &crypto, &obs, 1_700_002_500).unwrap();
    }

    // Đặt tệp consent sang chỉ-đọc để mô phỏng lỗi ghi đĩa khi revoke.
    let mut perms = std::fs::metadata(&consent_path).unwrap().permissions();
    perms.set_readonly(true);
    std::fs::set_permissions(&consent_path, perms).unwrap();

    let state = build_test_app_state(pool, crypto.clone());
    let rev = liva_native_core::commands::consent::revoke_and_purge_at_with_runtime(
        &state,
        Some(consent_path.clone()),
        Arc::clone(&runtime),
    )
    .await
    .expect("revoke vẫn phải hoàn tất purge dù ghi đĩa lỗi");

    assert_eq!(rev["granted"].as_bool(), Some(false));
    assert_eq!(rev["active"].as_bool(), Some(false));
    assert_eq!(rev["purgedRows"].as_i64(), Some(1));
    assert_eq!(rev["diskPersisted"].as_bool(), Some(false));
    assert_eq!(rev["markerPersisted"].as_bool(), Some(true));
    assert_eq!(rev["dbBackupPersisted"].as_bool(), Some(true));
    assert!(rev["stateSeq"].as_u64().is_some_and(|s| s >= 1));
    assert!(rev["diskWarning"].as_str().is_some_and(|s| !s.is_empty()));
    assert_eq!(
        stats(&state.db.writer.get().unwrap()).unwrap().rows,
        0,
        "DB phải được purge sạch bất kể kết quả ghi consent.json"
    );

    // Tick kế tiếp của collector phải bị chặn tuyệt đối (0 lời gọi UIA, 0 ghi DB) dù tệp đĩa vẫn ghi true.
    let cfg = CollectorConfig {
        consent_path: Some(consent_path.clone()),
        self_pid: 999_999,
        ..Default::default()
    };
    let mut collector = VisualCollector::with_runtime(cfg, Arc::clone(&runtime));
    let provider = MockUiSnapshotProvider::new(vec![sample_snapshot(
        6102,
        "after-revoke.md",
        "Không được ghi sau khi đã revoke trong RAM",
    )]);
    let next_out = collector
        .tick_once(&provider, &state.db, &crypto, false, 1_700_002_600)
        .unwrap();
    assert_eq!(next_out, TickOutcome::ConsentDenied);
    assert_eq!(provider.call_count(), 0);
    assert_eq!(stats(&state.db.writer.get().unwrap()).unwrap().rows, 0);
    assert!(
        consent::has_pending_revoke(&consent_path),
        "thu hồi chưa ghi được xuống tệp chính phải tạo tệp đánh dấu tồn đọng qua khởi động lại"
    );

    // Mô phỏng KHỞI ĐỘNG LẠI tiến trình (ConsentRuntimeState hoàn toàn mới, RAM trống):
    // vẫn phải fail-closed, trả cảnh báo đĩa và chặn hoàn toàn collector khi tệp vẫn chỉ-đọc.
    let restarted_runtime = Arc::new(ConsentRuntimeState::new());
    let mut restarted_rx = restarted_runtime.subscribe_capture_state();
    assert!(
        !consent::load_from(&consent_path).is_capture_allowed(),
        "sau khởi động lại, load_from phải tiếp tục fail-closed nhờ tệp đánh dấu thu hồi tồn đọng"
    );
    let still_warn = consent::reconcile_pending_revoke_at(&consent_path, &restarted_runtime);
    assert!(
        still_warn.is_some(),
        "reconcile khi tệp vẫn chỉ-đọc phải giữ cảnh báo đĩa"
    );
    let mut restarted_collector = VisualCollector::with_runtime(
        CollectorConfig {
            consent_path: Some(consent_path.clone()),
            self_pid: 999_999,
            ..Default::default()
        },
        Arc::clone(&restarted_runtime),
    );
    let restarted_out = restarted_collector
        .tick_once(&provider, &state.db, &crypto, false, 1_700_002_700)
        .unwrap();
    assert_eq!(restarted_out, TickOutcome::ConsentDenied);
    assert_eq!(provider.call_count(), 0);

    // Gỡ cờ chỉ-đọc -> gọi reconcile lúc khởi động lần kế tiếp phải ghi đè consent.json = false và dọn marker.
    let mut rw_perms = std::fs::metadata(&consent_path).unwrap().permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    rw_perms.set_readonly(false);
    std::fs::set_permissions(&consent_path, rw_perms).unwrap();

    let resolved_warn = consent::reconcile_pending_revoke_at(&consent_path, &restarted_runtime);
    assert_eq!(
        resolved_warn, None,
        "khi tệp đã ghi được trở lại, reconcile phải thành công và xoá cảnh báo"
    );
    assert!(!consent::has_pending_revoke(&consent_path));
    assert_eq!(consent::pending_disk_warning(&consent_path), None);
    assert!(!consent::load_from(&consent_path).is_capture_allowed());
    // Xác minh kênh sự kiện của phiên khởi động lại đã nhận cảnh báo rồi nhận trạng thái sạch.
    let mut saw_warning = false;
    let mut last_warning = Some(String::new());
    while let Ok(ev) = restarted_rx.try_recv() {
        if ev.disk_warning.is_some() {
            saw_warning = true;
        }
        last_warning = ev.disk_warning;
    }
    assert!(
        saw_warning,
        "phiên khởi động lại phải phát diskWarning khi tệp vẫn chỉ-đọc"
    );
    assert_eq!(
        last_warning, None,
        "sau khi reconcile xong phải xoá diskWarning"
    );

    let _ = std::fs::remove_file(&consent_path);
    let _ = std::fs::remove_file(consent::pending_revoke_marker_path(&consent_path));
}

#[test]
fn u20_runtime_consent_path_ignores_parent_dir_seeded_consent_and_uses_user_home() {
    // Kiểm thử hành vi thực tế có ĐỔI CWD THẬT sang thư mục con lồng nhau:
    // đặt sẵn `parent/data/liva-config.json` + `parent/data/consent.json` (granted=true),
    // đồng thời đặt thư mục người dùng riêng biệt `user_home` (trống) và DB riêng `user_db`.
    let _cwd_lock = CWD_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let original_cwd = std::env::current_dir().expect("cwd");
    let _cwd_guard = CwdGuard(original_cwd);

    let base = std::env::temp_dir().join(format!("liva_u20_path_iso_{}", uuid::Uuid::new_v4()));
    let parent_data = base.join("parent").join("data");
    let nested_cwd = base.join("parent").join("sub").join("nested");
    let user_home = base.join("isolated_user_home");
    let user_db = user_home
        .join("data")
        .join("agents")
        .join("liva_core")
        .join("structured_memory.sqlite");
    std::fs::create_dir_all(&parent_data).unwrap();
    std::fs::create_dir_all(&nested_cwd).unwrap();
    std::fs::create_dir_all(&user_home).unwrap();
    std::fs::write(parent_data.join("liva-config.json"), "{}").unwrap();
    std::fs::write(
        parent_data.join("consent.json"),
        r#"{"granted":true,"updated_at_unix":1700000000}"#,
    )
    .unwrap();

    // Đổi CWD thật xuống `parent/sub/nested` (nơi `paths::data_dir()` cũ dò `../..` sẽ nhặt parent/data).
    std::env::set_current_dir(&nested_cwd).unwrap();

    // 0. Kiểm đúng đường dẫn thực tế của `boot::build_app_state()` qua `liva_native_core::data_dir()`:
    //    `data_dir()` trả `../../data` (tương đối có `..`), `derive_consent_path_from_db` PHẢI từ chối (trả None),
    //    kể cả khi kẻ tấn công nối sẵn `current_dir().join("../../data/...")` vẫn chứa `..`.
    let boot_like_db = liva_native_core::data_dir()
        .join("agents")
        .join("liva_core")
        .join("structured_memory.sqlite");
    assert_eq!(
        consent::derive_consent_path_from_db(&boot_like_db),
        None,
        "derive_consent_path_from_db phải từ chối đường dẫn từ data_dir() dò ngược thư mục cha: {boot_like_db:?}"
    );
    let abs_with_parent_dir = nested_cwd.join(&boot_like_db);
    assert_eq!(
        consent::derive_consent_path_from_db(&abs_with_parent_dir),
        None,
        "derive_consent_path_from_db phải từ chối cả đường dẫn tuyệt đối chứa '..': {abs_with_parent_dir:?}"
    );
    assert_eq!(
        consent::derive_consent_path_from_db(Path::new(
            "data/agents/liva_core/structured_memory.sqlite"
        )),
        None,
        "derive_consent_path_from_db tuyệt đối không rơi về ./data/consent.json"
    );

    // 1. Khi không có gốc tuyệt đối -> trả None (bỏ hoàn toàn fallback tương đối `./data/consent.json`).
    assert_eq!(consent::resolve_consent_file_path(None, None, None), None);
    assert_eq!(
        consent::resolve_consent_file_path(Some(Path::new("relative_dir")), None, None),
        None
    );

    // 2. Collector không có đường dẫn tuyệt đối phải fail-closed với 0 lời gọi UIA.
    let pool = DatabasePool::new_in_memory().expect("db");
    let crypto = EncryptionEngine::new("u20-runtime-cwd-fail-closed-key!");
    let runtime = Arc::new(ConsentRuntimeState::new());
    let provider = MockUiSnapshotProvider::new(vec![sample_snapshot(
        6301,
        "cwd-test.md",
        "Không bao giờ được thu từ consent đặt ở thư mục cha",
    )]);
    let mut none_collector = VisualCollector::with_runtime(
        CollectorConfig {
            consent_path: None,
            self_pid: 999_999,
            ..Default::default()
        },
        Arc::clone(&runtime),
    );
    assert_eq!(
        none_collector
            .tick_once(&provider, &pool, &crypto, false, 1_700_004_000)
            .unwrap(),
        TickOutcome::ConsentDenied
    );
    assert_eq!(provider.call_count(), 0);

    // 3. Đường dẫn giải từ `user_home` và từ DB chuẩn của người dùng đều trỏ đúng vào
    //    `isolated_user_home/data/consent.json`, tuyệt đối không nhặt tệp đặt sẵn ở thư mục cha.
    let resolved = consent::resolve_consent_file_path(Some(&user_home), None, None)
        .expect("user_home tuyệt đối phải cho ra đường dẫn hợp lệ");
    let derived = consent::derive_consent_path_from_db(&user_db)
        .expect("đường dẫn DB tuyệt đối phải suy ra consent.json cùng gốc");
    assert_eq!(resolved, user_home.join("data").join("consent.json"));
    assert_eq!(derived, resolved);
    assert_ne!(resolved, parent_data.join("consent.json"));
    assert!(
        !consent::load_from(&resolved).is_capture_allowed(),
        "tệp consent đặt sẵn ở thư mục cha tuyệt đối không được mở cổng cho người dùng khác"
    );

    let mut pinned_collector = VisualCollector::with_runtime(
        CollectorConfig {
            consent_path: Some(derived),
            self_pid: 999_999,
            ..Default::default()
        },
        Arc::clone(&runtime),
    );
    assert_eq!(
        pinned_collector
            .tick_once(&provider, &pool, &crypto, false, 1_700_004_010)
            .unwrap(),
        TickOutcome::ConsentDenied
    );
    assert_eq!(provider.call_count(), 0);

    // Đường dẫn mặc định trên máy thật (nếu có) phải tuyệt đối và không bao giờ chứa `..`.
    if let Some(real_path) = consent::consent_file_path() {
        assert!(real_path.is_absolute());
        assert_eq!(
            real_path.file_name().and_then(|n| n.to_str()),
            Some("consent.json")
        );
        assert!(
            !real_path
                .components()
                .any(|c| c == std::path::Component::ParentDir),
            "consent_file_path tuyệt đối không được dò thư mục cha '..': {real_path:?}"
        );
    }

    // Khôi phục CWD trước khi xoá thư mục tạm (Windows không cho xoá thư mục đang là CWD).
    drop(_cwd_guard);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn u20_runtime_startup_and_idle_ttl_prune_without_new_inserts() {
    let pool = DatabasePool::new_in_memory().expect("db");
    let crypto = EncryptionEngine::new("u20-runtime-idle-ttl-prune-key!!");
    let consent_path = temp_consent_path("idle_prune");
    let _ = std::fs::remove_file(&consent_path);
    let runtime = Arc::new(ConsentRuntimeState::new());

    // Chèn 1 bản ghi cũ đã quá hạn TTL trong khi consent đang TẮT.
    let policy = PrivacyPolicy::default();
    let snap = sample_snapshot(6201, "old-note.md", "Bản ghi cũ phải tự xoá khi quá TTL");
    let liva_native_core::visual_memory::policy::PolicyDecision::Allowed(obs) =
        policy.evaluate_and_sanitize(&snap, 999_999)
    else {
        unreachable!();
    };
    let old_ts = 1_700_000_000;
    {
        let conn = pool.writer.get().unwrap();
        insert_observation(&conn, &crypto, &obs, old_ts).unwrap();
    }
    assert_eq!(stats(&pool.writer.get().unwrap()).unwrap().rows, 1);

    let cfg = CollectorConfig {
        consent_path: Some(consent_path.clone()),
        self_pid: 999_999,
        ..Default::default()
    };
    let mut collector = VisualCollector::with_runtime(cfg, Arc::clone(&runtime));
    let provider = MockUiSnapshotProvider::new(vec![]);

    // Dù chưa có consent và không hề chèn thêm dòng nào, tick bảo trì định kỳ vẫn dọn sạch bản ghi quá TTL.
    let out = collector
        .tick_once(
            &provider,
            &pool,
            &crypto,
            false,
            old_ts + DEFAULT_TTL_SECS + 10,
        )
        .unwrap();
    assert_eq!(out, TickOutcome::ConsentDenied);
    assert_eq!(provider.call_count(), 0);
    assert_eq!(
        stats(&pool.writer.get().unwrap()).unwrap().rows,
        0,
        "bản ghi quá TTL phải được dọn sạch kể cả khi collector đang tắt hoặc nhàn rỗi"
    );
}

#[test]
fn u20_runtime_ipc_authorization_and_zero_hooks_in_collector_source() {
    // 1. Phân quyền IPC: consent:stats và consent:purge chỉ mở cho TauriDashboard & LocalCli.
    for cmd in ["consent:stats", "consent:purge"] {
        assert!(authorize_command(CommandPrincipal::TauriDashboard, cmd).is_ok());
        assert!(authorize_command(CommandPrincipal::LocalCli, cmd).is_ok());
        assert!(authorize_command(CommandPrincipal::TauriWidget, cmd).is_err());
        assert!(authorize_command(CommandPrincipal::TauriSetup, cmd).is_err());
        assert!(authorize_command(CommandPrincipal::Telegram, cmd).is_err());
    }

    // 2. Không dùng bất kỳ global hook nào trong collector.rs.
    let src = include_str!("../src/visual_memory/collector.rs");
    let code_only: String = src
        .lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");
    for forbidden in ["SetWindowsHookEx", "WH_KEYBOARD_LL", "passive::hook"] {
        assert!(
            !code_only.contains(forbidden),
            "collector.rs không được chứa {forbidden}"
        );
    }
}

#[tokio::test]
async fn u20_runtime_ipc_stats_and_purge_roundtrip() {
    let pool = DatabasePool::new_in_memory().expect("db");
    let crypto = EncryptionEngine::new("u20-runtime-ipc-key-32chars!!!!!");
    let policy = PrivacyPolicy::default();
    let snap = sample_snapshot(
        7001,
        "README.md",
        "Kiểm thử lệnh consent:stats và consent:purge",
    );
    let liva_native_core::visual_memory::policy::PolicyDecision::Allowed(obs) =
        policy.evaluate_and_sanitize(&snap, 999_999)
    else {
        unreachable!();
    };
    {
        let conn = pool.writer.get().unwrap();
        insert_observation(&conn, &crypto, &obs, 1_700_003_000).unwrap();
    }

    let state = build_test_app_state(pool, crypto);

    // Đọc stats qua IPC: thấy 1 dòng và byte > 0.
    let st = liva_native_core::handle_command_as(
        CommandPrincipal::TauriDashboard,
        Arc::clone(&state),
        "consent:stats",
        serde_json::json!({}),
        None,
        None,
    )
    .await
    .expect("consent:stats");
    assert_eq!(st["rows"].as_i64(), Some(1));
    assert!(st["totalBytes"].as_i64().unwrap_or(0) > 0);
    assert!(!consent::is_capture_active());

    // Gọi consent:purge qua IPC: xoá sạch 1 dòng và trả về rows == 0.
    let purged = liva_native_core::handle_command_as(
        CommandPrincipal::TauriDashboard,
        Arc::clone(&state),
        "consent:purge",
        serde_json::json!({}),
        None,
        None,
    )
    .await
    .expect("consent:purge");
    assert_eq!(purged["deletedRows"].as_i64(), Some(1));

    let st_after = liva_native_core::handle_command_as(
        CommandPrincipal::TauriDashboard,
        Arc::clone(&state),
        "consent:stats",
        serde_json::json!({}),
        None,
        None,
    )
    .await
    .expect("consent:stats after purge");
    assert_eq!(st_after["rows"].as_i64(), Some(0));
    assert_eq!(st_after["totalBytes"].as_i64(), Some(0));

    // Chèn lại 1 bản ghi rồi kiểm đường `revoke_and_purge_at_with_runtime`:
    // vừa hạ consent trên file tạm vừa xoá sạch DB và trả `purgedRows == 1`.
    {
        let conn = state.db.writer.get().unwrap();
        insert_observation(&conn, &state.crypto, &obs, 1_700_003_100).unwrap();
    }
    let tmp_consent = temp_consent_path("ipc_revoke");
    let runtime = Arc::new(ConsentRuntimeState::new());
    grant_at_with_runtime(&tmp_consent, &runtime).unwrap();
    let rev = liva_native_core::commands::consent::revoke_and_purge_at_with_runtime(
        &state,
        Some(tmp_consent.clone()),
        Arc::clone(&runtime),
    )
    .await
    .expect("revoke_and_purge_at_with_runtime");
    assert_eq!(rev["granted"].as_bool(), Some(false));
    assert_eq!(rev["active"].as_bool(), Some(false));
    assert_eq!(rev["purgedRows"].as_i64(), Some(1));
    assert_eq!(rev["diskPersisted"].as_bool(), Some(true));
    assert!(rev["stateSeq"].as_u64().is_some_and(|s| s >= 1));
    assert!(!consent::load_from(&tmp_consent).is_capture_allowed());
    assert_eq!(stats(&state.db.writer.get().unwrap()).unwrap().rows, 0);
    let _ = std::fs::remove_file(&tmp_consent);
}

#[tokio::test]
async fn u20_runtime_dual_write_failure_persists_db_backup_across_restart_and_total_failure_warns()
{
    let base = std::env::temp_dir().join(format!("liva_u20_dual_fail_{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&base).unwrap();
    let db_file = base.join("structured_memory.sqlite");
    let consent_path = base.join("consent.json");
    let marker_path = consent::pending_revoke_marker_path(&consent_path);
    let crypto = EncryptionEngine::new("u20-runtime-dual-fail-key-32chr!");

    // --- Phần A: Cả tệp `consent.json` lẫn tệp đánh dấu đều lỗi ghi, nhưng DB dự phòng thành công ---
    {
        let pool = DatabasePool::new(db_file.to_str().unwrap()).expect("file db");
        let runtime = Arc::new(ConsentRuntimeState::new());
        grant_at_with_runtime(&consent_path, &runtime).unwrap();

        let policy = PrivacyPolicy::default();
        let snap = sample_snapshot(7101, "dual-fail.md", "Bản ghi phải bị purge dù đĩa chỉ-đọc");
        let liva_native_core::visual_memory::policy::PolicyDecision::Allowed(obs) =
            policy.evaluate_and_sanitize(&snap, 999_999)
        else {
            unreachable!();
        };
        {
            let conn = pool.writer.get().unwrap();
            insert_observation(&conn, &crypto, &obs, 1_700_005_000).unwrap();
        }

        // Khoá `consent.json` thành chỉ-đọc VÀ tạo một thư mục tại vị trí tệp đánh dấu
        // để ép CẢ hai bước ghi đĩa (tệp chính + marker) thất bại trên mọi hệ điều hành.
        let mut perms = std::fs::metadata(&consent_path).unwrap().permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&consent_path, perms).unwrap();
        std::fs::create_dir_all(&marker_path).unwrap();

        let state = build_test_app_state(pool, crypto.clone());
        let rev = liva_native_core::commands::consent::revoke_and_purge_at_with_runtime(
            &state,
            Some(consent_path.clone()),
            Arc::clone(&runtime),
        )
        .await
        .expect("revoke vẫn phải hoàn tất purge và ghi chốt DB dự phòng");

        assert_eq!(rev["granted"].as_bool(), Some(false));
        assert_eq!(rev["active"].as_bool(), Some(false));
        assert_eq!(rev["purgedRows"].as_i64(), Some(1));
        assert_eq!(rev["diskPersisted"].as_bool(), Some(false));
        assert_eq!(rev["markerPersisted"].as_bool(), Some(false));
        assert_eq!(rev["dbBackupPersisted"].as_bool(), Some(true));
        assert!(
            !consent::has_pending_revoke(&consent_path),
            "không có tệp đánh dấu thật trên đĩa — chứng minh chỉ dựa vào bảng dự phòng DB"
        );
        assert!(
            read_db_pending_revoke(&state.db.writer.get().unwrap())
                .unwrap()
                .is_some(),
            "bảng visual_consent_guard phải lưu chốt thu hồi tồn đọng"
        );
    }

    // Mô phỏng KHỞI ĐỘNG LẠI tiến trình hoàn toàn (mở lại file SQLite + ConsentRuntimeState mới):
    // dù `consent.json` vẫn ghi `granted:true` và KHÔNG có tệp marker, hệ thống vẫn fail-closed nhờ DB.
    {
        let restarted_pool = DatabasePool::new(db_file.to_str().unwrap()).expect("reopen file db");
        let restarted_rt = Arc::new(ConsentRuntimeState::new());
        let still_warn = consent::reconcile_pending_revoke_with_db(
            Some(&consent_path),
            &restarted_rt,
            &restarted_pool,
        );
        assert!(
            still_warn.is_some(),
            "khi consent.json vẫn chỉ-đọc, reconcile_with_db phải giữ cảnh báo"
        );
        assert!(
            restarted_rt.is_revoked_in_ram(),
            "reconcile_with_db phải dựng lại chốt thu hồi trong RAM từ bảng DB"
        );

        let provider = MockUiSnapshotProvider::new(vec![sample_snapshot(
            7102,
            "after-restart.md",
            "Tuyệt đối không được thu thập lại sau restart",
        )]);
        let mut collector = VisualCollector::with_runtime(
            CollectorConfig {
                consent_path: Some(consent_path.clone()),
                self_pid: 999_999,
                ..Default::default()
            },
            Arc::clone(&restarted_rt),
        );
        let out = collector
            .tick_once(&provider, &restarted_pool, &crypto, false, 1_700_005_100)
            .unwrap();
        assert_eq!(out, TickOutcome::ConsentDenied);
        assert_eq!(provider.call_count(), 0);

        // Gỡ chỉ-đọc & xoá thư mục cản marker -> reconcile phải ghi consent.json = false và dọn chốt DB.
        let mut rw = std::fs::metadata(&consent_path).unwrap().permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        rw.set_readonly(false);
        std::fs::set_permissions(&consent_path, rw).unwrap();
        let _ = std::fs::remove_dir_all(&marker_path);

        let cleared = consent::reconcile_pending_revoke_with_db(
            Some(&consent_path),
            &restarted_rt,
            &restarted_pool,
        );
        assert_eq!(cleared, None);
        assert!(!consent::load_from(&consent_path).is_capture_allowed());
        assert_eq!(
            read_db_pending_revoke(&restarted_pool.writer.get().unwrap()).unwrap(),
            None
        );
    }

    // --- Phần B: Cả 3 lớp lưu (tệp chính + marker + DB dự phòng) đều lỗi -> báo rõ UNPERSISTED_REVOKE_WARNING ---
    {
        let total_fail_consent = base.join("total_fail_consent.json");
        let total_fail_marker = consent::pending_revoke_marker_path(&total_fail_consent);
        let pool = DatabasePool::new_in_memory().expect("in-memory db");
        let runtime = Arc::new(ConsentRuntimeState::new());
        let mut rx = runtime.subscribe_capture_state();
        grant_at_with_runtime(&total_fail_consent, &runtime).unwrap();

        let policy = PrivacyPolicy::default();
        let snap = sample_snapshot(7103, "total-fail.md", "Vẫn phải purge sạch DB");
        let liva_native_core::visual_memory::policy::PolicyDecision::Allowed(obs) =
            policy.evaluate_and_sanitize(&snap, 999_999)
        else {
            unreachable!();
        };
        {
            let conn = pool.writer.get().unwrap();
            insert_observation(&conn, &crypto, &obs, 1_700_005_200).unwrap();
            // Mô phỏng bảng chốt dự phòng DB không ghi được trong khi bảng dữ liệu vẫn purge được.
            conn.execute_batch("DROP TABLE visual_consent_guard;")
                .unwrap();
        }

        let mut perms = std::fs::metadata(&total_fail_consent)
            .unwrap()
            .permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&total_fail_consent, perms).unwrap();
        std::fs::create_dir_all(&total_fail_marker).unwrap();

        let state = build_test_app_state(pool, crypto.clone());
        let rev = liva_native_core::commands::consent::revoke_and_purge_at_with_runtime(
            &state,
            Some(total_fail_consent.clone()),
            Arc::clone(&runtime),
        )
        .await
        .expect("revoke vẫn phải trả kết quả và purge sạch DB ngay cả khi cả 3 lớp lưu đều lỗi");

        assert_eq!(rev["granted"].as_bool(), Some(false));
        assert_eq!(rev["active"].as_bool(), Some(false));
        assert_eq!(rev["purgedRows"].as_i64(), Some(1));
        assert_eq!(rev["diskPersisted"].as_bool(), Some(false));
        assert_eq!(rev["markerPersisted"].as_bool(), Some(false));
        assert_eq!(rev["dbBackupPersisted"].as_bool(), Some(false));
        let warn = rev["diskWarning"]
            .as_str()
            .expect("phải trả cảnh báo tường minh khi cả 3 lớp lưu thất bại");
        assert!(
            warn.contains(consent::UNPERSISTED_REVOKE_WARNING),
            "cảnh báo phải chứa thông điệp chuẩn UNPERSISTED_REVOKE_WARNING, nhận được: {warn}"
        );

        let mut last_ev_warn = None;
        while let Ok(ev) = rx.try_recv() {
            last_ev_warn = ev.disk_warning;
        }
        assert!(
            last_ev_warn
                .as_deref()
                .is_some_and(|w| w.contains(consent::UNPERSISTED_REVOKE_WARNING)),
            "CaptureStateEvent phát ra cũng phải mang cảnh báo mất thu hồi sau khởi động lại: {last_ev_warn:?}"
        );

        let mut rw = std::fs::metadata(&total_fail_consent)
            .unwrap()
            .permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        rw.set_readonly(false);
        std::fs::set_permissions(&total_fail_consent, rw).unwrap();
    }

    // --- Phần C: Nếu cả DB purge cũng thất bại khi đĩa + marker + DB backup đều lỗi -> chuỗi Err IPC phải ghép UNPERSISTED_REVOKE_WARNING ---
    {
        let broken_db_consent = base.join("broken_db_consent.json");
        let broken_db_marker = consent::pending_revoke_marker_path(&broken_db_consent);
        let pool = DatabasePool::new_in_memory().expect("in-memory db");
        let runtime = Arc::new(ConsentRuntimeState::new());
        grant_at_with_runtime(&broken_db_consent, &runtime).unwrap();
        {
            let conn = pool.writer.get().unwrap();
            conn.execute_batch("DROP TABLE visual_consent_guard; DROP TABLE visual_observations;")
                .unwrap();
        }
        let mut perms = std::fs::metadata(&broken_db_consent).unwrap().permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&broken_db_consent, perms).unwrap();
        std::fs::create_dir_all(&broken_db_marker).unwrap();

        let state = build_test_app_state(pool, crypto.clone());
        let err = liva_native_core::commands::consent::revoke_and_purge_at_with_runtime(
            &state,
            Some(broken_db_consent.clone()),
            Arc::clone(&runtime),
        )
        .await
        .expect_err("khi cả visual_observations cũng hỏng phải trả Err có cảnh báo mất thu hồi");
        assert!(
            err.contains(consent::UNPERSISTED_REVOKE_WARNING),
            "lỗi IPC khi cả 3 lớp lưu lẫn purge đều thất bại phải ghép UNPERSISTED_REVOKE_WARNING: {err}"
        );

        let mut rw = std::fs::metadata(&broken_db_consent).unwrap().permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        rw.set_readonly(false);
        std::fs::set_permissions(&broken_db_consent, rw).unwrap();
    }

    let _ = std::fs::remove_dir_all(&base);
}

#[tokio::test]
async fn u20_runtime_ipc_get_snapshot_captures_state_seq_before_reading_disk() {
    let pool = DatabasePool::new_in_memory().expect("db");
    let crypto = EncryptionEngine::new("u20-runtime-seq-order-key-32chr!");
    let state = build_test_app_state(pool, crypto);
    let consent_path = temp_consent_path("seq_before_read");
    let runtime = Arc::new(ConsentRuntimeState::new());
    let mut rx = runtime.subscribe_capture_state();
    let seq_before = runtime.state_seq();

    // Mô phỏng một lệnh `grant` xảy ra đồng thời NGAY SAU khi `consent:get` đã chụp `state_seq`:
    // phản hồi `get` chỉ được mang `seq_before` (không bao giờ gắn `seq_after` lên dữ liệu cũ),
    // để sự kiện thật `ev_grant.state_seq > seq_before` trên kênh `consent:changed` luôn thắng.
    let snap = liva_native_core::commands::consent::read_consent_snapshot_at_with_runtime(
        &state,
        Some(consent_path.as_path()),
        &runtime,
        || {
            grant_at_with_runtime(&consent_path, &runtime).unwrap();
        },
    );
    let ev_grant = rx.try_recv().expect("grant phải phát CaptureStateEvent");
    assert_eq!(
        snap["stateSeq"].as_u64(),
        Some(seq_before),
        "snapshot đọc trước grant phải mang đúng seq_before={seq_before}, không được lấy seq tương lai"
    );
    assert!(
        ev_grant.state_seq > seq_before,
        "sự kiện grant ({}) phải mang stateSeq lớn hơn snapshot ({seq_before})",
        ev_grant.state_seq
    );

    let _ = std::fs::remove_file(&consent_path);
}

#[tokio::test]
async fn u20_runtime_state_seq_is_strictly_monotonic_across_events_and_ipc() {
    let pool = DatabasePool::new_in_memory().expect("db");
    let crypto = EncryptionEngine::new("u20-runtime-state-seq-key-32chr!");
    let state = build_test_app_state(pool, crypto);

    // 1. Kênh CaptureStateEvent trên runtime cách ly tăng nghiêm ngặt stateSeq qua mọi chuyển đổi.
    let consent_path = temp_consent_path("state_seq");
    let runtime = Arc::new(ConsentRuntimeState::new());
    let mut rx = runtime.subscribe_capture_state();
    let seq0 = runtime.state_seq();
    assert!(seq0 >= 1);

    grant_at_with_runtime(&consent_path, &runtime).unwrap();
    runtime.update_capture_flags(true, true, false);
    runtime.update_capture_flags(true, false, true);
    let rev = liva_native_core::commands::consent::revoke_and_purge_at_with_runtime(
        &state,
        Some(consent_path.clone()),
        Arc::clone(&runtime),
    )
    .await
    .unwrap();

    let mut seqs = Vec::new();
    while let Ok(ev) = rx.try_recv() {
        seqs.push(ev.state_seq);
    }
    assert_eq!(
        seqs.len(),
        4,
        "phải có đúng 4 sự kiện chuyển đổi trạng thái"
    );
    assert!(
        seqs[0] > seq0 && seqs.windows(2).all(|w| w[0] < w[1]),
        "stateSeq trên CaptureStateEvent phải tăng nghiêm ngặt: seq0={seq0}, seqs={seqs:?}"
    );
    assert_eq!(rev["stateSeq"].as_u64(), Some(*seqs.last().unwrap()));

    // 2. Các lệnh IPC consent:get, consent:stats, consent:purge đều trả `stateSeq >= 1`.
    for cmd in ["consent:get", "consent:stats", "consent:purge"] {
        let res = liva_native_core::handle_command_as(
            CommandPrincipal::TauriDashboard,
            Arc::clone(&state),
            cmd,
            serde_json::json!({}),
            None,
            None,
        )
        .await
        .expect(cmd);
        assert!(
            res["stateSeq"].as_u64().is_some_and(|s| s >= 1),
            "lệnh {cmd} phải trả về stateSeq >= 1: {res}"
        );
    }

    let _ = std::fs::remove_file(&consent_path);
}
