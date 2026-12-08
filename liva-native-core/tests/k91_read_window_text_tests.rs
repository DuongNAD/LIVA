//! Bộ kiểm thử tích hợp & an ninh cho K91 (`cua:read_window_text`, N78).
//!
//! Kiểm chứng toàn bộ các bất biến an ninh của K91:
//! 1. Cửa sổ thường trả chữ đã tẩy bí mật/PII, đi qua đủ 4 lớp `visual_memory/policy.rs`.
//! 2. Cửa sổ trong danh sách chặn (password manager, UAC, ẩn danh, ngân hàng, LIVA, nâng quyền,
//!    tên tiến trình rỗng, danh sách loại trừ bổ sung) bị chặn ở lớp 1 với ĐÚNG 0 lượt gọi UIA.
//! 3. Ô mật khẩu (`is_password`), phần tử ngoài màn hình (`is_offscreen`) và control có nhãn
//!    nhạy cảm (`otp`, `password`, `token`...) bị loại hoàn toàn ở lớp 2.
//! 4. Tẩy bí mật giống khoá API (`sk-...`, `Bearer`, `api_key=...`, CCCD, SĐT VN) ở lớp 3 và
//!    cắt trần `max_chars` + băm BLAKE3 ở lớp 4.
//! 5. Phân quyền `authorization/mod.rs`: cho `TauriDashboard` & `TauriWidget`, từ chối `Telegram`,
//!    `TauriSetup`, không mở trên `NativeMcpServer` / server MCP ngoài và KHÔNG nằm trong `NATIVE_AUTOEXEC`.
//! 6. Không lưu DB, không có vòng nền, độc lập với cờ đồng ý thu thập nền U20, tuân thủ kill-switch.
//! 7. Log chỉ ghi độ dài chữ và số mục bị lọc/tẩy, tuyệt đối không ghi nội dung hay tiêu đề cửa sổ.

use liva_native_core::authorization::{
    AuthorityTier, DynamicToolPruner, Principal, authorize_command, is_known_command,
};
use liva_native_core::commands::cua::read_window_text_with_provider;
use liva_native_core::consent::{self, ConsentRuntimeState};
use liva_native_core::crypto::EncryptionEngine;
use liva_native_core::llm::tool_calling::{ExecPolicy, guard_direct_call};
use liva_native_core::mcp::protocol::CallToolRequest;
use liva_native_core::mcp::server::NativeMcpServer;
use liva_native_core::visual_memory::store::stats as visual_store_stats;
use liva_native_core::visual_memory::uia_win::{
    CapturedWindowText, UiaWalkStats, WindowReadError, WindowTargetMetadata,
};
use liva_native_core::visual_memory::{RawUiSnapshot, UiElementNode};
use liva_native_core::{AppState, CommandPrincipal, db, handle_command_as, stt, tts};
use serde_json::json;
use std::io::Write;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

fn mock_cua_engine() -> liva_cua::CuaEngine {
    let driver = Arc::new(liva_cua::mock::MockCuaDriver::new());
    let cfg = liva_cua::types::CuaConfig {
        permission_mode: liva_cua::types::PermissionMode::Standard,
        kill_switch_enabled: false,
        audit_logging_enabled: false,
        ..Default::default()
    };
    liva_cua::CuaEngine::new_with_driver(cfg, driver)
}

fn create_test_app_state() -> Arc<AppState> {
    let pool = db::DatabasePool::new_in_memory().expect("in-memory db");
    Arc::new(AppState {
        db: pool,
        crypto: EncryptionEngine::new("00000000000000000000000000000000"),
        stt: tokio::sync::Mutex::new(stt::SttManager::new(".")),
        tts: tokio::sync::Mutex::new(None),
        tts_player: tts::audio::TtsAudioPlayer::new(None),
        llm: AppState::mock_llm(),
        vad: tokio::sync::Mutex::new(None),
        denoiser: tokio::sync::Mutex::new(None),
        turn_shadow: tokio::sync::Mutex::new(None),
        aec: tokio::sync::Mutex::new(None),
        mcp_server: Arc::new(NativeMcpServer::new("test_vault")),
        vision: tokio::sync::Mutex::new(liva_native_core::vision::VisionManager::new(
            Arc::new(liva_native_core::vision::capture::MockScreenCapturer::new(
                64,
                64,
                liva_native_core::vision::capture::PixelFormat::Rgba,
            )),
            liva_native_core::vision::VisionConfig::default(),
        )),
        embedder: AppState::empty_embedder(),
        active_recall: Arc::new(liva_native_core::active_recall::ActiveRecallManager::new()),
        cua: AppState::mock_cua(),
    })
}

