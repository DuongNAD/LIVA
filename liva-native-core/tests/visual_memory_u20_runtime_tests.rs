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
use liva_native_core::visual_memory::store::{insert_observation, list_recent_observations, stats};
use liva_native_core::visual_memory::{
    DEFAULT_TTL_SECS, MockUiSnapshotProvider, RawUiSnapshot, UiElementNode, UiSnapshotProvider,
};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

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
        consent_path: consent_path.clone(),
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
        consent_path: consent_path.clone(),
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
        consent_path: consent_path.clone(),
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
        consent_path: consent_path.clone(),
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
        consent_path.clone(),
        Arc::clone(&runtime),
    )
    .await
    .expect("revoke vẫn phải hoàn tất purge dù ghi đĩa lỗi");

    assert_eq!(rev["granted"].as_bool(), Some(false));
    assert_eq!(rev["active"].as_bool(), Some(false));
    assert_eq!(rev["purgedRows"].as_i64(), Some(1));
    assert_eq!(rev["diskPersisted"].as_bool(), Some(false));
    assert!(rev["diskWarning"].as_str().is_some_and(|s| !s.is_empty()));
    assert_eq!(
        stats(&state.db.writer.get().unwrap()).unwrap().rows,
        0,
        "DB phải được purge sạch bất kể kết quả ghi consent.json"
    );

    // Tick kế tiếp của collector phải bị chặn tuyệt đối (0 lời gọi UIA, 0 ghi DB) dù tệp đĩa vẫn ghi true.
    let cfg = CollectorConfig {
        consent_path: consent_path.clone(),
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
            consent_path: consent_path.clone(),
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
    // Kiểm thử hành vi thực tế trên cây thư mục tạm:
    // đặt sẵn `parent/data/liva-config.json` + `parent/data/consent.json` (granted=true),
    // và đặt thư mục người dùng riêng biệt `user_home` (trống).
    let base = std::env::temp_dir().join(format!("liva_u20_path_iso_{}", uuid::Uuid::new_v4()));
    let parent_data = base.join("parent").join("data");
    let nested_cwd = base.join("parent").join("sub").join("nested");
    let user_home = base.join("isolated_user_home");
    std::fs::create_dir_all(&parent_data).unwrap();
    std::fs::create_dir_all(&nested_cwd).unwrap();
    std::fs::create_dir_all(&user_home).unwrap();
    std::fs::write(parent_data.join("liva-config.json"), "{}").unwrap();
    std::fs::write(
        parent_data.join("consent.json"),
        r#"{"granted":true,"updated_at_unix":1700000000}"#,
    )
    .unwrap();

    // Đường dẫn consent giải theo `user_home` phải trỏ đúng vào `isolated_user_home/data/consent.json`,
    // tuyệt đối không nhặt tệp đặt sẵn ở thư mục cha -> đọc ra fail-closed (granted=false).
    let resolved = consent::resolve_consent_file_path(Some(&user_home), None, None);
    assert_eq!(resolved, user_home.join("data").join("consent.json"));
    assert_ne!(resolved, parent_data.join("consent.json"));
    assert!(
        !consent::load_from(&resolved).is_capture_allowed(),
        "tệp consent đặt sẵn ở thư mục cha tuyệt đối không được mở cổng cho người dùng khác"
    );

    // Đường dẫn mặc định trên máy thật không bao giờ chứa `..`.
    let real_path = consent::consent_file_path();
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
        consent_path: consent_path.clone(),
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
        tmp_consent.clone(),
        Arc::clone(&runtime),
    )
    .await
    .expect("revoke_and_purge_at_with_runtime");
    assert_eq!(rev["granted"].as_bool(), Some(false));
    assert_eq!(rev["active"].as_bool(), Some(false));
    assert_eq!(rev["purgedRows"].as_i64(), Some(1));
    assert_eq!(rev["diskPersisted"].as_bool(), Some(true));
    assert!(!consent::load_from(&tmp_consent).is_capture_allowed());
    assert_eq!(stats(&state.db.writer.get().unwrap()).unwrap().rows, 0);
    let _ = std::fs::remove_file(&tmp_consent);
}
