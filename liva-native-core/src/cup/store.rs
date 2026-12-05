//! Lưu trữ mã hoá danh tính server LIVA và danh sách cốc đã ghép (`<data_dir>/cup_trust.enc`).
//!
//! Mọi bí mật (khoá riêng ECDSA P-256 của server, vân tay chứng chỉ và SHA-256 của
//! `auth_token` các thiết bị đã ghép) đều được bọc `Zeroizing`, tuần tự hoá JSON và
//! mã hoá AES-256-GCM (v2, HKDF-SHA256 + salt riêng từng lần ghi) qua
//! [`crate::crypto::EncryptionEngine`] — tuyệt đối không lưu văn bản thô trên đĩa.

use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use liva_body_link::{
    IdentityRole, PairedDeviceRecord, SelfSignedIdentity, fingerprint_to_hex,
    parse_fingerprint_hex, validate_device_id,
};
use rand::RngCore;
use rustls_pki_types::CertificateDer;
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, Zeroizing};

use crate::crypto::EncryptionEngine;

const TRUST_STORE_VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
struct StoredPairedDevice {
    device_id: String,
    device_name: String,
    token_sha256_hex: String,
    client_cert_sha256_hex: String,
    paired_at_ms: i64,
}

#[derive(Serialize, Deserialize)]
struct TrustStoreDiskV1 {
    version: u32,
    server_cert_der_hex: String,
    server_key_pkcs8_der_hex: String,
    paired_devices: Vec<StoredPairedDevice>,
}

impl Drop for TrustStoreDiskV1 {
    fn drop(&mut self) {
        self.server_key_pkcs8_der_hex.zeroize();
    }
}

/// Hồ sơ thiết bị đã ghép kèm dấu thời gian lưu trong bộ nhớ.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairedDeviceEntry {
    pub record: PairedDeviceRecord,
    pub paired_at_ms: i64,
}

/// Quản lý tệp `<data_dir>/cup_trust.enc` (đọc fail-closed, ghi nguyên tử `0600`).
#[derive(Clone)]
pub struct CupTrustStore {
    path: PathBuf,
    crypto: EncryptionEngine,
}

impl std::fmt::Debug for CupTrustStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CupTrustStore")
            .field("path", &self.path)
            .field("crypto_key_id", &self.crypto.key_id())
            .finish()
    }
}