fn notepad_meta() -> WindowTargetMetadata {
    WindowTargetMetadata {
        hwnd: 0x2026_0001,
        pid: 4242,
        process_name: "notepad.exe".to_string(),
        window_title: "ghi_chu_du_an.txt - Notepad".to_string(),
        elevated_or_inaccessible: false,
    }
}

fn visible_node(name: &str, value: Option<&str>) -> UiElementNode {
    UiElementNode {
        name: name.to_string(),
        value: value.map(str::to_string),
        is_password: false,
        is_offscreen: false,
        control_type: "Document".to_string(),
        automation_id: String::new(),
    }
}

#[tokio::test]
async fn k91_cua_so_thuong_tra_chu_da_tay() {
    let cua = mock_cua_engine();
    let uia_calls = Arc::new(AtomicUsize::new(0));
    let uia_calls_inner = Arc::clone(&uia_calls);

    let fake_openai = "sk-k91fakekey0123456789abcdefgh";
    let fake_anthropic = "sk-ant-k91fakekey0123456789abcd";
    let fake_bearer = "Bearer eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9_fake_tok";
    let fake_phone = "0912345678";
    let fake_cccd = "001098012345";

    let res = read_window_text_with_provider(
        &cua,
        json!({}),
        999_999,
        |hwnd_opt, hint_opt| async move {
            assert!(hwnd_opt.is_none());
            assert!(hint_opt.is_none());
            Ok(notepad_meta())
        },
        move |meta, _policy| {
            let calls = Arc::clone(&uia_calls_inner);
            async move {
                calls.fetch_add(1, Ordering::SeqCst);
                Ok(CapturedWindowText {
                    hwnd: meta.hwnd,
                    snapshot: RawUiSnapshot {
                        pid: meta.pid,
                        process_name: meta.process_name,
                        window_title: meta.window_title,
                        nodes: vec![visible_node(
                            "Text Editor",
                            Some(&format!(
                                "Ghi chú cuộc họp K91 ngày mai.\n\
                                 Khoá mẫu 1: {fake_openai}\n\
                                 Khoá mẫu 2: {fake_anthropic}\n\
                                 Header: {fake_bearer}\n\
                                 SĐT: {fake_phone}, CCCD: {fake_cccd}"
                            )),
                        )],
                    },
                    uia_stats: UiaWalkStats {
                        visited_nodes: 12,
                        ..Default::default()
                    },
                })
            }
        },
    )
    .await
    .expect("cửa sổ Notepad thường phải đọc được");

    assert_eq!(uia_calls.load(Ordering::SeqCst), 1);
    assert_eq!(res["persisted"], json!(false));
    assert_eq!(res["window"]["process_name"], json!("notepad.exe"));
    assert_eq!(res["window"]["title"], json!("ghi_chu_du_an.txt - Notepad"));

    let text = res["text"].as_str().expect("text must be string");
    assert!(
        text.contains("Ghi chú cuộc họp K91 ngày mai."),
        "nội dung thường phải được giữ nguyên: {text}"
    );
    for leaked in [fake_openai, fake_anthropic, fake_phone, fake_cccd] {
        assert!(
            !text.contains(leaked),
            "chuỗi bí mật/PII {leaked} không được lọt ra kết quả: {text}"
        );
    }
    assert!(text.contains("[REDACTED_API_KEY]"), "text={text}");
    assert!(text.contains("[REDACTED_ANTHROPIC_KEY]"), "text={text}");
    assert!(text.contains("[REDACTED_BEARER_TOKEN]"), "text={text}");
    assert!(text.contains("[REDACTED_PHONE]"), "text={text}");
    assert!(text.contains("[REDACTED_CCCD]"), "text={text}");

    let hash = res["content_hash"].as_str().expect("content_hash string");
    assert_eq!(hash.len(), 64, "BLAKE3 hex phải dài 64 ký tự");
    assert!(res["stats"]["redacted_items"].as_u64().unwrap_or(0) >= 1);
    assert_eq!(
        res["stats"]["text_chars"].as_u64().unwrap_or(0) as usize,
        text.chars().count()
    );

    // Truyền đồng thời cả `hwnd` và `window` phải bị từ chối trước khi đọc cửa sổ
    let both_err = read_window_text_with_provider(
        &cua,
        json!({ "hwnd": 1234, "window": "notepad" }),
        999_999,
        |_, _| async { unreachable!("không được tra cửa sổ khi tham số mâu thuẫn") },
        |_, _| async { unreachable!("không được gọi UIA khi tham số mâu thuẫn") },
    )
    .await
    .expect_err("truyền cả hwnd và window phải lỗi");
    assert!(both_err.contains("invalid_parameter"), "{both_err}");
}

