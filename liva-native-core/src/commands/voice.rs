//! Miền `voice:*` — STT streaming, ngôn ngữ, giọng VieNeu, và phát TTS.
//!
//! Tách khỏi `handle_command` 26/07/2026 (B1 bước 2). Chín nhánh, chuyển
//! **nguyên văn** — không sửa hành vi nào, để hồi quy (nếu có) quy được về việc
//! dời chứ không phải việc sửa.

use crate::{AppState, config_file_path, tts, update_config_file_at};
use serde_json::{Value, json};
use std::sync::Arc;

/// `verb` là phần sau `voice:` — `"stt_chunk"`, `"tts_speak"`, …
pub async fn handle(state: Arc<AppState>, verb: &str, payload: Value) -> Result<Value, String> {
    match verb {
        "stt_start" | "stt_flush" => {
            state.stt.lock().await.reset_stream();
            Ok(json!({ "success": true }))
        }
        "stt_chunk" => stt_chunk(state, payload).await,
        "stt_stop" => stt_stop(state).await,
        "set_language" => set_language(state, payload).await,
        "list_vieneu_voices" => list_vieneu_voices(state).await,
        "set_vieneu_voice" => set_vieneu_voice(state, payload).await,
        "enroll_vieneu_voice" => enroll_vieneu_voice(state, payload).await,
        "delete_vieneu_voice" => delete_vieneu_voice(state, payload).await,
        "tts_speak" => tts_speak(state, payload).await,
        "tts_stop" => tts_stop(state).await,
        _ => Err(format!("Unknown command: voice:{verb}")),
    }
}

