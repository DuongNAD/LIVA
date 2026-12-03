//! Bộ kiểm thử U20 PR 1 (`visual_memory`: UIA collector + hàng rào quyền riêng tư + lưu trữ mã hoá).
//!
//! Phủ đầy đủ các bất biến đã chốt ở `QD-OWNER-2026-12-02` mục 4 & `C34`:
//! - Chặn cửa sổ nhạy cảm (trình quản lý mật khẩu, cửa sổ ẩn danh, ngân hàng, tiến trình LIVA)
//! - Bỏ qua node `is_password = true`, `is_offscreen = true`, và ô nhập nhạy cảm
//! - Tẩy bí mật & PII (`sk-...`, CCCD, SĐT VN, mật khẩu) trước khi lưu
//! - Mã hoá toàn bộ (`v2:`) — quét byte thô trên file `.sqlite` & `.sqlite-wal` xác nhận
//!   0 chuỗi rõ và 0 bảng FTS5 plaintext
//! - Khử trùng lặp BLAKE3, TTL 7 ngày, trần FIFO (dòng & byte), và xoá byte-level `purge_all_observations`
//! - Không chứa bất kỳ global hook (`SetWindowsHookEx` / `WH_KEYBOARD_LL`) nào trong cây `visual_memory/`
//! - Kiểm smoke `WinUiaSnapshotProvider` thật trên Windows.

use liva_native_core::crypto::EncryptionEngine;
use liva_native_core::db::DatabasePool;
use liva_native_core::visual_memory::policy::{BlockReason, PolicyDecision, PrivacyPolicy};
use liva_native_core::visual_memory::store::{
    InsertOutcome, insert_observation, list_recent_observations, prune_expired_and_enforce_quota,
    purge_all_observations, search_recent_in_ram, stats,
};
use liva_native_core::visual_memory::{
    DEFAULT_TTL_SECS, MockUiSnapshotProvider, RawUiSnapshot, UiElementNode, UiSnapshotProvider,
};

fn node(name: &str) -> UiElementNode {
    UiElementNode {
        name: name.to_string(),
        value: None,
        is_password: false,
        is_offscreen: false,
        control_type: "Text".to_string(),
        automation_id: String::new(),
    }
}

#[test]
fn u20_blocks_sensitive_processes_self_pid_and_sensitive_titles() {
    let policy = PrivacyPolicy::default();

    // 1. Trình quản lý mật khẩu & cửa sổ OS nhạy cảm bị chặn ở lớp 1
    for proc_name in [
        "1Password.exe",
        r"C:\Program Files\Bitwarden\Bitwarden.exe",
        "keepassxc.exe",
        "CredentialUIBroker.exe",
        "LockApp.exe",
    ] {
        let snap = RawUiSnapshot {
            pid: 999,
            process_name: proc_name.to_string(),
            window_title: "Vault".to_string(),
            nodes: vec![node("super-secret-master-key")],
        };
        assert!(
            matches!(
                policy.evaluate_and_sanitize(&snap, 100),
                PolicyDecision::Blocked(BlockReason::SensitiveProcess(_))
            ),
            "phải chặn tiến trình nhạy cảm {proc_name}"
        );
    }

    // 2. Tiến trình chính LIVA (self_pid) bị chặn
    let self_snap = RawUiSnapshot {
        pid: 4242,
        process_name: "liva-desktop.exe".to_string(),
        window_title: "Lyra Dashboard".to_string(),
        nodes: vec![node("recovery key")],
    };
    assert_eq!(
        policy.evaluate_and_sanitize(&self_snap, 4242),
        PolicyDecision::Blocked(BlockReason::SelfProcess)
    );

    // 3. Cửa sổ ẩn danh / đăng nhập / ngân hàng / ví bị chặn theo tiêu đề
    for title in [
        "New Tab - InPrivate - Microsoft Edge",
        "Google Chrome (Incognito)",
        "Tab ẩn danh - Firefox",
        "Sign in - GitHub",
        "Vietcombank Digibank - Chuyển khoản",
        "MetaMask Wallet Seed Phrase",
        "Xác thực OTP giao dịch",
    ] {
        let snap = RawUiSnapshot {
            pid: 1234,
            process_name: "msedge.exe".to_string(),
            window_title: title.to_string(),
            nodes: vec![node("sensitive screen content")],
        };
        assert!(
            matches!(
                policy.evaluate_and_sanitize(&snap, 100),
                PolicyDecision::Blocked(BlockReason::SensitiveWindowTitle(_))
            ),
            "phải chặn tiêu đề nhạy cảm: {title}"
        );
    }

    // 4. Đối chứng dương: cửa sổ làm việc bình thường (kể cả có từ 'prototype' chứa 'otp') KHÔNG bị chặn oan
    let normal = RawUiSnapshot {
        pid: 2026,
        process_name: "Code.exe".to_string(),
        window_title: "prototype_notes.rs - LIVA - Visual Studio Code".to_string(),
        nodes: vec![node("Đang viết báo cáo kiến trúc U20")],
    };
    assert!(
        matches!(
            policy.evaluate_and_sanitize(&normal, 100),
            PolicyDecision::Allowed(_)
        ),
        "cửa sổ lập trình bình thường không được bị chặn nhầm"
    );
}