#[tokio::test]
async fn k91_cua_so_chan_khong_bao_gio_goi_uia() {
    let cua = mock_cua_engine();
    let self_pid = 7777u32;

    let blocked_cases: Vec<(&str, WindowTargetMetadata, serde_json::Value)> = vec![
        (
            "1password",
            WindowTargetMetadata {
                hwnd: 1,
                pid: 1001,
                process_name: "1Password.exe".into(),
                window_title: "1Password Vault".into(),
                elevated_or_inaccessible: false,
            },
            json!({}),
        ),
        (
            "keepass",
            WindowTargetMetadata {
                hwnd: 2,
                pid: 1002,
                process_name: r"C:\Program Files\KeePass\KeePass.exe".into(),
                window_title: "Database.kdbx".into(),
                elevated_or_inaccessible: false,
            },
            json!({}),
        ),
        (
            "bitwarden",
            WindowTargetMetadata {
                hwnd: 3,
                pid: 1003,
                process_name: "bitwarden.exe".into(),
                window_title: "My Vault".into(),
                elevated_or_inaccessible: false,
            },
            json!({}),
        ),
        (
            "uac_consent",
            WindowTargetMetadata {
                hwnd: 4,
                pid: 1004,
                process_name: "consent.exe".into(),
                window_title: "User Account Control".into(),
                elevated_or_inaccessible: false,
            },
            json!({}),
        ),
        (
            "incognito_title",
            WindowTargetMetadata {
                hwnd: 5,
                pid: 1005,
                process_name: "chrome.exe".into(),
                window_title: "New Tab - Google Chrome (Incognito)".into(),
                elevated_or_inaccessible: false,
            },
            json!({}),
        ),
        (
            "inprivate_title",
            WindowTargetMetadata {
                hwnd: 6,
                pid: 1006,
                process_name: "msedge.exe".into(),
                window_title: "InPrivate - Microsoft Edge".into(),
                elevated_or_inaccessible: false,
            },
            json!({}),
        ),
        (
            "banking_title",
            WindowTargetMetadata {
                hwnd: 7,
                pid: 1007,
                process_name: "msedge.exe".into(),
                window_title: "Vietcombank Digibank - Chuyển khoản".into(),
                elevated_or_inaccessible: false,
            },
            json!({}),
        ),
        (
            "self_pid",
            WindowTargetMetadata {
                hwnd: 8,
                pid: self_pid,
                process_name: "some_host.exe".into(),
                window_title: "Lyra Dashboard".into(),
                elevated_or_inaccessible: false,
            },
            json!({}),
        ),
        (
            "other_liva_process",
            WindowTargetMetadata {
                hwnd: 9,
                pid: 1009,
                process_name: "liva-desktop.exe".into(),
                window_title: "Lyra".into(),
                elevated_or_inaccessible: false,
            },
            json!({}),
        ),
        (
            "unknown_empty_process",
            WindowTargetMetadata {
                hwnd: 10,
                pid: 1010,
                process_name: "   ".into(),
                window_title: "Bình thường".into(),
                elevated_or_inaccessible: false,
            },
            json!({}),
        ),
        (
            "elevated_process",
            WindowTargetMetadata {
                hwnd: 11,
                pid: 1011,
                process_name: "notepad.exe".into(),
                window_title: "Administrator: Notepad".into(),
                elevated_or_inaccessible: true,
            },
            json!({}),
        ),
        (
            "user_excluded_app",
            WindowTargetMetadata {
                hwnd: 12,
                pid: 1012,
                process_name: "private_ledger.exe".into(),
                window_title: "Sổ cái nội bộ".into(),
                elevated_or_inaccessible: false,
            },
            json!({ "excluded_apps": ["private_ledger.exe"] }),
        ),
        (
            "user_excluded_title_keyword",
            WindowTargetMetadata {
                hwnd: 13,
                pid: 1013,
                process_name: "notepad.exe".into(),
                window_title: "Hop dong mat 2026 - Notepad".into(),
                elevated_or_inaccessible: false,
            },
            json!({ "excluded_title_keywords": ["hop dong mat"] }),
        ),
    ];

    let total_uia_calls = Arc::new(AtomicUsize::new(0));
    for (case_name, meta, payload) in blocked_cases {
        let uia_counter = Arc::clone(&total_uia_calls);
        let err = read_window_text_with_provider(
            &cua,
            payload,
            self_pid,
            move |_, _| async move { Ok(meta) },
            move |_, _| {
                let c = Arc::clone(&uia_counter);
                async move {
                    c.fetch_add(1, Ordering::SeqCst);
                    Err(WindowReadError::Platform(
                        "BUG: UIA không bao giờ được gọi cho cửa sổ bị chặn".into(),
                    ))
                }
            },
        )
        .await
        .expect_err(&format!("ca '{case_name}' bắt buộc phải bị chặn ở lớp 1"));

        assert!(
            err.contains("window_blocked"),
            "ca '{case_name}' phải trả mã window_blocked, nhận được: {err}"
        );
    }

    assert_eq!(
        total_uia_calls.load(Ordering::SeqCst),
        0,
        "Mọi cửa sổ thuộc danh sách chặn phải có ĐÚNG 0 lượt gọi tới UIA"
    );
}