async fn stt_chunk(state: Arc<AppState>, payload: Value) -> Result<Value, String> {
    use base64::Engine;

    let chunk_b64 = payload["chunk"]
        .as_str()
        .ok_or_else(|| "Missing 'chunk'".to_string())?;
    let is_last = payload["isLast"].as_bool().unwrap_or(false);

    let audio_bytes = base64::engine::general_purpose::STANDARD
        .decode(chunk_b64)
        .map_err(|e| format!("Base64 decode failed: {}", e))?;

    let len_rounded = (audio_bytes.len() / 4) * 4;
    let audio_bytes_aligned = &audio_bytes[..len_rounded];
    let audio_samples: Vec<f32> =
        if (audio_bytes_aligned.as_ptr() as usize).is_multiple_of(std::mem::align_of::<f32>()) {
            bytemuck::cast_slice(audio_bytes_aligned).to_vec()
        } else {
            audio_bytes_aligned
                .chunks_exact(4)
                .map(|chunk| f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
                .collect()
        };

    let text = tokio::task::spawn_blocking(move || {
        let mut stt = state.stt.blocking_lock();
        stt.feed_audio(&audio_samples, is_last)
    })
    .await
    .map_err(|e| e.to_string())??;

    Ok(json!({ "text": text }))
}

async fn stt_stop(state: Arc<AppState>) -> Result<Value, String> {
    let text = tokio::task::spawn_blocking(move || {
        let mut stt = state.stt.blocking_lock();
        stt.feed_audio(&[], true)
    })
    .await
    .map_err(|e| e.to_string())??;

    Ok(json!({ "text": text }))
}

async fn set_language(state: Arc<AppState>, payload: Value) -> Result<Value, String> {
    let lang = payload["language"]
        .as_str()
        .ok_or_else(|| "Missing 'language'".to_string())?;

    state.stt.lock().await.set_language(lang)?;
    {
        let mut tts = state.tts.lock().await;
        if let Some(ref mut tts_mgr) = *tts {
            tts_mgr.set_language(lang);
        }
    }
    Ok(json!({ "success": true, "language": lang }))
}

async fn list_vieneu_voices(state: Arc<AppState>) -> Result<Value, String> {
    // Chỉ đọc JSON, không nạp ONNX — nên trả lời được cả khi VieNeu
    // đang TẮT. Đó là điều kiện để màn chọn giọng hiện danh sách trước
    // khi người dùng quyết định bật.
    let (voices, clone_models) = tokio::task::spawn_blocking(|| {
        let voices = tts::list_vieneu_voices()?;
        let clone_models = tts::vieneu_clone_models_status();
        Ok::<_, String>((voices, clone_models))
    })
    .await
    .map_err(|error| format!("Voice catalogue task failed: {error}"))??;
    let current = {
        let guard = state.tts.lock().await;
        guard
            .as_ref()
            .and_then(|manager| manager.vieneu_voice_name())
    };
    Ok(json!({
        "enabled": current.is_some(),
        "current": current,
        "voices": voices,
        "clone_models": clone_models,
    }))
}

async fn enroll_vieneu_voice(state: Arc<AppState>, payload: Value) -> Result<Value, String> {
    use base64::Engine;

    // 1. Cổng đồng ý chủ giọng bắt buộc theo QD-U17B (phải kiểm trước mọi I/O/ONNX).
    if payload.get("consent_confirmed").and_then(Value::as_bool) != Some(true) {
        return Err(
            "Từ chối nhân bản giọng: bắt buộc xác nhận đồng ý của chủ giọng (consent_confirmed=true)"
                .to_string(),
        );
    }

    let raw_name = payload
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| "Thiếu trường 'name' (tên giọng tuỳ chỉnh)".to_string())?;
    let name = tts::vieneu::enroll::validate_voice_name(raw_name)?;
    let description: String = payload
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .chars()
        .take(200)
        .collect();
    let denoise = payload
        .get("denoise")
        .and_then(Value::as_bool)
        .unwrap_or(true);

    let wav_b64 = payload.get("wav_base64").and_then(Value::as_str);
    let wav_path = payload.get("wav_path").and_then(Value::as_str);

    enum AudioSource {
        Bytes(Vec<u8>),
        Path(std::path::PathBuf),
    }

    let source = match (wav_b64, wav_path) {
        (Some(_), Some(_)) => {
            return Err("Chỉ cung cấp một trong 'wav_base64' hoặc 'wav_path'".to_string());
        }
        (None, None) => {
            return Err("Cần cung cấp 'wav_base64' hoặc 'wav_path'".to_string());
        }
        (Some(b64), None) => {
            let max_b64_len = (tts::vieneu::enroll::MAX_WAV_BYTES / 3 + 1) * 4 + 16;
            if b64.len() > max_b64_len {
                return Err(format!(
                    "wav_base64 quá lớn ({} bytes mã hoá, tối đa 10 MB WAV)",
                    b64.len()
                ));
            }
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(b64.trim())
                .map_err(|e| format!("Giải mã 'wav_base64' thất bại: {e}"))?;
            if bytes.len() > tts::vieneu::enroll::MAX_WAV_BYTES {
                return Err(format!(
                    "WAV vượt quá giới hạn {} bytes",
                    tts::vieneu::enroll::MAX_WAV_BYTES
                ));
            }
            AudioSource::Bytes(bytes)
        }
        (None, Some(path_str)) => {
            let p = std::path::PathBuf::from(path_str);
            tts::vieneu::enroll::validate_safe_input_path(&p)?;
            AudioSource::Path(p)
        }
    };

    let (voice_info, voices, clone_models) = tokio::task::spawn_blocking(move || {
        let wav_bytes = match source {
            AudioSource::Bytes(b) => b,
            AudioSource::Path(p) => {
                let meta = std::fs::metadata(&p)
                    .map_err(|e| format!("Không truy cập được tệp WAV {}: {e}", p.display()))?;
                if meta.len() > tts::vieneu::enroll::MAX_WAV_BYTES as u64 {
                    return Err(format!(
                        "Tệp WAV quá lớn ({} bytes, tối đa {} bytes)",
                        meta.len(),
                        tts::vieneu::enroll::MAX_WAV_BYTES
                    ));
                }
                std::fs::read(&p)
                    .map_err(|e| format!("Không đọc được tệp WAV {}: {e}", p.display()))?
            }
        };
        let voice_info = tts::enroll_vieneu_voice(&name, &description, &wav_bytes, true, denoise)?;
        let voices = tts::list_vieneu_voices()?;
        let clone_models = tts::vieneu_clone_models_status();
        Ok::<_, String>((voice_info, voices, clone_models))
    })
    .await
    .map_err(|error| format!("Voice enroll task failed: {error}"))??;

    let current = {
        let guard = state.tts.lock().await;
        guard
            .as_ref()
            .and_then(|manager| manager.vieneu_voice_name())
    };
    Ok(json!({
        "success": true,
        "voice": voice_info,
        "voices": voices,
        "enabled": current.is_some(),
        "current": current,
        "clone_models": clone_models,
    }))
}

