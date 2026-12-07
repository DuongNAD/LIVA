//! Integration & security-policy tests for U17b PR B (`voice:enroll_vieneu_voice`,
//! `voice:delete_vieneu_voice`, `voice:list_vieneu_voices` custom + `clone_models`).

use liva_native_core::crypto::EncryptionEngine;
use liva_native_core::tts::vieneu::enroll::MAX_WAV_BYTES;
use liva_native_core::{AppState, CommandPrincipal, db, handle_command_as, stt, tts};
use serde_json::json;
use std::sync::Arc;

struct EnvVarGuard {
    saved: Vec<(&'static str, Option<String>)>,
}

impl EnvVarGuard {
    fn set(pairs: &[(&'static str, &str)]) -> Self {
        let mut saved = Vec::with_capacity(pairs.len());
        for &(k, v) in pairs {
            saved.push((k, std::env::var(k).ok()));
            // SAFETY: serialized via `crate::common::TEST_ENV_LOCK` across harness tests.
            unsafe { std::env::set_var(k, v) };
        }
        Self { saved }
    }
}

impl Drop for EnvVarGuard {
    fn drop(&mut self) {
        for (k, prev) in self.saved.drain(..) {
            // SAFETY: serialized via `crate::common::TEST_ENV_LOCK`.
            unsafe {
                match prev {
                    Some(v) => std::env::set_var(k, v),
                    None => std::env::remove_var(k),
                }
            }
        }
    }
}

fn test_state() -> Arc<AppState> {
    let db = db::DatabasePool::new_in_memory().expect("in-memory database");
    let stt_manager = stt::SttManager::new("non-existent-model");
    let mock_capturer = Arc::new(liva_native_core::vision::capture::MockScreenCapturer::new(
        64,
        64,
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

fn temp_test_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "liva_u17b_ipc_{tag}_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn voice_clone_ipc_principal_matrix_only_allows_dashboard() {
    let state = test_state();
    let payload = json!({
        "name": "GiongTest",
        "consent_confirmed": true,
        "wav_base64": "UklGRg=="
    });

    for principal in [
        CommandPrincipal::TauriWidget,
        CommandPrincipal::TauriSetup,
        CommandPrincipal::Telegram,
    ] {
        for cmd in ["voice:enroll_vieneu_voice", "voice:delete_vieneu_voice"] {
            let err = handle_command_as(
                principal,
                Arc::clone(&state),
                cmd,
                payload.clone(),
                None,
                None,
            )
            .await
            .expect_err("non-dashboard principal must be rejected");
            assert!(
                err.contains("not authorized"),
                "expected authorization error for {principal:?} {cmd}, got: {err}"
            );
        }
    }

    // Dashboard principal passes authorization and reaches consent handler validation.
    let err = handle_command_as(
        CommandPrincipal::TauriDashboard,
        Arc::clone(&state),
        "voice:enroll_vieneu_voice",
        json!({ "name": "GiongTest", "consent_confirmed": false }),
        None,
        None,
    )
    .await
    .expect_err("false consent must fail in handler");
    assert!(
        err.contains("consent_confirmed=true"),
        "Dashboard should reach handler consent check, got: {err}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn voice_clone_ipc_rejects_missing_or_false_consent() {
    let state = test_state();
    for bad_payload in [
        json!({ "name": "TestVoice" }),
        json!({ "name": "TestVoice", "consent_confirmed": false }),
        json!({ "name": "TestVoice", "consent_confirmed": "true" }),
        json!({ "name": "TestVoice", "consent_confirmed": 1 }),
    ] {
        let err = handle_command_as(
            CommandPrincipal::TauriDashboard,
            Arc::clone(&state),
            "voice:enroll_vieneu_voice",
            bad_payload,
            None,
            None,
        )
        .await
        .expect_err("missing/non-true consent must be rejected");
        assert!(
            err.contains("consent_confirmed=true"),
            "expected consent rejection, got: {err}"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn voice_clone_ipc_validates_wav_inputs_and_size_caps() {
    let state = test_state();

    // Missing both wav_base64 and wav_path
    let err = handle_command_as(
        CommandPrincipal::TauriDashboard,
        Arc::clone(&state),
        "voice:enroll_vieneu_voice",
        json!({ "name": "ValidName", "consent_confirmed": true }),
        None,
        None,
    )
    .await
    .expect_err("missing audio source must error");
    assert!(err.contains("wav_base64") && err.contains("wav_path"));

    // Both supplied simultaneously
    let err = handle_command_as(
        CommandPrincipal::TauriDashboard,
        Arc::clone(&state),
        "voice:enroll_vieneu_voice",
        json!({
            "name": "ValidName",
            "consent_confirmed": true,
            "wav_base64": "UklGRg==",
            "wav_path": "ref.wav"
        }),
        None,
        None,
    )
    .await
    .expect_err("ambiguous dual audio sources must error");
    assert!(err.contains("Chỉ cung cấp một"));

    // Invalid base64
    let err = handle_command_as(
        CommandPrincipal::TauriDashboard,
        Arc::clone(&state),
        "voice:enroll_vieneu_voice",
        json!({
            "name": "ValidName",
            "consent_confirmed": true,
            "wav_base64": "!!!not-base64!!!"
        }),
        None,
        None,
    )
    .await
    .expect_err("corrupt base64 must error");
    assert!(err.contains("wav_base64"));

    // Oversized base64 rejected BEFORE decoding
    let huge_b64 = "A".repeat((MAX_WAV_BYTES / 3 + 1) * 4 + 32);
    let err = handle_command_as(
        CommandPrincipal::TauriDashboard,
        Arc::clone(&state),
        "voice:enroll_vieneu_voice",
        json!({
            "name": "ValidName",
            "consent_confirmed": true,
            "wav_base64": huge_b64
        }),
        None,
        None,
    )
    .await
    .expect_err("oversized base64 must be capped");
    assert!(err.contains("10 MB"));

    // Path traversal '..' in wav_path rejected
    let err = handle_command_as(
        CommandPrincipal::TauriDashboard,
        Arc::clone(&state),
        "voice:enroll_vieneu_voice",
        json!({
            "name": "ValidName",
            "consent_confirmed": true,
            "wav_path": "../secret.wav"
        }),
        None,
        None,
    )
    .await
    .expect_err("path traversal must fail");
    assert!(err.contains(".."));

    // Invalid voice name
    let err = handle_command_as(
        CommandPrincipal::TauriDashboard,
        Arc::clone(&state),
        "voice:enroll_vieneu_voice",
        json!({
            "name": "bad/name",
            "consent_confirmed": true,
            "wav_base64": "UklGRg=="
        }),
        None,
        None,
    )
    .await
    .expect_err("invalid voice name must fail");
    assert!(err.contains("không hợp lệ"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn voice_clone_ipc_lists_preset_and_custom_without_leaking_weights() {
    let _lock = crate::common::TEST_ENV_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let dir = temp_test_dir("list");
    let model_dir = dir.join("models");
    std::fs::create_dir_all(&model_dir).unwrap();
    let presets_path = model_dir.join("voices_v3_turbo.json");
    std::fs::write(
        &presets_path,
        serde_json::to_string_pretty(&json!({
            "default_voice": "Trúc Ly",
            "presets": {
                "Trúc Ly": {
                    "description": "Preset gốc",
                    "gender": "female",
                    "region": "south",
                    "style": "neutral",
                    "speaker_emb": vec![0.1f32; 192],
                    "codes": [[1, 2, 3, 4]]
                }
            }
        }))
        .unwrap(),
    )
    .unwrap();

    let custom_path = dir.join("vieneu_custom_voices.json");
    std::fs::write(
        &custom_path,
        serde_json::to_string_pretty(&json!({
            "version": 1,
            "voices": {
                "GiongCuaToi": {
                    "name": "GiongCuaToi",
                    "description": "Thử nghiệm",
                    "style": "neutral",
                    "created_at_utc": "2026-12-03T00:00:00Z",
                    "consent_confirmed": true,
                    "denoised": true,
                    "speaker_emb": vec![0.25f32; 192],
                    "codes": [[42, 7, 9]]
                }
            }
        }))
        .unwrap(),
    )
    .unwrap();

    let _guard = EnvVarGuard::set(&[
        ("LIVA_VIENEU_MODEL_DIR", model_dir.to_str().unwrap()),
        (
            "LIVA_VIENEU_CUSTOM_VOICES_PATH",
            custom_path.to_str().unwrap(),
        ),
    ]);

    let state = test_state();
    let res = handle_command_as(
        CommandPrincipal::TauriDashboard,
        Arc::clone(&state),
        "voice:list_vieneu_voices",
        json!({}),
        None,
        None,
    )
    .await
    .expect("list_vieneu_voices must succeed");

    let serialized = serde_json::to_string(&res).unwrap();
    assert!(
        !serialized.contains("speaker_emb") && !serialized.contains("codes"),
        "list response must never leak speaker_emb or codes"
    );

    let voices = res["voices"].as_array().expect("voices array");
    assert_eq!(voices.len(), 2);
    assert!(
        voices
            .iter()
            .any(|v| v["name"] == "Trúc Ly" && v["source"] == "preset")
    );
    assert!(
        voices
            .iter()
            .any(|v| v["name"] == "GiongCuaToi" && v["source"] == "custom")
    );
    assert_eq!(res["clone_models"]["ready"], json!(false));
    assert_eq!(res["clone_models"]["core_ready"], json!(false));
    assert_eq!(res["clone_models"]["denoiser_ready"], json!(false));
    assert_eq!(res["clone_models"]["missing"].as_array().unwrap().len(), 4);

    for f in [
        "moss_audio_tokenizer_encode.onnx",
        "moss_audio_tokenizer_encode.data",
        "speaker_encoder.onnx",
    ] {
        std::fs::write(model_dir.join(f), b"stub").unwrap();
    }
    let res_core = handle_command_as(
        CommandPrincipal::TauriDashboard,
        Arc::clone(&state),
        "voice:list_vieneu_voices",
        json!({}),
        None,
        None,
    )
    .await
    .unwrap();
    assert_eq!(res_core["clone_models"]["core_ready"], json!(true));
    assert_eq!(res_core["clone_models"]["denoiser_ready"], json!(false));
    assert_eq!(res_core["clone_models"]["ready"], json!(false));

    std::fs::write(model_dir.join("denoiser.onnx"), b"stub").unwrap();
    let res_full = handle_command_as(
        CommandPrincipal::TauriDashboard,
        Arc::clone(&state),
        "voice:list_vieneu_voices",
        json!({}),
        None,
        None,
    )
    .await
    .unwrap();
    assert_eq!(res_full["clone_models"]["ready"], json!(true));
    assert!(
        res_full["clone_models"]["missing"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn voice_clone_ipc_delete_removes_custom_and_protects_presets() {
    let _lock = crate::common::TEST_ENV_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let dir = temp_test_dir("delete");
    let model_dir = dir.join("models");
    std::fs::create_dir_all(&model_dir).unwrap();
    let presets_path = model_dir.join("voices_v3_turbo.json");
    let presets_raw = serde_json::to_string_pretty(&json!({
        "default_voice": "Trúc Ly",
        "presets": {
            "Trúc Ly": {
                "description": "Preset gốc",
                "speaker_emb": vec![0.1f32; 192],
                "codes": [[1, 2, 3]]
            }
        }
    }))
    .unwrap();
    std::fs::write(&presets_path, &presets_raw).unwrap();

    let custom_path = dir.join("vieneu_custom_voices.json");
    std::fs::write(
        &custom_path,
        serde_json::to_string_pretty(&json!({
            "version": 1,
            "voices": {
                "GiongCuaToi": {
                    "name": "GiongCuaToi",
                    "description": "Custom",
                    "style": "neutral",
                    "created_at_utc": "2026-12-03T00:00:00Z",
                    "consent_confirmed": true,
                    "denoised": false,
                    "speaker_emb": vec![0.2f32; 192],
                    "codes": [[9, 8, 7]]
                }
            }
        }))
        .unwrap(),
    )
    .unwrap();

    let _guard = EnvVarGuard::set(&[
        ("LIVA_VIENEU_MODEL_DIR", model_dir.to_str().unwrap()),
        (
            "LIVA_VIENEU_CUSTOM_VOICES_PATH",
            custom_path.to_str().unwrap(),
        ),
    ]);

    let state = test_state();
    // Deleting a built-in preset must fail cleanly and never touch presets JSON.
    let err = handle_command_as(
        CommandPrincipal::TauriDashboard,
        Arc::clone(&state),
        "voice:delete_vieneu_voice",
        json!({ "name": "Trúc Ly" }),
        None,
        None,
    )
    .await
    .expect_err("preset voice must not be deletable");
    assert!(err.contains("preset"));
    assert_eq!(std::fs::read_to_string(&presets_path).unwrap(), presets_raw);

    // Deleting custom voice succeeds and leaves only preset in list.
    let res = handle_command_as(
        CommandPrincipal::TauriDashboard,
        Arc::clone(&state),
        "voice:delete_vieneu_voice",
        json!({ "name": "GiongCuaToi" }),
        None,
        None,
    )
    .await
    .expect("deleting custom voice must succeed");
    assert_eq!(res["success"], json!(true));
    assert_eq!(res["deleted"], json!("GiongCuaToi"));
    let voices = res["voices"].as_array().unwrap();
    assert_eq!(voices.len(), 1);
    assert_eq!(voices[0]["name"], json!("Trúc Ly"));
    assert_eq!(std::fs::read_to_string(&presets_path).unwrap(), presets_raw);

    let _ = std::fs::remove_dir_all(&dir);
}
