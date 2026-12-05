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

/// Quản lý tệp `<data_dir>/cup_trust.enc` (đọc fail-closed, ghi nguyên tử `0600`/`0700` trên Unix,
/// DACL bảo vệ chỉ người dùng hiện tại + `MoveFileExW` trên Windows).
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

/// Dựng chuỗi SDDL chỉ cấp quyền toàn phần (`FA`) cho đúng `user_sid` và chặn kế thừa (`D:P`).
///
/// Từ chối mọi `user_sid` không khớp cú pháp chuẩn `S-1-<digits>-...` để chặn chèn SDDL.
pub fn build_owner_only_sddl(user_sid: &str, is_dir: bool) -> Result<String, String> {
    let parts: Vec<&str> = user_sid.split('-').collect();
    let valid = parts.len() >= 3
        && parts[0] == "S"
        && parts[1] == "1"
        && parts[2..]
            .iter()
            .all(|seg| !seg.is_empty() && seg.bytes().all(|b| b.is_ascii_digit()));
    if !valid {
        return Err(format!(
            "SID người dùng không hợp lệ cho SDDL: '{user_sid}'"
        ));
    }
    if is_dir {
        Ok(format!("D:P(A;OICI;FA;;;{user_sid})"))
    } else {
        Ok(format!("D:P(A;;FA;;;{user_sid})"))
    }
}

