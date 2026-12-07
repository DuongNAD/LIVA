//! Hermetic integration tests for `commands/voice.rs` IPC handlers that touch
//! environment variables (`LIVA_VIENEU_MODEL_DIR`, `LIVA_VIENEU_CUSTOM_VOICES_PATH`,
//! `LIVA_HOME`, `LIVA_TTS_VIENEU`, `LIVA_TTS_PIPER_DIR`), isolated `liva-config.json`,
//! or an unloaded `TtsManager`.
//!
//! Every test here acquires `crate::common::TEST_ENV_LOCK` and restores process
//! env/cwd via an RAII `Drop` guard so no test ever races or touches the repository's
//! `data/liva-config.json`.

use base64::Engine;
use liva_native_core::crypto::EncryptionEngine;
use liva_native_core::tts::vieneu::enroll::MAX_WAV_BYTES;
use liva_native_core::{AppState, CommandPrincipal, db, handle_command_as, stt, tts};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

struct IsolatedVoiceEnv {
    root: PathBuf,
    cwd_prev: PathBuf,
    saved_env: Vec<(&'static str, Option<String>)>,
}

impl IsolatedVoiceEnv {
    fn new(tag: &str) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "liva_c57_voice_{tag}_{}_{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&root);
        let work_cwd = root.join("cwd_isolated");
        let home_dir = root.join("home");
        let model_dir = root.join("vieneu_models");
        let piper_dir = root.join("empty_piper");
        let custom_path = home_dir.join("data").join("vieneu_custom_voices.json");

        std::fs::create_dir_all(&work_cwd).expect("create isolated cwd");
        std::fs::create_dir_all(home_dir.join("data")).expect("create isolated LIVA_HOME/data");
        std::fs::create_dir_all(&model_dir).expect("create isolated vieneu model dir");
        std::fs::create_dir_all(&piper_dir).expect("create isolated empty piper dir");

        let cwd_prev = std::env::current_dir().expect("read current_dir");
        std::env::set_current_dir(&work_cwd).expect("switch to isolated cwd");

        let pairs: Vec<(&'static str, String)> = vec![
            ("LIVA_HOME", home_dir.to_string_lossy().into_owned()),
            (
                "LIVA_VIENEU_MODEL_DIR",
                model_dir.to_string_lossy().into_owned(),
            ),
            (
                "LIVA_VIENEU_CUSTOM_VOICES_PATH",
                custom_path.to_string_lossy().into_owned(),
            ),
            ("LIVA_TTS_VIENEU", "0".to_string()),
            (
                "LIVA_TTS_PIPER_DIR",
                piper_dir.to_string_lossy().into_owned(),
            ),
        ];

        let mut saved_env = Vec::with_capacity(pairs.len());
        for (k, v) in pairs {
            saved_env.push((k, std::env::var(k).ok()));
            // SAFETY: serialized via `crate::common::TEST_ENV_LOCK`.
            unsafe { std::env::set_var(k, v) };
        }

        Self {
            root,
            cwd_prev,
            saved_env,
        }
    }

    fn model_dir(&self) -> PathBuf {
        self.root.join("vieneu_models")
    }

    fn config_path(&self) -> PathBuf {
        self.root.join("home").join("data").join("liva-config.json")
    }

    fn custom_voices_path(&self) -> PathBuf {
        self.root
            .join("home")
            .join("data")
            .join("vieneu_custom_voices.json")
    }

    fn write_presets(&self) {
        let presets = json!({
            "default_voice": "Trúc Ly",
            "presets": {
                "Trúc Ly": {
                    "description": "Nữ · Miền Nam",
                    "gender": "female",
                    "region": "Nam",
                    "style": "tu_nhien",
                    "speaker_emb": vec![0.1f32; 192],
                    "codes": [[1, 2, 3, 4]]
                },
                "Phạm Tuyên": {
                    "description": "Nam · Miền Bắc",
                    "gender": "male",
                    "region": "Bắc",
                    "style": "tu_nhien",
                    "speaker_emb": vec![0.2f32; 192],
                    "codes": [[5, 6, 7, 8]]
                }
            }
        });
        std::fs::write(
            self.model_dir().join("voices_v3_turbo.json"),
            serde_json::to_string_pretty(&presets).expect("serialize presets"),
        )
        .expect("write synthetic voices_v3_turbo.json");
    }