#[tokio::test]
async fn k91_bo_qua_o_mat_khau_va_phan_ngoai_man_hinh() {
    let cua = mock_cua_engine();

    let res = read_window_text_with_provider(
        &cua,
        json!({ "window": "notepad" }),
        999_999,
        |_hwnd, hint| async move {
            assert_eq!(hint.as_deref(), Some("notepad"));
            Ok(notepad_meta())
        },
        |meta, _policy| async move {
            Ok(CapturedWindowText {
                hwnd: meta.hwnd,
                snapshot: RawUiSnapshot {
                    pid: meta.pid,
                    process_name: meta.process_name,
                    window_title: meta.window_title,
                    nodes: vec![
                        visible_node("Nội dung công khai cần đọc", Some("Dòng chữ hợp lệ 123")),
                        UiElementNode {
                            name: "Ô đăng nhập".to_string(),
                            value: Some("MatKhauSieuBiMat!2026".to_string()),
                            is_password: true,
                            is_offscreen: false,
                            control_type: "Edit".to_string(),
                            automation_id: "field_a".to_string(),
                        },
                        UiElementNode {
                            name: "HiddenOffscreenLabel".to_string(),
                            value: Some("DuLieuNgoaiManHinhKhongDuocDoc".to_string()),
                            is_password: false,
                            is_offscreen: true,
                            control_type: "Text".to_string(),
                            automation_id: "offscreen_1".to_string(),
                        },
                        UiElementNode {
                            name: "Mã xác thực".to_string(),
                            value: Some("948271".to_string()),
                            is_password: false,
                            is_offscreen: false,
                            control_type: "Edit".to_string(),
                            automation_id: "otp_code_box".to_string(),
                        },
                    ],
                },
                uia_stats: UiaWalkStats::default(),
            })
        },
    )
    .await
    .expect("cửa sổ thường phải đọc được phần chữ hợp lệ");

    let text = res["text"].as_str().expect("text string");
    assert!(text.contains("Nội dung công khai cần đọc"), "text={text}");
    assert!(text.contains("Dòng chữ hợp lệ 123"), "text={text}");

    for forbidden in [
        "MatKhauSieuBiMat!2026",
        "HiddenOffscreenLabel",
        "DuLieuNgoaiManHinhKhongDuocDoc",
        "948271",
    ] {
        assert!(
            !text.contains(forbidden),
            "node nhạy cảm/mật khẩu/ngoài màn hình '{forbidden}' không được lọt vào text: {text}"
        );
    }

    assert_eq!(res["stats"]["filtered_items"], json!(3));
    assert_eq!(res["stats"]["password_nodes_skipped"], json!(1));
    assert_eq!(res["stats"]["offscreen_nodes_skipped"], json!(1));
    assert_eq!(res["stats"]["sensitive_keyword_nodes_skipped"], json!(1));
}