#[test]
fn u20_skips_password_offscreen_nodes_and_scrubs_secrets_before_storage() {
    let policy = PrivacyPolicy::default();
    let snap = RawUiSnapshot {
        pid: 3000,
        process_name: "notepad.exe".to_string(),
        window_title: "Ghi chú dự án sk-proj-ABCDEFGHIJKLMNOPQRSTUVWXYZ1234".to_string(),
        nodes: vec![
            UiElementNode {
                name: "Ô mật khẩu".to_string(),
                value: Some("MyTopSecretPass!999".to_string()),
                is_password: true,
                is_offscreen: false,
                control_type: "Edit".to_string(),
                automation_id: "pwdBox".to_string(),
            },
            UiElementNode {
                name: "Hidden background panel".to_string(),
                value: Some("SHOULD_NOT_BE_READ_OFFSCREEN".to_string()),
                is_password: false,
                is_offscreen: true,
                control_type: "Text".to_string(),
                automation_id: String::new(),
            },
            UiElementNode {
                name: "Mã OTP xác nhận".to_string(),
                value: Some("849201".to_string()),
                is_password: false,
                is_offscreen: false,
                control_type: "Edit".to_string(),
                automation_id: "otp_input".to_string(),
            },
            UiElementNode {
                name: "Gọi 0912345678, CCCD 001200012345, key sk-test-1234567890ABCDEFGHIJKLMN"
                    .to_string(),
                value: None,
                is_password: false,
                is_offscreen: false,
                control_type: "Text".to_string(),
                automation_id: "editor".to_string(),
            },
        ],
    };

    let PolicyDecision::Allowed(obs) = policy.evaluate_and_sanitize(&snap, 100) else {
        panic!("snapshot hợp lệ phải đi qua được với các phần tử đã lọc");
    };

    assert!(!obs.ui_text.contains("MyTopSecretPass!999"));
    assert!(!obs.ui_text.contains("SHOULD_NOT_BE_READ_OFFSCREEN"));
    assert!(!obs.ui_text.contains("849201"));
    assert!(!obs.ui_text.contains("0912345678"));
    assert!(!obs.ui_text.contains("001200012345"));
    assert!(!obs.ui_text.contains("sk-test-1234567890"));
    assert!(!obs.window_title.contains("sk-proj-ABCDEF"));
    assert!(obs.ui_text.contains("[REDACTED_PHONE]"));
    assert!(obs.ui_text.contains("[REDACTED_CCCD]"));
    assert!(obs.ui_text.contains("[REDACTED_API_KEY]"));
}

