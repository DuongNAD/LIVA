//! Kiểm thử tích hợp runtime U20 PR 2/3: cổng đồng ý fail-closed, chặn đua TOCTOU
//! khi thu hồi giữa chu kỳ, tạm dừng game mode, purge byte-level khi `consent:revoke`,
//! và ranh giới phân quyền IPC cho `consent:stats` / `consent:purge`.

use liva_native_core::authorization::{CommandPrincipal, authorize_command};
use liva_native_core::consent::{
    self, ObservationConsent, grant_at, is_capture_active_for, revoke_at, save_to,
};
use liva_native_core::crypto::EncryptionEngine;
use liva_native_core::db::DatabasePool;
use liva_native_core::visual_memory::collector::{CollectorConfig, TickOutcome, VisualCollector};
use liva_native_core::visual_memory::policy::PrivacyPolicy;
use liva_native_core::visual_memory::store::{insert_observation, list_recent_observations, stats};
use liva_native_core::visual_memory::{
    MockUiSnapshotProvider, RawUiSnapshot, UiElementNode, UiSnapshotProvider,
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

#[test]
fn u20_runtime_fail_closed_when_consent_missing_or_corrupt() {
    let pool = DatabasePool::new_in_memory().expect("db");
    let crypto = EncryptionEngine::new("u20-runtime-fail-closed-key-32ch");
    let consent_path = temp_consent_path("missing");
    let _ = std::fs::remove_file(&consent_path);

    let cfg = CollectorConfig {
        consent_path: consent_path.clone(),
        self_pid: 999_999,
        ..Default::default()
    };
    let mut collector = VisualCollector::with_global_flags(cfg.clone(), false);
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
    grant_at(&consent_path).unwrap();

    let cfg = CollectorConfig {
        consent_path: consent_path.clone(),
        self_pid: 999_999,
        ..Default::default()
    };
    let mut collector = VisualCollector::with_global_flags(cfg, false);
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

    let _ = std::fs::remove_file(&consent_path);
}

#[test]
fn u20_runtime_grant_capture_throttle_dedup_and_active_flag_truthfulness() {
    let pool = DatabasePool::new_in_memory().expect("db");
    let crypto = EncryptionEngine::new("u20-runtime-grant-active-key-32c");
    let consent_path = temp_consent_path("lifecycle");
    grant_at(&consent_path).unwrap();

    let cfg = CollectorConfig {
        consent_path: consent_path.clone(),
        same_window_refresh_secs: 15,
        self_pid: 999_999,
        ..Default::default()
    };
    // Dùng cờ toàn cục để xác minh `is_capture_active_for` chuyển true → false trung thực.
    let mut collector = VisualCollector::new(cfg);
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

    // Lượt 1 (t=1000): ghi thành công, cờ active == true.
    let r1 = collector
        .tick_once(&provider, &pool, &crypto, false, 1_700_001_000)
        .unwrap();
    assert!(matches!(r1, TickOutcome::Inserted { .. }));
    assert!(is_capture_active_for(&consent_path));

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

    // Thu hồi đồng ý -> cờ active hạ về false ngay lập tức.
    revoke_at(&consent_path).unwrap();
    assert!(
        !is_capture_active_for(&consent_path),
        "revoke_at phải đưa is_capture_active_for về false tức thì"
    );

    let _ = std::fs::remove_file(&consent_path);
}

struct RevokingMidFlightProvider {
    consent_path: PathBuf,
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
        revoke_at(&self.consent_path)?;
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
    grant_at(&consent_path).unwrap();

    let cfg = CollectorConfig {
        consent_path: consent_path.clone(),
        self_pid: 999_999,
        ..Default::default()
    };
    let mut collector = VisualCollector::with_global_flags(cfg, false);
    let provider = RevokingMidFlightProvider {
        consent_path: consent_path.clone(),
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

    let state = Arc::new(liva_native_core::AppState {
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
    });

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

    // Chèn lại 1 bản ghi rồi kiểm đường `revoke_and_purge_at` (cùng hàm của `consent:revoke`):
    // vừa hạ consent trên file tạm vừa xoá sạch DB và trả `purgedRows == 1`.
    {
        let conn = state.db.writer.get().unwrap();
        insert_observation(&conn, &state.crypto, &obs, 1_700_003_100).unwrap();
    }
    let tmp_consent = temp_consent_path("ipc_revoke");
    grant_at(&tmp_consent).unwrap();
    let rev = liva_native_core::commands::consent::revoke_and_purge_at(&state, tmp_consent.clone())
        .await
        .expect("revoke_and_purge_at");
    assert_eq!(rev["granted"].as_bool(), Some(false));
    assert_eq!(rev["active"].as_bool(), Some(false));
    assert_eq!(rev["purgedRows"].as_i64(), Some(1));
    assert!(!consent::load_from(&tmp_consent).is_capture_allowed());
    assert_eq!(stats(&state.db.writer.get().unwrap()).unwrap().rows, 0);
    let _ = std::fs::remove_file(&tmp_consent);
}