#[tokio::test]
async fn k91_cat_tran_max_chars_va_bam_blake3() {
    let cua = mock_cua_engine();
    let long_body = "A".repeat(4_000);

    let res = read_window_text_with_provider(
        &cua,
        json!({ "max_chars": 120 }),
        999_999,
        |_, _| async { Ok(notepad_meta()) },
        move |meta, _policy| {
            let body = long_body.clone();
            async move {
                Ok(CapturedWindowText {
                    hwnd: meta.hwnd,
                    snapshot: RawUiSnapshot {
                        pid: meta.pid,
                        process_name: meta.process_name,
                        window_title: meta.window_title,
                        nodes: vec![visible_node("Editor", Some(&body))],
                    },
                    uia_stats: UiaWalkStats::default(),
                })
            }
        },
    )
    .await
    .expect("đọc có cắt trần phải thành công");

    let text = res["text"].as_str().expect("text string");
    assert!(
        text.chars().count() <= 120,
        "text phải cắt trần <= 120 ký tự, thực tế: {}",
        text.chars().count()
    );
    assert_eq!(res["stats"]["truncated"], json!(true));
    assert_eq!(res["content_hash"].as_str().map(str::len), Some(64));
}

#[tokio::test]
async fn k91_toctou_doi_tab_nhay_cam_giua_chung_bi_chan_o_buoc_4() {
    let cua = mock_cua_engine();

    let err = read_window_text_with_provider(
        &cua,
        json!({}),
        999_999,
        |_, _| async {
            Ok(WindowTargetMetadata {
                hwnd: 0x5555,
                pid: 4242,
                process_name: "msedge.exe".into(),
                window_title: "Tài liệu kỹ thuật - Microsoft Edge".into(),
                elevated_or_inaccessible: false,
            })
        },
        |meta, _| async move {
            // Mô phỏng đổi tab sang ngân hàng giữa lúc duyệt UIA
            Ok(CapturedWindowText {
                hwnd: meta.hwnd,
                snapshot: RawUiSnapshot {
                    pid: meta.pid,
                    process_name: meta.process_name,
                    window_title: "Techcombank Internet Banking - Đăng nhập".into(),
                    nodes: vec![visible_node("Số dư", Some("999000000"))],
                },
                uia_stats: UiaWalkStats::default(),
            })
        },
    )
    .await
    .expect_err("đổi sang tiêu đề nhạy cảm giữa chừng phải bị chặn ở bước 4");

    assert!(err.contains("window_blocked"), "{err}");
    assert!(err.contains("sensitive_window_title"), "{err}");
}