async fn delete_vieneu_voice(state: Arc<AppState>, payload: Value) -> Result<Value, String> {
    let raw_name = payload
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| "Thiếu trường 'name' của giọng cần xoá".to_string())?;
    let name = tts::vieneu::enroll::validate_voice_name(raw_name)?;

    let cfg_path = config_file_path();
    let name_for_task = name.clone();
    let (voices, clone_models) = tokio::task::spawn_blocking(move || {
        tts::delete_vieneu_custom_voice(&name_for_task)?;
        // Nếu liva-config.json đang lưu tên giọng vừa xoá, đưa về null để lần khởi động sau không trỏ nhầm.
        if let Ok(raw_cfg) = std::fs::read_to_string(&cfg_path)
            && let Ok(cfg) = serde_json::from_str::<Value>(&raw_cfg)
            && cfg
                .get("tts")
                .and_then(|t| t.get("vieneuVoice"))
                .and_then(Value::as_str)
                == Some(name_for_task.as_str())
        {
            let _ = update_config_file_at(&cfg_path, &json!({ "tts": { "vieneuVoice": null } }));
        }
        let voices = tts::list_vieneu_voices()?;
        let clone_models = tts::vieneu_clone_models_status();
        Ok::<_, String>((voices, clone_models))
    })
    .await
    .map_err(|error| format!("Voice delete task failed: {error}"))??;

    let current = {
        let mut guard = state.tts.lock().await;
        if let Some(manager) = guard.as_mut() {
            manager.reset_vieneu_voice_if_active(&name);
            manager.vieneu_voice_name()
        } else {
            None
        }
    };
    Ok(json!({
        "success": true,
        "deleted": name,
        "voices": voices,
        "enabled": current.is_some(),
        "current": current,
        "clone_models": clone_models,
    }))
}

async fn set_vieneu_voice(state: Arc<AppState>, payload: Value) -> Result<Value, String> {
    let voice = payload["voice"].as_str().map(str::to_string);
    // Vắng `enabled` = "giữ nguyên", khác hẳn `false` = "tắt đi".
    let want_enabled = payload["enabled"].as_bool();
    if voice.is_none() && want_enabled.is_none() {
        return Err("Cần ít nhất 'voice' hoặc 'enabled'".to_string());
    }

    // Kiểm tên giọng TRƯỚC khi ghi cấu hình. Ghi một tên sai xuống
    // liva-config.json thì lần khởi động sau VieNeu nạp thất bại rồi
    // im lặng rơi về Piper — triệu chứng hiện ra rất xa nguyên nhân.
    if let Some(ref name) = voice {
        let known = tokio::task::spawn_blocking(tts::list_vieneu_voices)
            .await
            .map_err(|error| format!("Voice catalogue task failed: {error}"))??;
        if !known.iter().any(|info| &info.name == name) {
            return Err(format!(
                "Giọng '{name}' không có trong danh mục — gọi voice:list_vieneu_voices để xem danh sách"
            ));
        }
    }

    let mut patch = serde_json::Map::new();
    if let Some(ref name) = voice {
        patch.insert("vieneuVoice".to_string(), json!(name));
    }
    if let Some(on) = want_enabled {
        patch.insert("vieneuEnabled".to_string(), json!(on));
    }
    let path = config_file_path();
    let config_patch = json!({ "tts": Value::Object(patch) });
    tokio::task::spawn_blocking(move || update_config_file_at(&path, &config_patch))
        .await
        .map_err(|error| format!("Config writer task failed: {error}"))??;

    // ── áp dụng ngay, không bắt người dùng khởi động lại ───────────
    let loaded = {
        let guard = state.tts.lock().await;
        guard
            .as_ref()
            .and_then(|manager| manager.vieneu_voice_name())
            .is_some()
    };
    let applied = match (want_enabled, loaded) {
        (Some(false), _) => {
            let mut guard = state.tts.lock().await;
            if let Some(manager) = guard.as_mut() {
                manager.set_vieneu_engine(None);
            }
            "đã tắt VieNeu"
        }
        (_, true) => {
            if let Some(ref name) = voice {
                let mut guard = state.tts.lock().await;
                let manager = guard.as_mut().ok_or("TTS engine not initialized")?;
                manager.set_vieneu_voice(name)?;
            }
            "đã đổi giọng ngay"
        }
        (Some(true), false) => {
            // Nạp ~500 MB trọng số: bắt buộc ra khỏi luồng async, nếu
            // không sẽ chẹn cả runtime trong ~2 giây.
            let wanted = voice.clone();
            let engine =
                tokio::task::spawn_blocking(move || tts::load_vieneu_engine(wanted.as_deref()))
                    .await
                    .map_err(|error| format!("VieNeu load task failed: {error}"))??;
            let mut guard = state.tts.lock().await;
            let manager = guard.as_mut().ok_or("TTS engine not initialized")?;
            manager.set_vieneu_engine(Some(engine));
            "đã bật và nạp VieNeu"
        }
        (None, false) => "đã lưu cấu hình; VieNeu đang tắt nên chưa áp dụng",
    };

    let current = {
        let guard = state.tts.lock().await;
        guard
            .as_ref()
            .and_then(|manager| manager.vieneu_voice_name())
    };
    Ok(json!({
        "success": true,
        "applied": applied,
        "enabled": current.is_some(),
        "current": current,
    }))
}

