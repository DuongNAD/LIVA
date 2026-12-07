//! Immutable artifact trust anchor and canonical path verification.

use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

const EMBEDDED_MANIFEST: &str = include_str!("../../data/models-manifest.json");

fn embedded_manifest() -> Result<serde_json::Value, String> {
    serde_json::from_str(EMBEDDED_MANIFEST)
        .map_err(|error| format!("models-manifest nhúng trong binary không hợp lệ: {error}"))
}

/// Bản ghi tải được (URL + SHA-256) đọc từ manifest nhúng bất biến trong binary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmbeddedDownloadSpec {
    pub url: String,
    pub sha256: String,
}

/// Trả về URL và SHA-256 ghim sẵn trong [`EMBEDDED_MANIFEST`] cho một file model tải được.
///
/// Fail-closed (K41 / BL-38 / R6-8): từ chối nếu file không tồn tại trong manifest nhúng,
/// không có `url` tải tự động hợp lệ (ví dụ mục thủ công `url: null`), hoặc thiếu/sai định
/// dạng `sha256` 64 ký tự hex.
pub fn embedded_download_spec(relative_path: &str) -> Result<EmbeddedDownloadSpec, String> {
    let manifest = embedded_manifest()?;
    let entry = manifest["files"]
        .as_array()
        .and_then(|files| {
            files
                .iter()
                .find(|file| file["dest"].as_str() == Some(relative_path))
        })
        .ok_or_else(|| {
            format!("file '{relative_path}' không tồn tại trong manifest nhúng (EMBEDDED_MANIFEST)")
        })?;

    let url = entry["url"]
        .as_str()
        .map(str::trim)
        .filter(|u| !u.is_empty())
        .ok_or_else(|| {
            format!(
                "file '{relative_path}' không có URL tải tự động hợp lệ trong manifest nhúng (EMBEDDED_MANIFEST)"
            )
        })?
        .to_owned();

    let sha256 = entry["sha256"]
        .as_str()
        .filter(|hash| crate::setup::la_hex_sha256(hash))
        .ok_or_else(|| {
            format!(
                "file '{relative_path}' không có SHA-256 hợp lệ trong manifest nhúng (EMBEDDED_MANIFEST)"
            )
        })?
        .to_owned();

    Ok(EmbeddedDownloadSpec { url, sha256 })
}

/// Return the pinned SHA-256 for any file entry in the embedded manifest.
///
/// Unlike [`embedded_model_hash`], this is not restricted to `llm: true` and
/// is therefore suitable for native runtime artifacts such as wake models.
pub fn embedded_file_hash(relative_path: &str) -> Result<String, String> {
    let manifest = embedded_manifest()?;
    manifest["files"]
        .as_array()
        .and_then(|files| {
            files
                .iter()
                .find(|file| file["dest"].as_str() == Some(relative_path))
        })
        .and_then(|file| file["sha256"].as_str())
        .filter(|hash| crate::setup::la_hex_sha256(hash))
        .map(str::to_owned)
        .ok_or_else(|| {
            format!("artifact '{relative_path}' không có SHA-256 hợp lệ trong trust manifest")
        })
}

pub fn embedded_model_hash(relative_path: &str) -> Result<String, String> {
    let manifest = embedded_manifest()?;
    manifest["files"]
        .as_array()
        .and_then(|files| {
            files.iter().find(|file| {
                file["llm"].as_bool().unwrap_or(false)
                    && file["dest"].as_str() == Some(relative_path)
            })
        })
        .and_then(|file| file["sha256"].as_str())
        .filter(|hash| crate::setup::la_hex_sha256(hash))
        .map(str::to_owned)
        .ok_or_else(|| {
            format!("model '{relative_path}' không có SHA-256 hợp lệ trong trust manifest")
        })
}

pub fn embedded_runtime_artifact_hash(name: &str) -> Result<String, String> {
    let manifest = embedded_manifest()?;
    manifest["runtimeArtifacts"][name]["sha256"]
        .as_str()
        .filter(|hash| crate::setup::la_hex_sha256(hash))
        .map(str::to_owned)
        .ok_or_else(|| {
            format!("runtime artifact '{name}' không có SHA-256 hợp lệ trong trust manifest")
        })
}