    fn write_config(&self, value: &Value) {
        std::fs::write(
            self.config_path(),
            serde_json::to_string_pretty(value).expect("serialize config"),
        )
        .expect("write isolated liva-config.json");
    }

    fn read_config(&self) -> Value {
        let raw = std::fs::read_to_string(self.config_path()).expect("read isolated config");
        serde_json::from_str(&raw).expect("parse isolated config")
    }
}

impl Drop for IsolatedVoiceEnv {
    fn drop(&mut self) {
        let _ = std::env::set_current_dir(&self.cwd_prev);
        for (k, prev) in self.saved_env.drain(..) {
            // SAFETY: serialized via `crate::common::TEST_ENV_LOCK`.
            unsafe {
                match prev {
                    Some(v) => std::env::set_var(k, v),
                    None => std::env::remove_var(k),
                }
            }
        }
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn state_with_optional_tts(tts_mgr: Option<tts::TtsManager>) -> Arc<AppState> {
    let db = db::DatabasePool::new_in_memory().expect("in-memory database");
    let stt_manager = stt::SttManager::new("non-existent-model");
    let mock_capturer = Arc::new(liva_native_core::vision::capture::MockScreenCapturer::new(
        64,
        64,
        liva_native_core::vision::capture::PixelFormat::Rgba,
    ));

    let tts_player = tts_mgr
        .as_ref()
        .map(|m| m.player.clone())
        .unwrap_or_else(|| tts::audio::TtsAudioPlayer::new(None));

    Arc::new(AppState {
        db,
        crypto: EncryptionEngine::new("00000000000000000000000000000000"),
        stt: tokio::sync::Mutex::new(stt_manager),
        tts: tokio::sync::Mutex::new(tts_mgr),
        tts_player,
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

fn unloaded_tts_manager(root: &Path) -> tts::TtsManager {
    tts::TtsManager::new(root.join("missing_kokoro.onnx"), vec![], None)
        .expect("lazy TtsManager construction must succeed without ONNX files")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn voice_ipc_set_language_dong_bo_ca_stt_va_tts() {
    let _lock = crate::common::TEST_ENV_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let env = IsolatedVoiceEnv::new("set_lang");
    let state = state_with_optional_tts(Some(unloaded_tts_manager(&env.root)));

    let res = handle_command_as(
        CommandPrincipal::TauriDashboard,
        Arc::clone(&state),
        "voice:set_language",
        json!({ "language": "en" }),
        None,
        None,
    )
    .await
    .expect("set_language en must succeed");
    assert_eq!(res, json!({ "success": true, "language": "en" }));
    assert_eq!(state.stt.lock().await.language(), "en");
    assert_eq!(
        state.tts.lock().await.as_ref().expect("tts").language(),
        "en"
    );

    // Invalid language must error and leave BOTH STT and TTS untouched.
    let err = handle_command_as(
        CommandPrincipal::TauriDashboard,
        Arc::clone(&state),
        "voice:set_language",
        json!({ "language": "zz-BAD" }),
        None,
        None,
    )
    .await
    .expect_err("unsupported language must fail");
    assert!(err.contains("Unsupported STT language"), "got: {err}");
    assert_eq!(state.stt.lock().await.language(), "en");
    assert_eq!(
        state.tts.lock().await.as_ref().expect("tts").language(),
        "en"
    );

    let res_vi = handle_command_as(
        CommandPrincipal::TauriDashboard,
        Arc::clone(&state),
        "voice:set_language",
        json!({ "language": "vi" }),
        None,
        None,
    )
    .await
    .expect("set_language vi must succeed");
    assert_eq!(res_vi, json!({ "success": true, "language": "vi" }));
    assert_eq!(state.stt.lock().await.language(), "vi");
    assert_eq!(
        state.tts.lock().await.as_ref().expect("tts").language(),
        "vi"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn voice_ipc_list_va_set_vieneu_voice_thieu_model_va_giong_la() {
    let _lock = crate::common::TEST_ENV_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let env = IsolatedVoiceEnv::new("vieneu_err");
    env.write_config(&json!({ "tts": { "vieneuEnabled": false, "vieneuVoice": "GocCu" } }));
    let state = state_with_optional_tts(Some(unloaded_tts_manager(&env.root)));

    // 1. Missing voices_v3_turbo.json -> list_vieneu_voices returns empty list cleanly.
    let empty_list = handle_command_as(
        CommandPrincipal::TauriDashboard,
        Arc::clone(&state),
        "voice:list_vieneu_voices",
        json!({}),
        None,
        None,
    )
    .await
    .expect("missing voices catalogue must return empty list cleanly");
    assert_eq!(empty_list["voices"], json!([]));
    assert_eq!(empty_list["enabled"], json!(false));
    assert_eq!(empty_list["current"], Value::Null);

    // 2. Missing catalogue -> set_vieneu_voice with voice name fails BEFORE writing config.
    let missing_cat_err = handle_command_as(
        CommandPrincipal::TauriDashboard,
        Arc::clone(&state),
        "voice:set_vieneu_voice",
        json!({ "voice": "Trúc Ly" }),
        None,
        None,
    )
    .await
    .expect_err("set_vieneu_voice without catalogue must fail");
    assert!(
        missing_cat_err.contains("không có trong danh mục"),
        "got: {missing_cat_err}"
    );
    assert_eq!(env.read_config()["tts"]["vieneuVoice"], json!("GocCu"));

    // 2b. Corrupt voices_v3_turbo.json -> list_vieneu_voices & set_vieneu_voice return clean Err.
    std::fs::write(env.model_dir().join("voices_v3_turbo.json"), b"{bad json")
        .expect("write corrupt voices json");
    let corrupt_list_err = handle_command_as(
        CommandPrincipal::TauriDashboard,
        Arc::clone(&state),
        "voice:list_vieneu_voices",
        json!({}),
        None,
        None,
    )
    .await
    .expect_err("corrupt voices json must fail cleanly");
    assert!(!corrupt_list_err.is_empty());
    let corrupt_set_err = handle_command_as(
        CommandPrincipal::TauriDashboard,
        Arc::clone(&state),
        "voice:set_vieneu_voice",
        json!({ "voice": "Trúc Ly" }),
        None,
        None,
    )
    .await
    .expect_err("set_vieneu_voice with corrupt catalogue must fail");
    assert!(!corrupt_set_err.is_empty());
    assert_eq!(env.read_config()["tts"]["vieneuVoice"], json!("GocCu"));

    // 3. Valid catalogue -> unknown voice is rejected BEFORE touching config.
    env.write_presets();
    let unknown_err = handle_command_as(
        CommandPrincipal::TauriDashboard,
        Arc::clone(&state),
        "voice:set_vieneu_voice",
        json!({ "voice": "GiongKhongTonTai" }),
        None,
        None,
    )
    .await
    .expect_err("unknown voice must fail");
    assert!(
        unknown_err.contains("không có trong danh mục"),
        "got: {unknown_err}"
    );
    assert_eq!(
        env.read_config()["tts"]["vieneuVoice"],
        json!("GocCu"),
        "unknown voice must never be persisted to liva-config.json"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn voice_ipc_set_vieneu_voice_luu_cau_hinh_tat_ngay_va_loi_khi_bat_thieu_trong_so() {
    let _lock = crate::common::TEST_ENV_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let env = IsolatedVoiceEnv::new("vieneu_cfg");
    env.write_presets();
    env.write_config(&json!({ "tts": { "vieneuEnabled": false } }));
    let state = state_with_optional_tts(Some(unloaded_tts_manager(&env.root)));

    // 1. Valid voice with enabled omitted while VieNeu is off -> saves config, deferred apply.
    let saved = handle_command_as(
        CommandPrincipal::TauriDashboard,
        Arc::clone(&state),
        "voice:set_vieneu_voice",
        json!({ "voice": "Phạm Tuyên" }),
        None,
        None,
    )
    .await
    .expect("valid voice save while VieNeu disabled must succeed");
    assert_eq!(saved["success"], json!(true));
    assert_eq!(
        saved["applied"],
        json!("đã lưu cấu hình; VieNeu đang tắt nên chưa áp dụng")
    );
    assert_eq!(saved["enabled"], json!(false));
    assert_eq!(saved["current"], Value::Null);
    assert_eq!(env.read_config()["tts"]["vieneuVoice"], json!("Phạm Tuyên"));

    // 2. enabled=false -> disables immediately and persists vieneuEnabled=false.
    let disabled = handle_command_as(
        CommandPrincipal::TauriDashboard,
        Arc::clone(&state),
        "voice:set_vieneu_voice",
        json!({ "enabled": false }),
        None,
        None,
    )
    .await
    .expect("disabling VieNeu must succeed");
    assert_eq!(disabled["success"], json!(true));
    assert_eq!(disabled["applied"], json!("đã tắt VieNeu"));
    assert_eq!(disabled["enabled"], json!(false));
    assert_eq!(env.read_config()["tts"]["vieneuEnabled"], json!(false));

    // 3. enabled=true when ONNX weights are absent -> clean load error (no panic).
    let load_err = handle_command_as(
        CommandPrincipal::TauriDashboard,
        Arc::clone(&state),
        "voice:set_vieneu_voice",
        json!({ "voice": "Trúc Ly", "enabled": true }),
        None,
        None,
    )
    .await
    .expect_err("enabling VieNeu without ONNX weights must return clean Err");
    assert!(
        load_err.contains("config.json") || load_err.contains("read"),
        "expected missing model weight error, got: {load_err}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn voice_ipc_tts_speak_va_tts_stop_khong_co_model_va_huy_qua_stop_id() {
    let _lock = crate::common::TEST_ENV_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let env = IsolatedVoiceEnv::new("tts_ipc");
    let state = state_with_optional_tts(Some(unloaded_tts_manager(&env.root)));

    // 1. Fragment without sentence punctuation (flush=false) buffers without synthesizing.
    let buffered = handle_command_as(
        CommandPrincipal::TauriDashboard,
        Arc::clone(&state),
        "voice:tts_speak",
        json!({ "text": "Đoạn chưa có dấu câu", "flush": false }),
        None,
        None,
    )
    .await
    .expect("buffering partial clause must succeed");
    assert_eq!(buffered["success"], json!(true));

    // 2. tts_stop with Some(TtsManager) clears chunker buffer (verified by flushing empty text).
    let stopped = handle_command_as(
        CommandPrincipal::TauriDashboard,
        Arc::clone(&state),
        "voice:tts_stop",
        json!({}),
        None,
        None,
    )
    .await
    .expect("tts_stop with TtsManager must succeed");
    assert_eq!(stopped["success"], json!(true));
    let flush_after_stop = handle_command_as(
        CommandPrincipal::TauriDashboard,
        Arc::clone(&state),
        "voice:tts_speak",
        json!({ "text": "", "flush": true }),
        None,
        None,
    )
    .await
    .expect("tts_stop must have reset chunker so empty flush does not synthesize old buffer");
    assert_eq!(flush_after_stop["success"], json!(true));

    // 3. Brackets-only / whitespace text with flush=true yields no synthesis plan -> Ok.
    let noop = handle_command_as(
        CommandPrincipal::TauriDashboard,
        Arc::clone(&state),
        "voice:tts_speak",
        json!({ "text": "[]   ", "flush": true }),
        None,
        None,
    )
    .await
    .expect("empty/brackets-only flush must succeed cleanly");
    assert_eq!(noop["success"], json!(true));

    // 4. Complete sentence with no loaded TTS weights returns clean synthesis error.
    let chunk_err = handle_command_as(
        CommandPrincipal::TauriDashboard,
        Arc::clone(&state),
        "voice:tts_speak",
        json!({ "text": "Hello world.", "flush": false }),
        None,
        None,
    )
    .await
    .expect_err("synthesizing sentence without TTS models must return clean Err");
    assert!(
        chunk_err.contains("Kokoro") || chunk_err.contains("TTS") || chunk_err.contains("model"),
        "expected clean missing-model TTS error, got: {chunk_err}"
    );

    // 5. Remainder with flush=true hits the flush synthesis path and returns clean Err.
    let flush_err = handle_command_as(
        CommandPrincipal::TauriDashboard,
        Arc::clone(&state),
        "voice:tts_speak",
        json!({ "text": "Trailing clause", "flush": true }),
        None,
        None,
    )
    .await
    .expect_err("flushing remainder without TTS models must return clean Err");
    assert!(
        flush_err.contains("Kokoro") || flush_err.contains("TTS") || flush_err.contains("model"),
        "expected clean missing-model flush error, got: {flush_err}"
    );

    // 6. Diverged stop_id between state.tts_player and tts_mgr.player short-circuits the chunk loop.
    let detached_mgr = unloaded_tts_manager(&env.root);
    let cancel_state = state_with_optional_tts(Some(detached_mgr));
    {
        let mut guard = cancel_state.tts.lock().await;
        // Replace with a fresh TtsManager whose player has stop_id=0 while cancel_state.tts_player is bumped.
        *guard = Some(unloaded_tts_manager(&env.root));
    }
    cancel_state.tts_player.play_with_rate(vec![0.0], 24_000);
    let skipped = handle_command_as(
        CommandPrincipal::TauriDashboard,
        Arc::clone(&cancel_state),
        "voice:tts_speak",
        json!({ "text": "Cancelled sentence.", "flush": false }),
        None,
        None,
    )
    .await
    .expect("stop_id mismatch must break cleanly before synthesizing");
    assert_eq!(skipped["success"], json!(true));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn voice_ipc_enroll_wav_path_va_delete_reset_config() {
    let _lock = crate::common::TEST_ENV_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let env = IsolatedVoiceEnv::new("enroll_del");
    env.write_presets();
    env.write_config(&json!({
        "tts": { "vieneuEnabled": false, "vieneuVoice": "GiongXoa" }
    }));

    // Write a synthetic custom voice entry to test delete + config reset + TtsManager hook.
    std::fs::write(
        env.custom_voices_path(),
        serde_json::to_string_pretty(&json!({
            "version": 1,
            "voices": {
                "GiongXoa": {
                    "name": "GiongXoa",
                    "description": "Test delete reset",
                    "style": "tu_nhien",
                    "created_at_utc": "2026-12-06T00:00:00Z",
                    "consent_confirmed": true,
                    "denoised": false,
                    "speaker_emb": vec![0.15f32; 192],
                    "codes": [[1, 2, 3]]
                }
            }
        }))
        .expect("serialize custom voices"),
    )
    .expect("write custom voices");

    let state = state_with_optional_tts(Some(unloaded_tts_manager(&env.root)));

    // 1. enroll_vieneu_voice: missing name, decoded WAV > MAX_WAV_BYTES, small bad WAV base64.
    let no_name = handle_command_as(
        CommandPrincipal::TauriDashboard,
        Arc::clone(&state),
        "voice:enroll_vieneu_voice",
        json!({ "consent_confirmed": true, "wav_base64": "UklGRg==" }),
        None,
        None,
    )
    .await
    .expect_err("missing name must error");
    assert!(no_name.contains("'name'"), "got: {no_name}");

    let over_decoded =
        base64::engine::general_purpose::STANDARD.encode(vec![0u8; MAX_WAV_BYTES + 1]);
    let over_err = handle_command_as(
        CommandPrincipal::TauriDashboard,
        Arc::clone(&state),
        "voice:enroll_vieneu_voice",
        json!({
            "name": "QuaLon",
            "consent_confirmed": true,
            "wav_base64": over_decoded
        }),
        None,
        None,
    )
    .await
    .expect_err("decoded bytes > MAX_WAV_BYTES must error");
    assert!(over_err.contains("vượt quá giới hạn"), "got: {over_err}");

    let bad_wav_b64 = base64::engine::general_purpose::STANDARD.encode(b"NOT_A_WAV_HEADER");
    let bad_wav_err = handle_command_as(
        CommandPrincipal::TauriDashboard,
        Arc::clone(&state),
        "voice:enroll_vieneu_voice",
        json!({
            "name": "WavHong",
            "consent_confirmed": true,
            "wav_base64": bad_wav_b64
        }),
        None,
        None,
    )
    .await
    .expect_err("corrupt WAV payload must fail cleanly in spawn_blocking");
    assert!(!bad_wav_err.is_empty());

    // 2. enroll_vieneu_voice wav_path: missing file, oversized file (>10 MB), small corrupt file.
    let missing_file = env.root.join("does_not_exist.wav");
    let missing_err = handle_command_as(
        CommandPrincipal::TauriDashboard,
        Arc::clone(&state),
        "voice:enroll_vieneu_voice",
        json!({
            "name": "ThieuFile",
            "consent_confirmed": true,
            "wav_path": missing_file.to_string_lossy()
        }),
        None,
        None,
    )
    .await
    .expect_err("missing wav_path must fail cleanly");
    assert!(
        missing_err.contains("Không truy cập được tệp WAV"),
        "got: {missing_err}"
    );

    let big_file = env.root.join("too_big.wav");
    {
        let f = std::fs::File::create(&big_file).expect("create oversized temp file");
        f.set_len((MAX_WAV_BYTES + 64) as u64)
            .expect("extend temp file length");
    }
    let big_err = handle_command_as(
        CommandPrincipal::TauriDashboard,
        Arc::clone(&state),
        "voice:enroll_vieneu_voice",
        json!({
            "name": "FileTo",
            "consent_confirmed": true,
            "wav_path": big_file.to_string_lossy()
        }),
        None,
        None,
    )
    .await
    .expect_err("oversized wav_path must fail before reading");
    assert!(big_err.contains("Tệp WAV quá lớn"), "got: {big_err}");

    let small_bad_wav = env.root.join("corrupt.wav");
    std::fs::write(&small_bad_wav, b"RIFF0000XXXX").expect("write small corrupt wav");
    let small_err = handle_command_as(
        CommandPrincipal::TauriDashboard,
        Arc::clone(&state),
        "voice:enroll_vieneu_voice",
        json!({
            "name": "FileHong",
            "consent_confirmed": true,
            "wav_path": small_bad_wav.to_string_lossy()
        }),
        None,
        None,
    )
    .await
    .expect_err("corrupt wav_path must fail cleanly");
    assert!(!small_err.is_empty());

    // 3. delete_vieneu_voice: missing name, and deleting active configured custom voice resets liva-config.json.
    let del_missing = handle_command_as(
        CommandPrincipal::TauriDashboard,
        Arc::clone(&state),
        "voice:delete_vieneu_voice",
        json!({}),
        None,
        None,
    )
    .await
    .expect_err("delete without name must fail");
    assert!(
        del_missing.contains("Thiếu trường 'name'"),
        "got: {del_missing}"
    );

    let deleted = handle_command_as(
        CommandPrincipal::TauriDashboard,
        Arc::clone(&state),
        "voice:delete_vieneu_voice",
        json!({ "name": "GiongXoa" }),
        None,
        None,
    )
    .await
    .expect("deleting custom voice must succeed and reset config");
    assert_eq!(deleted["success"], json!(true));
    assert_eq!(deleted["deleted"], json!("GiongXoa"));
    assert_eq!(
        env.read_config()["tts"]["vieneuVoice"],
        Value::Null,
        "deleting voice saved in liva-config.json must clear tts.vieneuVoice to null"
    );
}