async fn tts_speak(state: Arc<AppState>, payload: Value) -> Result<Value, String> {
    let text = payload["text"]
        .as_str()
        .ok_or_else(|| "Missing 'text'".to_string())?;

    let flush = payload["flush"].as_bool().unwrap_or(false);

    // Push text to chunker with brief lock, then release lock between chunk syntheses
    let (chunks, initial_stop_id) = {
        let mut tts = state.tts.lock().await;
        let Some(ref mut tts_mgr) = *tts else {
            return Err("TTS engine not initialized".to_string());
        };
        let c = tts_mgr.chunker.push(text);
        let sid = tts_mgr.player.get_stop_id();
        (c, sid)
    };

    let mut current_stop_id = initial_stop_id;
    for chunk in chunks {
        if state.tts_player.get_stop_id() != initial_stop_id {
            break;
        }

        // Clone player and plan with brief lock, synthesizing outside the lock
        let plan_and_player = {
            let tts = state.tts.lock().await;
            let Some(ref tts_mgr) = *tts else {
                return Err("TTS engine not initialized".to_string());
            };
            if tts_mgr.player.get_stop_id() != current_stop_id {
                break;
            }
            tts_mgr
                .synthesis_plan(&chunk)
                .map(|p| (p, tts_mgr.player.clone()))
        };

        if let Some((plan, player)) = plan_and_player {
            let cancellation_player = player.clone();
            let initial_sid = current_stop_id;
            let outcome = tokio::task::spawn_blocking(move || {
                plan.synthesize(|| cancellation_player.get_stop_id() != initial_sid)
            })
            .await
            .map_err(|e| format!("TTS fallback task panicked: {}", e))??;

            if player.get_stop_id() == current_stop_id {
                tracing::info!(
                    backend = outcome.backend.as_str(),
                    fallback_count = outcome.fallback_count,
                    sample_rate = outcome.sample_rate,
                    "TTS clause synthesized"
                );
                current_stop_id = player.play_with_rate(outcome.samples, outcome.sample_rate);
            } else {
                break;
            }
        }
    }

    if flush {
        let remainder_plan = {
            let mut tts = state.tts.lock().await;
            if let Some(ref mut tts_mgr) = *tts {
                if tts_mgr.player.get_stop_id() == current_stop_id {
                    tts_mgr.chunker.flush().and_then(|rem| {
                        tts_mgr
                            .synthesis_plan(&rem)
                            .map(|p| (p, tts_mgr.player.clone()))
                    })
                } else {
                    None
                }
            } else {
                None
            }
        };

        if let Some((plan, player)) = remainder_plan {
            let cancellation_player = player.clone();
            let initial_sid = current_stop_id;
            let outcome = tokio::task::spawn_blocking(move || {
                plan.synthesize(|| cancellation_player.get_stop_id() != initial_sid)
            })
            .await
            .map_err(|e| format!("TTS fallback task panicked: {}", e))??;

            if player.get_stop_id() == current_stop_id {
                player.play_with_rate(outcome.samples, outcome.sample_rate);
            }
        }
    }

    Ok(json!({ "success": true }))
}