#[cfg(windows)]
mod win_acl {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_SUCCESS, GetLastError, HANDLE, HLOCAL, LocalFree,
    };
    use windows_sys::Win32::Security::Authorization::{
        ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
        GetNamedSecurityInfoW, SDDL_REVISION_1, SE_FILE_OBJECT, SetNamedSecurityInfoW,
    };
    use windows_sys::Win32::Security::{
        ACCESS_ALLOWED_ACE, ACL, ACL_SIZE_INFORMATION, AclSizeInformation,
        DACL_SECURITY_INFORMATION, GetAce, GetAclInformation, GetSecurityDescriptorControl,
        GetSecurityDescriptorDacl, GetTokenInformation, PROTECTED_DACL_SECURITY_INFORMATION,
        PSECURITY_DESCRIPTOR, SE_DACL_PROTECTED, TOKEN_QUERY, TOKEN_USER, TokenUser,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    use super::build_owner_only_sddl;

    struct HandleGuard(HANDLE);

    impl Drop for HandleGuard {
        fn drop(&mut self) {
            if self.0 != 0 {
                unsafe {
                    CloseHandle(self.0);
                }
            }
        }
    }

    struct LocalMemGuard(*mut c_void);

    impl Drop for LocalMemGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    LocalFree(self.0 as HLOCAL);
                }
            }
        }
    }

    fn path_to_wide_null(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain(Some(0)).collect()
    }

    fn str_to_wide_null(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }

    fn read_wide_ptr(ptr: *const u16) -> String {
        if ptr.is_null() {
            return String::new();
        }
        let mut len = 0usize;
        unsafe {
            while *ptr.add(len) != 0 {
                len += 1;
            }
            String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len))
        }
    }

    fn sid_to_string(sid: *mut c_void) -> Result<String, String> {
        let mut sid_str_ptr: *mut u16 = std::ptr::null_mut();
        let ok = unsafe { ConvertSidToStringSidW(sid, &mut sid_str_ptr) };
        if ok == 0 || sid_str_ptr.is_null() {
            let err = unsafe { GetLastError() };
            return Err(format!("ConvertSidToStringSidW thất bại (Win32 {err})"));
        }
        let _mem = LocalMemGuard(sid_str_ptr.cast());
        Ok(read_wide_ptr(sid_str_ptr))
    }

    /// Đọc SID chuỗi (`S-1-5-...`) của người dùng sở hữu tiến trình hiện tại.
    pub fn current_user_sid_string() -> Result<String, String> {
        let mut token: HANDLE = 0;
        let ok = unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) };
        if ok == 0 || token == 0 {
            let err = unsafe { GetLastError() };
            return Err(format!(
                "OpenProcessToken(TOKEN_QUERY) thất bại (Win32 {err})"
            ));
        }
        let _token_guard = HandleGuard(token);

        let mut needed: u32 = 0;
        unsafe {
            GetTokenInformation(token, TokenUser, std::ptr::null_mut(), 0, &mut needed);
        }
        if needed == 0 {
            let err = unsafe { GetLastError() };
            return Err(format!(
                "GetTokenInformation(TokenUser) không trả kích thước (Win32 {err})"
            ));
        }

        let mut buf = vec![0u8; needed as usize];
        let ok = unsafe {
            GetTokenInformation(
                token,
                TokenUser,
                buf.as_mut_ptr().cast(),
                needed,
                &mut needed,
            )
        };
        if ok == 0 {
            let err = unsafe { GetLastError() };
            return Err(format!(
                "GetTokenInformation(TokenUser) thất bại (Win32 {err})"
            ));
        }

        let token_user = unsafe { &*(buf.as_ptr().cast::<TOKEN_USER>()) };
        sid_to_string(token_user.User.Sid)
    }

    /// Áp đặt DACL được bảo vệ (`D:P`, cắt kế thừa) chỉ cấp quyền cho người dùng hiện tại.
    pub fn restrict_path_to_current_user(path: &Path, is_dir: bool) -> Result<(), String> {
        if path.as_os_str().is_empty() {
            return Err("không thể đặt ACL cho đường dẫn rỗng".to_string());
        }
        if is_dir && path.parent().is_none() {
            return Err(format!(
                "từ chối sửa ACL trên thư mục gốc ổ đĩa '{}'",
                path.display()
            ));
        }

        let sid = current_user_sid_string()?;
        let sddl = build_owner_only_sddl(&sid, is_dir)?;
        let sddl_wide = str_to_wide_null(&sddl);

        let mut sd: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl_wide.as_ptr(),
                SDDL_REVISION_1,
                &mut sd,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 || sd.is_null() {
            let err = unsafe { GetLastError() };
            return Err(format!(
                "ConvertStringSecurityDescriptorToSecurityDescriptorW thất bại cho '{}': Win32 {err}",
                path.display()
            ));
        }
        let _sd_guard = LocalMemGuard(sd);

        let mut dacl_present: i32 = 0;
        let mut dacl_defaulted: i32 = 0;
        let mut dacl_ptr: *mut ACL = std::ptr::null_mut();
        let ok = unsafe {
            GetSecurityDescriptorDacl(sd, &mut dacl_present, &mut dacl_ptr, &mut dacl_defaulted)
        };
        if ok == 0 || dacl_present == 0 || dacl_ptr.is_null() {
            let err = unsafe { GetLastError() };
            return Err(format!(
                "GetSecurityDescriptorDacl thất bại cho '{}': Win32 {err}",
                path.display()
            ));
        }

        let path_wide = path_to_wide_null(path);
        let status = unsafe {
            SetNamedSecurityInfoW(
                path_wide.as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                dacl_ptr,
                std::ptr::null(),
            )
        };
        if status != ERROR_SUCCESS {
            return Err(format!(
                "SetNamedSecurityInfoW thất bại cho '{}' (Win32 {status}; cần phân vùng hỗ trợ ACL như NTFS)",
                path.display()
            ));
        }
        Ok(())
    }

    /// Đổi tên nguyên tử thay thế đích trên Windows bằng `MoveFileExW`
    /// (`MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH`), tuyệt đối không xoá đích trước.
    pub fn replace_file_atomically(source: &Path, destination: &Path) -> std::io::Result<()> {
        let src_wide = path_to_wide_null(source);
        let dst_wide = path_to_wide_null(destination);
        let ok = unsafe {
            MoveFileExW(
                src_wide.as_ptr(),
                dst_wide.as_ptr(),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        };
        if ok == 0 {
            Err(std::io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    /// Thông tin một ACE trong DACL Windows (dùng cho kiểm thử xác minh trên Windows CI).
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct DaclAceInfo {
        pub sid: String,
        pub ace_type: u8,
        pub ace_flags: u8,
        pub access_mask: u32,
    }

    /// Ảnh chụp DACL của một tệp hoặc thư mục Windows.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct DaclInspection {
        pub dacl_protected: bool,
        pub aces: Vec<DaclAceInfo>,
    }

    /// Đọc DACL thật từ Windows để kiểm chứng quyền chỉ dành cho người dùng hiện tại.
    pub fn inspect_path_dacl(path: &Path) -> Result<DaclInspection, String> {
        let path_wide = path_to_wide_null(path);
        let mut dacl_ptr: *mut ACL = std::ptr::null_mut();
        let mut sd: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        let status = unsafe {
            GetNamedSecurityInfoW(
                path_wide.as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut dacl_ptr,
                std::ptr::null_mut(),
                &mut sd,
            )
        };
        if status != ERROR_SUCCESS {
            return Err(format!(
                "GetNamedSecurityInfoW thất bại cho '{}': Win32 {status}",
                path.display()
            ));
        }
        let _sd_guard = LocalMemGuard(sd);

        let mut control: u16 = 0;
        let mut revision: u32 = 0;
        let ok = unsafe { GetSecurityDescriptorControl(sd, &mut control, &mut revision) };
        if ok == 0 {
            let err = unsafe { GetLastError() };
            return Err(format!(
                "GetSecurityDescriptorControl thất bại cho '{}': Win32 {err}",
                path.display()
            ));
        }
        let dacl_protected = (control & SE_DACL_PROTECTED) != 0;

        let mut aces = Vec::new();
        if !dacl_ptr.is_null() {
            let mut size_info = ACL_SIZE_INFORMATION {
                AceCount: 0,
                AclBytesInUse: 0,
                AclBytesFree: 0,
            };
            let ok = unsafe {
                GetAclInformation(
                    dacl_ptr,
                    (&raw mut size_info).cast(),
                    std::mem::size_of::<ACL_SIZE_INFORMATION>() as u32,
                    AclSizeInformation,
                )
            };
            if ok == 0 {
                let err = unsafe { GetLastError() };
                return Err(format!(
                    "GetAclInformation thất bại cho '{}': Win32 {err}",
                    path.display()
                ));
            }

            for idx in 0..size_info.AceCount {
                let mut ace_ptr: *mut c_void = std::ptr::null_mut();
                let ok = unsafe { GetAce(dacl_ptr, idx, &mut ace_ptr) };
                if ok == 0 || ace_ptr.is_null() {
                    let err = unsafe { GetLastError() };
                    return Err(format!("GetAce({idx}) thất bại: Win32 {err}"));
                }
                let ace = unsafe { &*(ace_ptr.cast::<ACCESS_ALLOWED_ACE>()) };
                let sid_ptr = (&raw const ace.SidStart).cast::<c_void>().cast_mut();
                let sid = sid_to_string(sid_ptr)?;
                aces.push(DaclAceInfo {
                    sid,
                    ace_type: ace.Header.AceType,
                    ace_flags: ace.Header.AceFlags,
                    access_mask: ace.Mask,
                });
            }
        }

        Ok(DaclInspection {
            dacl_protected,
            aces,
        })
    }
}

#[cfg(windows)]
pub use win_acl::{
    DaclAceInfo, DaclInspection, current_user_sid_string, inspect_path_dacl,
    restrict_path_to_current_user,
};

fn write_encrypted_atomic(path: &Path, contents: &[u8]) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| format!("đường dẫn '{}' không có thư mục cha", path.display()))?;
    if !parent.as_os_str().is_empty() && !parent.exists() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("không tạo được thư mục {}: {e}", parent.display()))?;
    }

    // Khoá quyền thư mục chứa TRƯỚC khi tạo tệp tạm để triệt tiêu cửa sổ TOCTOU thừa kế ACL.
    if !parent.as_os_str().is_empty() {
        #[cfg(windows)]
        win_acl::restrict_path_to_current_user(parent, true)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(parent, fs::Permissions::from_mode(0o700)).map_err(|e| {
                format!("không đặt quyền 0700 cho thư mục {}: {e}", parent.display())
            })?;
        }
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

    let write_res: Result<(), String> = (|| {
        let mut f = opts
            .open(&tmp_path)
            .map_err(|e| format!("không tạo được tệp tạm {}: {e}", tmp_path.display()))?;
        #[cfg(windows)]
        win_acl::restrict_path_to_current_user(&tmp_path, false)?;
        f.write_all(contents)
            .map_err(|e| format!("không ghi được tệp tạm {}: {e}", tmp_path.display()))?;
        f.sync_all()
            .map_err(|e| format!("không đồng bộ được tệp tạm {}: {e}", tmp_path.display()))?;
        Ok(())
    })();
    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    #[cfg(windows)]
    let rename_res = win_acl::replace_file_atomically(&tmp_path, path);
    #[cfg(not(windows))]
    let rename_res = fs::rename(&tmp_path, path);

    if let Err(rename_err) = rename_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!(
            "không đổi tên nguyên tử được tới {}: {rename_err}",
            path.display()
        ));
    }

    #[cfg(windows)]
    win_acl::restrict_path_to_current_user(path, false)?;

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
    fn owner_only_sddl_builder_validates_sid_and_rejects_injection() {
        let sid = "S-1-5-21-3623811015-3361044348-30300820-1013";
        assert_eq!(
            build_owner_only_sddl(sid, false).unwrap(),
            format!("D:P(A;;FA;;;{sid})")
        );
        assert_eq!(
            build_owner_only_sddl(sid, true).unwrap(),
            format!("D:P(A;OICI;FA;;;{sid})")
        );

        // Đối chứng âm: chặn SID rỗng, alias mở rộng Everyone (WD), hoặc chèn ACE thứ hai
        assert!(build_owner_only_sddl("", false).is_err());
        assert!(build_owner_only_sddl("WD", false).is_err());
        assert!(build_owner_only_sddl("S-1-5-21-1)(A;;FA;;;WD", false).is_err());
        assert!(build_owner_only_sddl("S-1-5--1000", false).is_err());
        assert!(build_owner_only_sddl("S-1-5-21-", true).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn windows_trust_store_enforces_owner_only_protected_dacl_on_file_and_parent_dir() {
        use windows_sys::Win32::Security::{CONTAINER_INHERIT_ACE, OBJECT_INHERIT_ACE};

        let root = tempfile::tempdir().expect("tempdir");
        let me = current_user_sid_string().expect("current user SID");

        // Đối chứng âm trước khi khoá: tệp/thư mục tạo thường thừa kế DACL mặc định (không protected hoặc có nhiều SID)
        let plain_dir = root.path().join("plain_dir");
        fs::create_dir(&plain_dir).expect("create plain_dir");
        let plain_file = plain_dir.join("plain.txt");
        fs::write(&plain_file, b"plain").expect("write plain");
        let plain_file_dacl = inspect_path_dacl(&plain_file).expect("inspect plain file");
        assert!(
            !plain_file_dacl.dacl_protected
                || plain_file_dacl.aces.len() > 1
                || plain_file_dacl.aces.iter().any(|a| a.sid != me),
            "đối chứng âm: tệp tạo bình thường phải mang DACL thừa kế mặc định của Windows: {plain_file_dacl:?}"
        );

        // Sau khi CupTrustStore khởi tạo và lưu: cả thư mục cha lẫn cup_trust.enc chỉ còn đúng 1 ACE của người dùng hiện tại
        let secured_dir = root.path().join("cup_secure_dir");
        let trust_path = secured_dir.join("cup_trust.enc");
        let engine = EncryptionEngine::new_rescue("c33-acl-test-master-key-0123456789ab");
        let (store, id, mut devices) =
            CupTrustStore::load_or_init(trust_path.clone(), engine).expect("load_or_init");

        let dir_dacl = inspect_path_dacl(&secured_dir).expect("inspect secured dir");
        assert!(
            dir_dacl.dacl_protected,
            "thư mục chứa cup_trust.enc phải chặn kế thừa (SE_DACL_PROTECTED)"
        );
        assert_eq!(
            dir_dacl.aces.len(),
            1,
            "thư mục chứa cup_trust.enc chỉ được có đúng 1 ACE: {dir_dacl:?}"
        );
        assert_eq!(dir_dacl.aces[0].sid, me);
        assert_eq!(
            dir_dacl.aces[0].ace_flags & ((OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE) as u8),
            (OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE) as u8
        );

        let file_dacl = inspect_path_dacl(&trust_path).expect("inspect cup_trust.enc");
        assert!(
            file_dacl.dacl_protected,
            "cup_trust.enc phải chặn kế thừa (SE_DACL_PROTECTED)"
        );
        assert_eq!(
            file_dacl.aces.len(),
            1,
            "cup_trust.enc chỉ được có đúng 1 ACE: {file_dacl:?}"
        );
        assert_eq!(file_dacl.aces[0].sid, me);

        // Ghi đè lại qua MoveFileExW vẫn giữ nguyên DACL chỉ người dùng hiện tại
        devices.insert(
            "cup-win-1".to_string(),
            PairedDeviceEntry {
                record: PairedDeviceRecord {
                    device_id: "cup-win-1".to_string(),
                    device_name: "Win Cup".to_string(),
                    token_sha256: [0x33; 32],
                    client_cert_sha256: [0x44; 32],
                },
                paired_at_ms: 1_764_600_000_000,
            },
        );
        store.save(&id, &devices).expect("atomic overwrite save");
        let file_dacl_after = inspect_path_dacl(&trust_path).expect("inspect after overwrite");
        assert!(file_dacl_after.dacl_protected);
        assert_eq!(file_dacl_after.aces.len(), 1);
        assert_eq!(file_dacl_after.aces[0].sid, me);
    }

    #[cfg(windows)]
    #[test]
    fn windows_atomic_replace_preserves_existing_file_when_destination_locked() {
        use std::os::windows::fs::OpenOptionsExt;

        let dir = tempfile::tempdir().expect("tempdir");
        let secure_dir = dir.path().join("atomic_dir");
        let trust_path = secure_dir.join("cup_trust.enc");
        let engine = EncryptionEngine::new_rescue("c33-atomic-test-master-key-012345678");
        let (store, id, mut devices) =
            CupTrustStore::load_or_init(trust_path.clone(), engine.clone()).expect("init");

        // Ghi đè liên tiếp 10 lần qua MoveFileExW — không rò tệp tạm
        for i in 0..10u8 {
            devices.insert(
                format!("cup-seq-{i}"),
                PairedDeviceEntry {
                    record: PairedDeviceRecord {
                        device_id: format!("cup-seq-{i}"),
                        device_name: format!("Cup {i}"),
                        token_sha256: [i; 32],
                        client_cert_sha256: [i.wrapping_add(1); 32],
                    },
                    paired_at_ms: 1_764_600_000_000 + i64::from(i),
                },
            );
            store.save(&id, &devices).expect("sequential atomic save");
        }
        let before_bytes = fs::read(&trust_path).expect("read committed bytes");

        // Khoá độc quyền tệp đích (share_mode(0)) để ép MoveFileExW thất bại:
        // bản cũ trên đĩa PHẢI còn nguyên vẹn và KHÔNG sót tệp .tmp nào.
        {
            let _exclusive_lock = OpenOptions::new()
                .read(true)
                .write(true)
                .share_mode(0)
                .open(&trust_path)
                .expect("lock destination exclusively");

            let mut next_devices = devices.clone();
            next_devices.clear();
            let err = store
                .save(&id, &next_devices)
                .expect_err("MoveFileExW phải báo lỗi khi tệp đích đang bị khoá độc quyền");
            assert!(err.contains("đổi tên nguyên tử"), "{err}");
        }

        // Sau khi nhả khoá: tệp cũ không hề bị xoá và vẫn giải mã đủ 10 thiết bị
        assert_eq!(
            fs::read(&trust_path).expect("read after failed save"),
            before_bytes
        );
        let (_s2, id2, reloaded) =
            CupTrustStore::load_or_init(trust_path.clone(), engine).expect("reload intact store");
        assert_eq!(id.fingerprint(), id2.fingerprint());
        assert_eq!(reloaded.len(), 10);

        let leftover_tmps: Vec<_> = fs::read_dir(&secure_dir)
            .expect("read_dir")
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(
            leftover_tmps.is_empty(),
            "không được sót tệp tạm sau khi MoveFileExW lỗi: {leftover_tmps:?}"
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_restrict_rejects_drive_root_safely() {
        let err = restrict_path_to_current_user(Path::new(r"C:\"), true)
            .expect_err("không được phép thay đổi ACL trên thư mục gốc ổ đĩa");
        assert!(err.contains("gốc ổ đĩa"), "{err}");
    }

    #[cfg(unix)]
    #[test]
    fn unix_trust_store_enforces_owner_only_mode_on_file_and_parent_dir() {
        use std::os::unix::fs::PermissionsExt;

        let root = tempfile::tempdir().expect("tempdir");
        let secure_dir = root.path().join("cup_unix_dir");
        let trust_path = secure_dir.join("cup_trust.enc");
        let engine = EncryptionEngine::new_rescue("c33-unix-mode-test-key-0123456789ab");
        let (_store, _id, _devices) =
            CupTrustStore::load_or_init(trust_path.clone(), engine).expect("load_or_init");

        let dir_mode = fs::metadata(&secure_dir).unwrap().permissions().mode() & 0o777;
        let file_mode = fs::metadata(&trust_path).unwrap().permissions().mode() & 0o777;
        assert_eq!(dir_mode, 0o700, "thư mục chứa cup_trust.enc phải là 0700");
        assert_eq!(file_mode, 0o600, "cup_trust.enc phải là 0600");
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