#[test]
fn u20_encrypted_sqlite_has_zero_plaintext_and_no_fts_and_purges_byte_level() {
    let dir = std::env::temp_dir().join(format!(
        "liva_u20_store_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let db_path = dir.join("u20_encrypted.sqlite");

    let pool = DatabasePool::new(db_path.to_str().unwrap()).expect("open file db");
    let crypto = EncryptionEngine::new("u20-test-strong-passphrase-0123456789");
    let policy = PrivacyPolicy::default();

    let canary_title = "BAN_THIET_KE_CANARY_TITLE_XYZ789";
    let canary_body = "NOI_DUNG_MAN_HINH_BI_MAT_CANARY_987654";

    let snap = RawUiSnapshot {
        pid: 4000,
        process_name: "code.exe".to_string(),
        window_title: canary_title.to_string(),
        nodes: vec![node(canary_body)],
    };
    let PolicyDecision::Allowed(obs) = policy.evaluate_and_sanitize(&snap, 100) else {
        panic!("normal snapshot must be allowed");
    };

    {
        let conn = pool.writer.get().unwrap();
        // Xác nhận KHÔNG có bảng FTS nào cho visual_observations
        let fts_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE name LIKE '%visual_observations%fts%'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(fts_count, 0, "cấm tạo bảng FTS plaintext cho U20");

        let r1 = insert_observation(&conn, &crypto, &obs, 1_700_000_100).unwrap();
        assert!(matches!(r1, InsertOutcome::Inserted { .. }));

        // Ghi trùng y hệt phải bị khử trùng lặp BLAKE3
        let r2 = insert_observation(&conn, &crypto, &obs, 1_700_000_115).unwrap();
        assert_eq!(r2, InsertOutcome::SkippedDuplicate);

        // Kiểm bản mã trực tiếp trong SQLite: CẢ process_name, title_enc, text_enc đều bắt đầu bằng `v2:`
        // và content_hash là keyed-BLAKE3 (khác hoàn toàn unkeyed BLAKE3).
        let (proc_enc, title_enc, text_enc, stored_hash): (String, String, String, String) = conn
            .query_row(
                "SELECT process_name, title_enc, text_enc, content_hash FROM visual_observations LIMIT 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .unwrap();
        assert!(
            proc_enc.starts_with("v2:"),
            "process_name phải được mã hoá v2:"
        );
        assert!(title_enc.starts_with("v2:"));
        assert!(text_enc.starts_with("v2:"));
        assert!(!proc_enc.contains("code.exe"));
        assert!(!title_enc.contains(canary_title));
        assert!(!text_enc.contains(canary_body));
        assert_ne!(
            stored_hash, obs.content_hash,
            "content_hash trên đĩa phải dùng keyed BLAKE3, không dùng unkeyed BLAKE3"
        );
        let other_crypto = EncryptionEngine::new("u20-different-passphrase-9876543210");
        assert_ne!(
            stored_hash,
            liva_native_core::visual_memory::store::compute_keyed_observation_hash(
                &other_crypto,
                &obs
            ),
            "keyed BLAKE3 phải thay đổi khi đổi khoá mã hoá"
        );

        // Tìm kiếm trên RAM giải mã đúng cả process_name, window_title, ui_text
        let found =
            search_recent_in_ram(&conn, &crypto, "CANARY_987654", 1_700_000_000, 10).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].process_name, "code.exe");
        assert_eq!(found[0].window_title, canary_title);
        assert_eq!(found[0].ui_text, canary_body);

        // Ép flush WAL để kiểm file .sqlite & .sqlite-wal trên đĩa hoàn toàn không chứa chữ rõ
        let _ = conn.execute_batch("PRAGMA wal_checkpoint(PASSIVE);");
    }

    for suffix in ["", "-wal", "-shm"] {
        let p = std::path::PathBuf::from(format!("{}{suffix}", db_path.display()));
        if p.exists() {
            let raw = std::fs::read(&p).unwrap();
            let raw_lossy = String::from_utf8_lossy(&raw);
            assert!(
                !raw_lossy.contains(canary_title)
                    && !raw_lossy.contains(canary_body)
                    && !raw_lossy.contains("code.exe"),
                "phát hiện chữ rõ rò rỉ trong tệp đĩa {}",
                p.display()
            );
        }
    }

    // Xoá sạch byte-level (mô phỏng consent:revoke)
    {
        let conn = pool.writer.get().unwrap();
        let report = purge_all_observations(&conn).unwrap();
        assert_eq!(report.deleted_rows, 1);
        let st = stats(&conn).unwrap();
        assert_eq!(st.rows, 0);
        assert_eq!(st.total_bytes, 0);
        assert!(
            list_recent_observations(&conn, &crypto, 10)
                .unwrap()
                .is_empty()
        );
    }

    drop(pool);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn u20_ttl_and_fifo_row_and_byte_quotas_prune_oldest_first() {
    let pool = DatabasePool::new_in_memory().expect("in-memory db");
    let conn = pool.writer.get().unwrap();
    let crypto = EncryptionEngine::new("u20-quota-test-key-0123456789abcd");
    let policy = PrivacyPolicy::default();

    let now = 2_000_000_000i64;
    let timestamps = [
        now - DEFAULT_TTL_SECS - 120, // quá hạn 7 ngày -> phải bị xoá bởi TTL
        now - 3_600,
        now - 1_800,
        now - 600,
        now - 60,
    ];
    for (i, ts) in timestamps.iter().enumerate() {
        let snap = RawUiSnapshot {
            pid: 5000,
            process_name: "notepad.exe".to_string(),
            window_title: format!("Doc #{i}"),
            nodes: vec![node(&format!(
                "Nội dung độc nhất số {i} — {}",
                "x".repeat(80)
            ))],
        };
        let PolicyDecision::Allowed(obs) = policy.evaluate_and_sanitize(&snap, 100) else {
            unreachable!();
        };
        insert_observation(&conn, &crypto, &obs, *ts).unwrap();
    }
    assert_eq!(stats(&conn).unwrap().rows, 5);

    // 1. Dọn TTL 7 ngày + trần 3 dòng
    let rep =
        prune_expired_and_enforce_quota(&conn, now, DEFAULT_TTL_SECS, 3, 50 * 1024 * 1024).unwrap();
    assert_eq!(rep.expired_deleted, 1);
    assert_eq!(rep.quota_deleted, 1);
    let kept = list_recent_observations(&conn, &crypto, 10).unwrap();
    assert_eq!(kept.len(), 3);
    assert_eq!(kept[0].window_title, "Doc #4");
    assert_eq!(kept[1].window_title, "Doc #3");
    assert_eq!(kept[2].window_title, "Doc #2");

    // 2. Dọn trần byte chặt để chỉ giữ lại tối đa 1 bản ghi mới nhất
    let one_row_bytes = kept[0].byte_len;
    let rep_bytes =
        prune_expired_and_enforce_quota(&conn, now, DEFAULT_TTL_SECS, 100, one_row_bytes).unwrap();
    assert_eq!(rep_bytes.quota_deleted, 2);
    let after = list_recent_observations(&conn, &crypto, 10).unwrap();
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].window_title, "Doc #4");
}