#[tokio::test]
async fn k91_phan_quyen_tu_choi_telegram_setup_va_mcp_ngoai() {
    let cmd = "cua:read_window_text";
    assert!(is_known_command(cmd));
    assert!(authorize_command(CommandPrincipal::TauriDashboard, cmd).is_ok());
    assert!(authorize_command(CommandPrincipal::TauriWidget, cmd).is_ok());
    assert!(authorize_command(CommandPrincipal::TauriSetup, cmd).is_err());
    assert!(authorize_command(CommandPrincipal::Telegram, cmd).is_err());

    // Kiểm tra end-to-end qua `handle_command_as`: Telegram & TauriSetup bị chặn ngay cổng phân quyền
    let state = create_test_app_state();
    for denied in [CommandPrincipal::Telegram, CommandPrincipal::TauriSetup] {
        let err = handle_command_as(denied, state.clone(), cmd, json!({}), None, None)
            .await
            .expect_err(&format!("{denied:?} phải bị chặn khi gọi {cmd}"));
        assert!(
            err.contains("not authorized"),
            "{denied:?} lỗi bất ngờ: {err}"
        );
    }

    // Không phơi ra NativeMcpServer và không thể gọi qua MCP nội bộ hay server MCP ngoài
    let mcp = NativeMcpServer::new("test_vault");
    let tool_names: Vec<String> = mcp.list_tools().tools.into_iter().map(|t| t.name).collect();
    assert!(
        !tool_names.iter().any(|n| n.contains("read_window_text")),
        "K91 không được đăng ký read_window_text vào NativeMcpServer::list_tools: {tool_names:?}"
    );
    for candidate in [
        "cua:read_window_text",
        "cua_read_window_text",
        "read_window_text",
    ] {
        let call_res = mcp
            .call_tool(CallToolRequest {
                name: candidate.to_string(),
                arguments: json!({}),
            })
            .await;
        assert!(
            call_res.is_err(),
            "NativeMcpServer phải từ chối {candidate}, nhận được: {call_res:?}"
        );

        assert_eq!(
            ExecPolicy::default_for_tool("external-mcp", candidate),
            ExecPolicy::ProposeOnly,
            "server MCP ngoài không được auto-exec {candidate}"
        );
        assert!(
            guard_direct_call("external-mcp", candidate).is_err(),
            "guard_direct_call phải chặn server MCP ngoài gọi {candidate}"
        );
        assert_eq!(
            ExecPolicy::default_for_tool("native", candidate),
            ExecPolicy::ProposeOnly,
            "K91 không được đưa {candidate} vào NATIVE_AUTOEXEC"
        );
    }

    // DynamicToolPruner: phân loại Owner-only, chặn KnownContact và UntrustedExternal
    assert_eq!(
        DynamicToolPruner::classify_tool_requirement(cmd),
        AuthorityTier::Owner
    );
    let untrusted = Principal::UntrustedExternal {
        channel_id: "telegram".into(),
        sender_address: "external_user".into(),
        is_public_channel: false,
    };
    let catalog = vec![liva_native_core::llm::tool_calling::CatalogTool {
        server: "external-mcp".into(),
        name: cmd.into(),
        description: "read window".into(),
        input_schema: json!({}),
        embed_extra: String::new(),
    }];
    assert!(
        DynamicToolPruner::prune_tools(&catalog, &untrusted).is_empty(),
        "UntrustedExternal không bao giờ được nhìn thấy cua:read_window_text"
    );

    // Kiểm tra tĩnh: `llm/tool_calling.rs` không đưa `read_window_text` vào `NATIVE_AUTOEXEC`
    let tool_calling_src = include_str!("../src/llm/tool_calling.rs");
    let autoexec_block = tool_calling_src
        .split("const NATIVE_AUTOEXEC")
        .nth(1)
        .expect("NATIVE_AUTOEXEC block")
        .split("];")
        .next()
        .expect("NATIVE_AUTOEXEC end");
    assert!(
        !autoexec_block.contains("read_window_text"),
        "K91 tuyệt đối không được đưa read_window_text vào NATIVE_AUTOEXEC"
    );
}