fn sha256_file(path: &Path) -> Result<String, String> {
    let mut file =
        File::open(path).map_err(|error| format!("không mở được {}: {error}", path.display()))?;
    let mut digest = Sha256::new();
    let mut buffer = vec![0_u8; 1024 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|error| format!("không băm được {}: {error}", path.display()))?;
        if read == 0 {
            break;
        }
        digest.update(&buffer[..read]);
    }
    Ok(digest
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

pub fn verify_trusted_file(
    trust_root: &Path,
    candidate: &Path,
    expected_sha256: &str,
) -> Result<PathBuf, String> {
    if !crate::setup::la_hex_sha256(expected_sha256) {
        return Err("SHA-256 mong đợi không hợp lệ".to_string());
    }
    if candidate
        .components()
        .any(|component| component == Component::ParentDir)
    {
        return Err("artifact path không được chứa '..'".to_string());
    }

    let canonical_root = trust_root
        .canonicalize()
        .map_err(|error| format!("không canonicalize được trust root: {error}"))?;
    let joined = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        canonical_root.join(candidate)
    };
    let canonical_file = joined.canonicalize().map_err(|error| {
        format!(
            "không canonicalize được artifact {}: {error}",
            joined.display()
        )
    })?;
    if !canonical_file.starts_with(&canonical_root) {
        return Err(format!(
            "artifact {} thoát khỏi trust root {}",
            canonical_file.display(),
            canonical_root.display()
        ));
    }
    if !canonical_file
        .metadata()
        .map_err(|error| format!("không đọc được metadata artifact: {error}"))?
        .is_file()
    {
        return Err(format!(
            "artifact không phải file: {}",
            canonical_file.display()
        ));
    }

    let actual = crate::llm::trust_cache::check_or_verify_artifact(
        &canonical_file,
        expected_sha256,
        sha256_file,
    )?;
    if !actual.eq_ignore_ascii_case(expected_sha256) {
        return Err(crate::llm::trust_cache::format_sha256_mismatch_error(
            expected_sha256,
            &actual,
        ));
    }
    Ok(canonical_file)
}

pub fn verify_model_artifact(models_root: &Path, candidate: &Path) -> Result<PathBuf, String> {
    if candidate
        .components()
        .any(|component| component == Component::ParentDir)
    {
        return Err("model_path không được chứa '..'".to_string());
    }
    let extension_ok = candidate
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("gguf"));
    if !extension_ok {
        return Err("model_path phải là file .gguf".to_string());
    }

    let canonical_root = models_root
        .canonicalize()
        .map_err(|error| format!("không canonicalize được models root: {error}"))?;
    let canonical_file = if candidate.is_absolute() {
        candidate
            .canonicalize()
            .map_err(|error| format!("không canonicalize được model: {error}"))?
    } else {
        canonical_root
            .join(candidate)
            .canonicalize()
            .map_err(|error| format!("không canonicalize được model: {error}"))?
    };
    let relative = canonical_file
        .strip_prefix(&canonical_root)
        .map_err(|_| "model thoát khỏi canonical models root".to_string())?;
    let manifest_path = relative.to_string_lossy().replace('\\', "/");
    let hash = embedded_model_hash(&manifest_path)?;
    verify_trusted_file(&canonical_root, &canonical_file, &hash)
}

/// Phiên bản bất đồng bộ của [`verify_model_artifact`], đẩy việc đọc và băm đĩa sang
/// `tokio::task::spawn_blocking` để không chặn luồng worker async.
pub async fn verify_model_artifact_async(
    models_root: PathBuf,
    candidate: PathBuf,
) -> Result<PathBuf, String> {
    tokio::task::spawn_blocking(move || verify_model_artifact(&models_root, &candidate))
        .await
        .map_err(|err| format!("lỗi luồng nền khi xác minh model: {err}"))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(flavor = "current_thread")]
    async fn verify_model_artifact_async_preserves_errors_without_blocking_worker() {
        let dir = std::env::temp_dir();
        let bg = tokio::spawn(async { 42usize });

        let sync_parent = verify_model_artifact(&dir, Path::new("../evil.gguf"));
        let async_parent =
            verify_model_artifact_async(dir.clone(), PathBuf::from("../evil.gguf")).await;
        assert_eq!(async_parent, sync_parent);

        let sync_ext = verify_model_artifact(&dir, Path::new("model.bin"));
        let async_ext = verify_model_artifact_async(dir, PathBuf::from("model.bin")).await;
        assert_eq!(async_ext, sync_ext);

        assert_eq!(bg.await.unwrap(), 42);
    }

    #[test]
    fn embedded_download_spec_tra_ve_url_va_hash_cho_onnx_hop_le_va_chan_muc_la_hoac_thu_cong() {
        let vad = embedded_download_spec("models/silero_vad_v6.onnx")
            .expect("silero_vad_v6.onnx phải có trong EMBEDDED_MANIFEST");
        assert!(vad.url.starts_with("https://"), "url={}", vad.url);
        assert!(
            crate::setup::la_hex_sha256(&vad.sha256),
            "sha256={}",
            vad.sha256
        );

        let err_missing =
            embedded_download_spec("models/khong_ton_tai_k41.onnx").expect_err("phải từ chối");
        assert!(err_missing.contains("EMBEDDED_MANIFEST"), "{err_missing}");

        let err_manual = embedded_download_spec("models/wake_lyra_best_medium.onnx")
            .expect_err("mục url: null không được coi là tải tự động");
        assert!(err_manual.contains("EMBEDDED_MANIFEST"), "{err_manual}");
    }
}