#[test]
fn u20_mock_provider_enforces_layer1_block_and_zero_keyboard_hooks_in_source() {
    let policy = PrivacyPolicy::default();
    let provider = MockUiSnapshotProvider::new(vec![
        RawUiSnapshot {
            pid: 700,
            process_name: "1password.exe".to_string(),
            window_title: "1Password".to_string(),
            nodes: vec![node("secret")],
        },
        RawUiSnapshot {
            pid: 701,
            process_name: "notepad.exe".to_string(),
            window_title: "Notes.txt".to_string(),
            nodes: vec![node("hello world")],
        },
    ]);

    assert!(provider.capture_foreground(&policy, 100).unwrap().is_none());
    let second = provider.capture_foreground(&policy, 100).unwrap().unwrap();
    assert_eq!(second.window_title, "Notes.txt");
    assert_eq!(provider.call_count(), 2);

    // Kiểm tra tĩnh: cây mã visual_memory tuyệt đối không chứa keyboard/mouse hook hay passive/hook.rs
    for (name, src) in [
        ("mod.rs", include_str!("../src/visual_memory/mod.rs")),
        ("policy.rs", include_str!("../src/visual_memory/policy.rs")),
        ("store.rs", include_str!("../src/visual_memory/store.rs")),
        (
            "uia_win.rs",
            include_str!("../src/visual_memory/uia_win.rs"),
        ),
    ] {
        // Loại bỏ dòng chú thích (//) để chỉ kiểm tra mã thực thi
        let code_only: String = src
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            !code_only.contains("SetWindowsHookEx") && !code_only.contains("WH_KEYBOARD_LL"),
            "visual_memory/{name} tuyệt đối không được dùng global hook"
        );
    }
}

#[test]
fn u20_blocks_empty_or_whitespace_process_name_fail_closed() {
    let policy = PrivacyPolicy::default();
    for bad_proc in ["", "   ", "\t\n", "\\", "/"] {
        let snap = RawUiSnapshot {
            pid: 1234,
            process_name: bad_proc.to_string(),
            window_title: "Bình thường".to_string(),
            nodes: vec![node("nội dung không được lọt qua")],
        };
        assert_eq!(
            policy.evaluate_and_sanitize(&snap, 100),
            PolicyDecision::Blocked(BlockReason::UnknownProcess),
            "process_name rỗng/không đọc được ({bad_proc:?}) phải bị chặn fail-closed"
        );
    }
}