async fn tts_stop(state: Arc<AppState>) -> Result<Value, String> {
    state.tts_player.stop().await;

    let mut tts = state.tts.lock().await;
    if let Some(ref mut tts_mgr) = *tts {
        tts_mgr.stop().await;
    }

    Ok(json!({ "success": true }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::EncryptionEngine;
    use crate::{db, stt};
    use std::time::Duration;

    fn test_state() -> Arc<AppState> {
        let db = db::DatabasePool::new_in_memory().expect("in-memory database");
        let stt_manager = stt::SttManager::new("non-existent-model");
        let mock_capturer = Arc::new(crate::vision::capture::MockScreenCapturer::new(
            64,
            64,
            crate::vision::capture::PixelFormat::Rgba,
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
            mcp_server: Arc::new(crate::mcp::server::NativeMcpServer::new("test_vault")),
            embedder: crate::AppState::empty_embedder(),
            vision: tokio::sync::Mutex::new(crate::vision::VisionManager::new(
                mock_capturer,
                crate::vision::VisionConfig::default(),
            )),
            active_recall: Arc::new(crate::active_recall::ActiveRecallManager::new()),
            cua: AppState::mock_cua(),
        })
    }

    /// The start signal prevents a scheduler delay from making the timeout
    /// assertion pass without the command ever reaching `tts_stop`.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn tts_stop_khong_duoc_bao_success_truoc_khi_don_dep_xong() {
        let state = test_state();
        let guard = state.tts.lock().await;

        let command_state = Arc::clone(&state);
        let (started_tx, started_rx) = tokio::sync::oneshot::channel::<()>();
        let mut command = tokio::spawn(async move {
            let _ = started_tx.send(());
            handle(command_state, "tts_stop", json!({})).await
        });
        started_rx.await.expect("command task must start");

        let early = tokio::time::timeout(Duration::from_millis(300), &mut command).await;
        assert!(
            early.is_err(),
            "voice:tts_stop returned while state.tts was still locked: {early:?}"
        );

        drop(guard);

        let result = tokio::time::timeout(Duration::from_secs(5), command)
            .await
            .expect("tts_stop must finish after the lock is released")
            .expect("command task must not panic")
            .expect("tts_stop must succeed");
        assert_eq!(result["success"], json!(true));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn unknown_verb_tra_loi_sach() {
        let state = test_state();
        for verb in [
            "unknown_verb",
            "",
            "STT_START",
            "tts_play",
            "voice:tts_stop",
        ] {
            let err = handle(Arc::clone(&state), verb, json!({}))
                .await
                .expect_err("unknown verb must return Err");
            assert_eq!(
                err,
                format!("Unknown command: voice:{verb}"),
                "unexpected error for verb={verb:?}"
            );
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn stt_start_va_stt_flush_reset_stream_thanh_cong() {
        let state = test_state();
        for verb in ["stt_start", "stt_flush"] {
            let res = handle(Arc::clone(&state), verb, json!({}))
                .await
                .expect("stt_start/stt_flush must succeed without loaded model");
            assert_eq!(res["success"], json!(true));
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn stt_chunk_thieu_hoac_sai_kieu_chunk_va_nham_khoa_audio() {
        let state = test_state();
        for bad_payload in [
            json!({}),
            json!({ "audio": "AAAAAA==" }),
            json!({ "chunk": null }),
            json!({ "chunk": 12345 }),
            json!({ "chunk": true }),
            json!({ "chunk": ["AAAA"] }),
            json!({ "chunk": { "data": "AAAA" } }),
        ] {
            let err = handle(Arc::clone(&state), "stt_chunk", bad_payload.clone())
                .await
                .expect_err("missing/non-string chunk must fail");
            assert_eq!(
                err, "Missing 'chunk'",
                "unexpected error for payload={bad_payload}"
            );
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn stt_chunk_base64_hong_tra_loi_giai_ma() {
        let state = test_state();
        for bad_b64 in ["!!!not-base64!!!", "abc", "AA=A", "====="] {
            let err = handle(Arc::clone(&state), "stt_chunk", json!({ "chunk": bad_b64 }))
                .await
                .expect_err("corrupt base64 must fail");
            assert!(
                err.starts_with("Base64 decode failed:"),
                "expected base64 decode error for {bad_b64:?}, got: {err}"
            );
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn stt_chunk_va_stt_stop_khi_chua_nap_stt_tra_loi_sach_khong_panic() {
        use base64::Engine;

        let state = test_state();

        // Valid f32 LE PCM (3 samples = 12 bytes)
        let mut pcm_bytes = Vec::with_capacity(12);
        for s in [0.0f32, 0.25f32, -0.5f32] {
            pcm_bytes.extend_from_slice(&s.to_le_bytes());
        }
        let valid_pcm_b64 = base64::engine::general_purpose::STANDARD.encode(&pcm_bytes);

        // Non-4-byte-aligned trailing bytes (1, 3, 5 bytes) + empty payload must be
        // truncated safely without panicking before hitting the unloaded STT error.
        let cases = [
            (valid_pcm_b64, false),
            (
                base64::engine::general_purpose::STANDARD.encode([1u8]),
                false,
            ),
            (
                base64::engine::general_purpose::STANDARD.encode([1u8, 2, 3]),
                true,
            ),
            (
                base64::engine::general_purpose::STANDARD.encode([0u8, 0, 0, 0, 99]),
                true,
            ),
            (String::new(), true),
        ];

        for (chunk_b64, is_last) in cases {
            let err = handle(
                Arc::clone(&state),
                "stt_chunk",
                json!({ "chunk": chunk_b64, "isLast": is_last }),
            )
            .await
            .expect_err("unloaded STT must return clean Err on stt_chunk");
            assert!(
                !err.is_empty() && !err.contains("Base64 decode failed"),
                "expected unloaded STT error (past decode), got: {err}"
            );
        }

        let stop_err = handle(Arc::clone(&state), "stt_stop", json!({}))
            .await
            .expect_err("unloaded STT must return clean Err on stt_stop");
        assert!(
            !stop_err.is_empty(),
            "expected non-empty error on stt_stop without STT model"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn set_language_thieu_sai_kieu_khong_hop_le_va_hop_le_khi_tts_none() {
        let state = test_state();

        for bad_payload in [
            json!({}),
            json!({ "language": null }),
            json!({ "language": 42 }),
            json!({ "language": true }),
            json!({ "language": ["vi"] }),
            json!({ "lang": "vi" }),
        ] {
            let err = handle(Arc::clone(&state), "set_language", bad_payload.clone())
                .await
                .expect_err("missing/non-string language must fail");
            assert_eq!(
                err, "Missing 'language'",
                "unexpected error for payload={bad_payload}"
            );
        }

        // Valid languages update STT cleanly even when TTS is None.
        for valid in ["en", "vi", "vi-VN"] {
            let res = handle(
                Arc::clone(&state),
                "set_language",
                json!({ "language": valid }),
            )
            .await
            .expect("valid language must succeed");
            assert_eq!(res["success"], json!(true));
            assert_eq!(res["language"], json!(valid));
            assert_eq!(state.stt.lock().await.language(), valid);
        }

        // Invalid language fails cleanly and preserves the previous STT language.
        let prev = state.stt.lock().await.language().to_string();
        for invalid in ["", "xx-INVALID", "klingon", "   "] {
            let err = handle(
                Arc::clone(&state),
                "set_language",
                json!({ "language": invalid }),
            )
            .await
            .expect_err("unsupported language must fail");
            assert!(
                err.contains("Unsupported STT language"),
                "expected unsupported language error for {invalid:?}, got: {err}"
            );
            assert_eq!(
                state.stt.lock().await.language(),
                prev,
                "failed set_language must not mutate active STT language"
            );
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn set_vieneu_voice_thieu_hoac_sai_kieu_tham_so_tra_loi_ngay() {
        let state = test_state();
        for bad_payload in [
            json!({}),
            json!({ "voice": null }),
            json!({ "voice": 123 }),
            json!({ "voice": ["Trúc Ly"] }),
            json!({ "enabled": "true" }),
            json!({ "enabled": 1 }),
            json!({ "voice": 42, "enabled": "false" }),
        ] {
            let err = handle(Arc::clone(&state), "set_vieneu_voice", bad_payload.clone())
                .await
                .expect_err("payload without valid voice or enabled must fail");
            assert_eq!(
                err, "Cần ít nhất 'voice' hoặc 'enabled'",
                "unexpected error for payload={bad_payload}"
            );
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn tts_speak_thieu_sai_kieu_text_va_chua_nap_tts_tra_loi_sach() {
        let state = test_state();

        for bad_payload in [
            json!({}),
            json!({ "text": null }),
            json!({ "text": 999 }),
            json!({ "text": false }),
            json!({ "text": ["hello"] }),
            json!({ "message": "hello" }),
        ] {
            let err = handle(Arc::clone(&state), "tts_speak", bad_payload.clone())
                .await
                .expect_err("missing/non-string text must fail");
            assert_eq!(
                err, "Missing 'text'",
                "unexpected error for payload={bad_payload}"
            );
        }

        for flush in [false, true] {
            let err = handle(
                Arc::clone(&state),
                "tts_speak",
                json!({ "text": "Xin chào.", "flush": flush }),
            )
            .await
            .expect_err("tts_speak with tts=None must return clean error");
            assert_eq!(err, "TTS engine not initialized");
        }
    }
}