#[tokio::test]
async fn k91_khong_luu_db_doc_lap_voi_consent_u20_va_tuan_thu_kill_switch() {
    let state = create_test_app_state();
    let cua = mock_cua_engine();

    // 1. Cờ U20 đang TẮT (`granted == false`): lời gọi trực tiếp `cua:read_window_text` vẫn chạy,
    //    KHÔNG bật U20 và KHÔNG lưu bất kỳ dòng nào xuống bảng `visual_observations`.
    let tmp_dir = tempfile::tempdir().expect("tempdir");
    let consent_path = tmp_dir.path().join("consent.json");
    let runtime = ConsentRuntimeState::new();
    assert!(!consent::is_effectively_allowed_for_with_runtime(
        &consent_path,
        &runtime
    ));

    let res = read_window_text_with_provider(
        &cua,
        json!({}),
        999_999,
        |_, _| async { Ok(notepad_meta()) },
        |meta, _| async move {
            Ok(CapturedWindowText {
                hwnd: meta.hwnd,
                snapshot: RawUiSnapshot {
                    pid: meta.pid,
                    process_name: meta.process_name,
                    window_title: meta.window_title,
                    nodes: vec![visible_node("Ghi chú tạm", Some("Không được lưu vào DB"))],
                },
                uia_stats: UiaWalkStats::default(),
            })
        },
    )
    .await
    .expect("lời gọi trực tiếp phải hoạt động kể cả khi U20 đang tắt");
    assert_eq!(res["persisted"], json!(false));

    // U20 vẫn tắt nguyên vẹn và DB vẫn 0 dòng
    assert!(!consent::is_effectively_allowed_for_with_runtime(
        &consent_path,
        &runtime
    ));
    assert!(!runtime.capture_active_flag());
    let conn = state.db.writer.get().expect("db conn");
    let db_stats = visual_store_stats(&conn).expect("visual_observations stats");
    assert_eq!(
        db_stats.rows, 0,
        "cua:read_window_text tuyệt đối không được ghi dòng nào xuống visual_observations"
    );

    // 2. Ngược lại: bật cờ U20 (`granted == true`) KHÔNG thay cho quyền gọi trực tiếp của Telegram
    //    và KHÔNG bỏ qua hàng rào lớp 1.
    consent::grant_at_with_runtime(&consent_path, &runtime).expect("grant u20");
    assert!(consent::is_effectively_allowed_for_with_runtime(
        &consent_path,
        &runtime
    ));
    assert!(authorize_command(CommandPrincipal::Telegram, "cua:read_window_text").is_err());

    // 3. Kill-switch đang kích hoạt phải chặn ngay lập tức với 0 lượt gọi UIA.
    cua.trigger_emergency_halt().expect("halt");
    let halt_err = read_window_text_with_provider(
        &cua,
        json!({}),
        999_999,
        |_, _| async { unreachable!("halt phải chặn trước khi đọc metadata cửa sổ") },
        |_, _| async { unreachable!("halt phải chặn trước khi gọi UIA") },
    )
    .await
    .expect_err("emergency halt phải chặn cua:read_window_text");
    assert!(halt_err.contains("emergency_halt"), "{halt_err}");

    // 4. Kiểm tra tĩnh đường thực thi `read_window_text` trong `commands/cua.rs`:
    //    không ghi DB, không vòng nền, không hook, không giả lập đầu vào.
    let cua_src = include_str!("../src/commands/cua.rs");
    let section = cua_src
        .split("async fn read_window_text(")
        .nth(1)
        .expect("read_window_text function")
        .split("#[cfg(test)]")
        .next()
        .expect("read_window_text body");
    let code_only: String = section
        .lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");
    for forbidden in [
        "insert_observation",
        "visual_observations",
        "grant_at",
        "SetWindowsHookEx",
        "WH_KEYBOARD_LL",
        "tokio::spawn(",
        "execute_action",
        "dispatch_action",
        "SendInput",
        "SetForegroundWindow",
        "SetFocus",
    ] {
        assert!(
            !code_only.contains(forbidden),
            "đường mã cua:read_window_text tuyệt đối không được chứa {forbidden}"
        );
    }
}

#[derive(Clone, Default)]
struct SharedLogBuffer(Arc<Mutex<Vec<u8>>>);