#[test]
fn u20_traversal_budget_caps_unnamed_node_flood_and_wall_clock_time() {
    use liva_native_core::visual_memory::uia_win::{
        MAX_UIA_DEPTH, MAX_UIA_NODES, MAX_VISITED_UIA_NODES, TraversalBudget,
    };
    use std::time::{Duration, Instant};

    let t0 = Instant::now();
    let mut budget = TraversalBudget::new(
        MAX_UIA_DEPTH,
        MAX_UIA_NODES,
        MAX_VISITED_UIA_NODES,
        Duration::from_millis(250),
        t0,
    );

    // Giả lập cây tràn ngập 1000 node không tên (0 node được giữ lại):
    // bộ đếm vẫn phải dừng đúng tại MAX_VISITED_UIA_NODES (256), không duyệt vô hạn.
    let mut visits = 0usize;
    for _ in 0..1_000 {
        if !budget.try_visit(t0) {
            break;
        }
        visits += 1;
    }
    assert_eq!(visits, MAX_VISITED_UIA_NODES);
    assert_eq!(budget.visited(), MAX_VISITED_UIA_NODES);
    assert_eq!(budget.kept(), 0);
    assert!(!budget.can_enqueue_child(0, 0, t0));

    // Hết ngân sách thời gian phải dừng tức thì ngay cả khi mới thăm 1 node.
    let mut time_budget = TraversalBudget::new(
        MAX_UIA_DEPTH,
        MAX_UIA_NODES,
        MAX_VISITED_UIA_NODES,
        Duration::from_millis(50),
        t0,
    );
    assert!(time_budget.try_visit(t0 + Duration::from_millis(10)));
    assert!(!time_budget.try_visit(t0 + Duration::from_millis(50)));
    assert!(!time_budget.can_enqueue_child(0, 0, t0 + Duration::from_millis(50)));
}

#[test]
fn u20_fifo_quota_uses_monotonic_id_immune_to_clock_rollback() {
    let pool = DatabasePool::new_in_memory().expect("in-memory db");
    let conn = pool.writer.get().unwrap();
    let crypto = EncryptionEngine::new("u20-clock-rollback-key-0123456789");
    let policy = PrivacyPolicy::default();

    let now = 2_000_000_000i64;
    // Bản ghi 1 ghi trước nhưng có đồng hồ bị lệch tương lai (+3600s);
    // bản ghi 2 và 3 ghi sau ở thời điểm `now - 60`, `now`.
    let cases = [
        ("Row #1 (future clock)", now + 3_600),
        ("Row #2 (rolled back)", now - 60),
        ("Row #3 (latest)", now),
    ];
    for (title, ts) in cases {
        let snap = RawUiSnapshot {
            pid: 6000,
            process_name: "notepad.exe".to_string(),
            window_title: title.to_string(),
            nodes: vec![node(title)],
        };
        let PolicyDecision::Allowed(obs) = policy.evaluate_and_sanitize(&snap, 100) else {
            unreachable!();
        };
        insert_observation(&conn, &crypto, &obs, ts).unwrap();
    }

    // Ép trần còn 2 bản ghi: Row #1 (id nhỏ nhất) PHẢI bị xoá trước bất chấp ts_unix lớn hơn.
    let rep =
        prune_expired_and_enforce_quota(&conn, now, DEFAULT_TTL_SECS, 2, 50 * 1024 * 1024).unwrap();
    assert_eq!(rep.quota_deleted, 1);
    let kept = list_recent_observations(&conn, &crypto, 10).unwrap();
    assert_eq!(kept.len(), 2);
    assert_eq!(kept[0].window_title, "Row #3 (latest)");
    assert_eq!(kept[1].window_title, "Row #2 (rolled back)");
}

#[cfg(windows)]
#[test]
fn u20_win_uia_provider_smoke_does_not_panic() {
    use liva_native_core::visual_memory::uia_win::{
        UIA_CAPTURE_BUDGET_MS, WinUiaSnapshotProvider, is_process_handle_elevated_or_inaccessible,
    };
    use std::time::{Duration, Instant};
    use windows::Win32::System::Threading::GetCurrentProcess;

    // Kiểm tra hàm đọc TokenElevation thật trên tiến trình test hiện hành (không lỗi/panic).
    // SAFETY: GetCurrentProcess trả pseudo-handle hợp lệ của chính tiến trình hiện tại.
    let current = unsafe { GetCurrentProcess() };
    let _elevated = is_process_handle_elevated_or_inaccessible(current);

    let policy = PrivacyPolicy::default();
    let provider = WinUiaSnapshotProvider::default();
    let t0 = Instant::now();
    // Chạy UIA chỉ-đọc thật trên cửa sổ hiện hành của Windows (hoặc None nếu headless/bị chặn)
    let res = provider.capture_foreground(&policy, std::process::id());
    let elapsed = t0.elapsed();
    assert!(
        res.is_ok(),
        "WinUiaSnapshotProvider không được lỗi: {res:?}"
    );
    assert!(
        elapsed < Duration::from_millis(UIA_CAPTURE_BUDGET_MS + 1_500),
        "capture_foreground vượt quá ngân sách thời gian hợp lý: {elapsed:?}"
    );
}