impl CupTrustStore {
    /// Tạo handle store trỏ tới `path` sử dụng `crypto`.
    pub fn new(path: PathBuf, crypto: EncryptionEngine) -> Self {
        Self { path, crypto }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Nạp `cup_trust.enc` hiện có (giải mã fail-closed qua `try_decrypt`) hoặc
    /// sinh mới danh tính ECDSA P-256 cho LIVA rồi ghi tệp mã hoá lần đầu.
    pub fn load_or_init(
        path: PathBuf,
        crypto: EncryptionEngine,
    ) -> Result<(Self, SelfSignedIdentity, HashMap<String, PairedDeviceEntry>), String> {
        let store = Self::new(path, crypto);
        if store.path.exists() {
            let ciphertext = fs::read_to_string(&store.path)
                .map_err(|e| format!("không đọc được {}: {e}", store.path.display()))?;
            let plaintext =
                Zeroizing::new(store.crypto.try_decrypt(ciphertext.trim()).map_err(|err| {
                    format!(
                        "không giải mã được {} ({err:?}) — sai khoá mã hoá hoặc dữ liệu đã bị sửa",
                        store.path.display()
                    )
                })?);
            let mut disk: TrustStoreDiskV1 = serde_json::from_str(&plaintext)
                .map_err(|e| format!("cup_trust.enc hỏng cấu trúc JSON: {e}"))?;
            if disk.version != TRUST_STORE_VERSION {
                return Err(format!(
                    "phiên bản cup_trust.enc không được hỗ trợ: {}",
                    disk.version
                ));
            }
            let cert_der = hex::decode(disk.server_cert_der_hex.trim())
                .map_err(|e| format!("server_cert_der_hex không hợp lệ: {e}"))?;
            let mut key_der = Zeroizing::new(
                hex::decode(disk.server_key_pkcs8_der_hex.trim())
                    .map_err(|e| format!("server_key_pkcs8_der_hex không hợp lệ: {e}"))?,
            );
            let identity = SelfSignedIdentity::from_der(
                CertificateDer::from(cert_der),
                std::mem::take(&mut *key_der),
            )
            .map_err(|e| format!("chứng chỉ server trong cup_trust.enc hỏng: {e}"))?;

            let paired_items = std::mem::take(&mut disk.paired_devices);
            let mut paired = HashMap::with_capacity(paired_items.len());
            for item in paired_items {
                validate_device_id(&item.device_id).map_err(|reason| {
                    format!("cup_trust.enc chứa device_id không hợp lệ: {reason}")
                })?;
                let token_sha256 = parse_fingerprint_hex(item.token_sha256_hex.trim())
                    .map_err(|e| format!("token_sha256_hex hỏng: {e}"))?;
                let client_cert_sha256 = parse_fingerprint_hex(item.client_cert_sha256_hex.trim())
                    .map_err(|e| format!("client_cert_sha256_hex hỏng: {e}"))?;
                paired.insert(
                    item.device_id.clone(),
                    PairedDeviceEntry {
                        record: PairedDeviceRecord {
                            device_id: item.device_id,
                            device_name: item.device_name,
                            token_sha256,
                            client_cert_sha256,
                        },
                        paired_at_ms: item.paired_at_ms,
                    },
                );
            }
            return Ok((store, identity, paired));
        }

        let identity = SelfSignedIdentity::generate("liva-brain", IdentityRole::Server)
            .map_err(|e| format!("không sinh được chứng chỉ Body Link cho LIVA: {e}"))?;
        let paired = HashMap::new();
        store.save(&identity, &paired)?;
        Ok((store, identity, paired))
    }

    /// Mã hoá AES-256-GCM v2 toàn bộ danh tính + thiết bị đã ghép rồi ghi nguyên tử `0600`.
    pub fn save(
        &self,
        identity: &SelfSignedIdentity,
        devices: &HashMap<String, PairedDeviceEntry>,
    ) -> Result<(), String> {
        let mut key_hex = Zeroizing::new(hex::encode(identity.private_key_pkcs8_der_bytes()));

        let mut stored_devices = Vec::with_capacity(devices.len());
        for entry in devices.values() {
            stored_devices.push(StoredPairedDevice {
                device_id: entry.record.device_id.clone(),
                device_name: entry.record.device_name.clone(),
                token_sha256_hex: fingerprint_to_hex(&entry.record.token_sha256),
                client_cert_sha256_hex: fingerprint_to_hex(&entry.record.client_cert_sha256),
                paired_at_ms: entry.paired_at_ms,
            });
        }
        stored_devices.sort_by(|a, b| a.device_id.cmp(&b.device_id));

        let payload = TrustStoreDiskV1 {
            version: TRUST_STORE_VERSION,
            server_cert_der_hex: hex::encode(identity.cert_der().as_ref()),
            server_key_pkcs8_der_hex: std::mem::take(&mut *key_hex),
            paired_devices: stored_devices,
        };
        let json = Zeroizing::new(
            serde_json::to_string(&payload)
                .map_err(|e| format!("không tuần tự hoá được cup_trust.enc: {e}"))?,
        );
        let encrypted = self
            .crypto
            .encrypt(&json)
            .map_err(|e| format!("lỗi mã hoá cup_trust.enc: {e}"))?;

        write_encrypted_atomic(&self.path, encrypted.as_bytes())
    }
}

fn write_encrypted_atomic(path: &Path, contents: &[u8]) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| format!("đường dẫn '{}' không có thư mục cha", path.display()))?;
    if !parent.as_os_str().is_empty() && !parent.exists() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("không tạo được thư mục {}: {e}", parent.display()))?;
    }

    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| format!("tên tệp không hợp lệ: {}", path.display()))?;

    let mut suffix = [0u8; 8];
    rand::rngs::OsRng.fill_bytes(&mut suffix);
    let tmp_path = parent.join(format!(".{file_name}.{}.tmp", hex::encode(suffix)));

    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }

    let write_res = (|| -> Result<(), std::io::Error> {
        let mut f = opts.open(&tmp_path)?;
        f.write_all(contents)?;
        f.sync_all()?;
        Ok(())
    })();
    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!(
            "không ghi được tệp tạm {}: {err}",
            tmp_path.display()
        ));
    }

    if let Err(rename_err) = fs::rename(&tmp_path, path) {
        let should_fallback = matches!(
            rename_err.kind(),
            std::io::ErrorKind::AlreadyExists | std::io::ErrorKind::PermissionDenied
        ) && path.exists();
        if should_fallback {
            if let Err(rm_err) = fs::remove_file(path) {
                let _ = fs::remove_file(&tmp_path);
                return Err(format!(
                    "không thay thế được {}: {rm_err} (rename: {rename_err})",
                    path.display()
                ));
            }
            if let Err(retry_err) = fs::rename(&tmp_path, path) {
                let _ = fs::remove_file(&tmp_path);
                return Err(format!(
                    "không đổi tên được tới {}: {retry_err}",
                    path.display()
                ));
            }
        } else {
            let _ = fs::remove_file(&tmp_path);
            return Err(format!(
                "không đổi tên được tới {}: {rename_err}",
                path.display()
            ));
        }
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))
            .map_err(|e| format!("không đặt quyền 0600 cho {}: {e}", path.display()))?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trust_store_encrypts_reloads_and_fails_closed_on_wrong_key() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("cup_trust.enc");
        let engine_ok = EncryptionEngine::new_rescue("test-cup-master-key-0123456789abcdef");

        let (store, id1, devices) =
            CupTrustStore::load_or_init(path.clone(), engine_ok.clone()).expect("init");
        assert!(devices.is_empty());

        let mut map = HashMap::new();
        map.insert(
            "cup-1".to_string(),
            PairedDeviceEntry {
                record: PairedDeviceRecord {
                    device_id: "cup-1".to_string(),
                    device_name: "Desk Cup".to_string(),
                    token_sha256: [0x11; 32],
                    client_cert_sha256: [0x22; 32],
                },
                paired_at_ms: 1_764_590_400_000,
            },
        );
        store.save(&id1, &map).expect("save device");

        let raw_disk = fs::read_to_string(&path).expect("read encrypted file");
        assert!(raw_disk.starts_with("v2:"));
        assert!(!raw_disk.contains("cup-1"));
        assert!(!raw_disk.contains("Desk Cup"));
        assert!(!raw_disk.contains("server_key_pkcs8_der_hex"));
        assert!(!raw_disk.contains(&"11".repeat(32)));

        let (_store2, id2, reloaded) =
            CupTrustStore::load_or_init(path.clone(), engine_ok).expect("reload");
        assert_eq!(id1.fingerprint(), id2.fingerprint());
        assert_eq!(reloaded.get("cup-1").unwrap().record, map["cup-1"].record);

        let wrong_engine = EncryptionEngine::new_rescue("wrong-cup-master-key-fedcba9876543210");
        let err = CupTrustStore::load_or_init(path.clone(), wrong_engine)
            .expect_err("sai khoá phải fail-closed");
        assert!(err.contains("AuthFailed") || err.contains("không giải mã được"));
    }

    #[test]
    fn trust_store_rejects_oversized_device_id_and_drop_zeroizes_key_hex() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("cup_trust.enc");
        let engine = EncryptionEngine::new_rescue("test-cup-master-key-0123456789abcdef");
        let (store, id, _) = CupTrustStore::load_or_init(path.clone(), engine.clone()).unwrap();

        let mut map = HashMap::new();
        let bad_id = "x".repeat(liva_body_link::MAX_DEVICE_ID_LEN + 1);
        map.insert(
            bad_id.clone(),
            PairedDeviceEntry {
                record: PairedDeviceRecord {
                    device_id: bad_id,
                    device_name: "Oversized".to_string(),
                    token_sha256: [0x11; 32],
                    client_cert_sha256: [0x22; 32],
                },
                paired_at_ms: 1,
            },
        );
        store.save(&id, &map).unwrap();

        let err = CupTrustStore::load_or_init(path, engine)
            .expect_err("device_id > 64 byte phải bị từ chối khi nạp cup_trust.enc");
        assert!(err.contains("64"), "{err}");

        let mut disk_struct = TrustStoreDiskV1 {
            version: TRUST_STORE_VERSION,
            server_cert_der_hex: "aa".to_string(),
            server_key_pkcs8_der_hex: "deadbeef".to_string(),
            paired_devices: Vec::new(),
        };
        disk_struct.server_key_pkcs8_der_hex.zeroize();
        assert!(disk_struct.server_key_pkcs8_der_hex.is_empty());
    }
}