struct SharedLogWriter(Arc<Mutex<Vec<u8>>>);

impl Write for SharedLogWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let mut guard = self.0.lock().expect("log buffer mutex");
        guard.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for SharedLogBuffer {
    type Writer = SharedLogWriter;

    fn make_writer(&'a self) -> Self::Writer {
        SharedLogWriter(Arc::clone(&self.0))
    }
}

#[test]
fn k91_log_chi_ghi_do_dai_va_so_muc_bi_loc_khong_ghi_noi_dung() {
    let log_buf = SharedLogBuffer::default();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::INFO)
        .with_ansi(false)
        .with_writer(log_buf.clone())
        .finish();

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("current-thread rt");

    let canary_body = "CANARY_WINDOW_BODY_K91_DO_NOT_LOG_987654";
    let canary_title = "CANARY_WINDOW_TITLE_K91_DO_NOT_LOG";
    let canary_secret = "sk-k91canarysecret1234567890abcdef";
    let canary_bank_title = "Vietcombank Digibank CANARY_BANK_TITLE_999";

    tracing::subscriber::with_default(subscriber, || {
        rt.block_on(async {
            let cua = mock_cua_engine();

            // 1. Cửa sổ hợp lệ
            let ok = read_window_text_with_provider(
                &cua,
                json!({}),
                999_999,
                |_, _| async move {
                    Ok(WindowTargetMetadata {
                        hwnd: 0x9001,
                        pid: 4242,
                        process_name: "notepad.exe".into(),
                        window_title: canary_title.into(),
                        elevated_or_inaccessible: false,
                    })
                },
                move |meta, _| async move {
                    Ok(CapturedWindowText {
                        hwnd: meta.hwnd,
                        snapshot: RawUiSnapshot {
                            pid: meta.pid,
                            process_name: meta.process_name,
                            window_title: meta.window_title,
                            nodes: vec![
                                visible_node(canary_body, Some(canary_secret)),
                                UiElementNode {
                                    name: "pwd".into(),
                                    value: Some("CANARY_PASSWORD_NEVER_LOG".into()),
                                    is_password: true,
                                    is_offscreen: false,
                                    control_type: "Edit".into(),
                                    automation_id: String::new(),
                                },
                            ],
                        },
                        uia_stats: UiaWalkStats::default(),
                    })
                },
            )
            .await
            .expect("allowed read");
            assert_eq!(ok["persisted"], json!(false));

            // 2. Cửa sổ bị chặn
            let _ = read_window_text_with_provider(
                &cua,
                json!({}),
                999_999,
                |_, _| async move {
                    Ok(WindowTargetMetadata {
                        hwnd: 0x9002,
                        pid: 4243,
                        process_name: "msedge.exe".into(),
                        window_title: canary_bank_title.into(),
                        elevated_or_inaccessible: false,
                    })
                },
                |_, _| async { unreachable!("blocked before UIA") },
            )
            .await
            .expect_err("bank window blocked");
        });
    });

    let logs = String::from_utf8_lossy(&log_buf.0.lock().expect("lock")).into_owned();
    assert!(
        logs.contains("text_chars="),
        "log phải ghi độ dài chữ `text_chars=`: {logs}"
    );
    assert!(
        logs.contains("filtered_items=1"),
        "log phải ghi số mục bị lọc `filtered_items=1`: {logs}"
    );
    assert!(
        logs.contains("redacted_items=1"),
        "log phải ghi số mục bị tẩy `redacted_items=1`: {logs}"
    );
    assert!(
        logs.contains("reason_code=\"sensitive_window_title\"")
            || logs.contains("reason_code=sensitive_window_title"),
        "log chặn chỉ được ghi mã phân loại: {logs}"
    );

    for leaked in [
        canary_body,
        canary_title,
        canary_secret,
        "CANARY_PASSWORD_NEVER_LOG",
        canary_bank_title,
        "Vietcombank",
    ] {
        assert!(
            !logs.contains(leaked),
            "log tuyệt đối không được chứa nội dung/tiêu đề/bí mật '{leaked}': {logs}"
        );
    }
}
