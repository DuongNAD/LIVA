//! Ghép đôi SPAKE2 2 vòng ràng buộc dấu vân tay chứng chỉ TLS hai phía (`10-body-link-spec.md §6.3`).
//!
//! Bất biến bảo mật (`QD-BODYLINK` Q1):
//! - Dùng SPAKE2 (`Ed25519Group`), mật khẩu 6 chữ số `XXX-XXX`, ràng buộc `fp_cup` & `fp_liva`.
//! - `PAIR_CHALLENGE` chỉ gửi `spake_msg_b` (chưa gửi `server_confirm`), tránh dò ngoại tuyến.
//! - Cửa sổ ghép đôi mặc định TTL 120 s và `MAX_PAIR_ATTEMPTS = 1`: chỉ 1 lần thử (dù sai) là huỷ mã ngay.

use std::fmt;
use std::time::{Duration, Instant};

use hmac::{Hmac, KeyInit, Mac};
use rand::{Rng, RngCore, rngs::OsRng};
use sha2::{Digest, Sha256};
use spake2::{Ed25519Group, Identity, Password, Spake2};
use zeroize::Zeroizing;

use crate::tls::{CertFingerprint, ct_eq_32, fingerprint_to_hex, parse_fingerprint_hex};
use crate::{
    ErrorCode, PROTOCOL_VERSION_MAJOR, PairChallenge, PairConfirm, PairResult, PairStart,
    validate_device_id,
};

type HmacSha256 = Hmac<Sha256>;

/// Lỗi phát sinh trong phiên ghép đôi SPAKE2.
#[derive(Debug, thiserror::Error)]
pub enum PairingError {
    #[error("mã ghép đôi phải gồm đúng 6 chữ số dạng XXX-XXX hoặc XXXXXX")]
    InvalidCode,
    #[error("phiên bản giao thức ghép đôi không được hỗ trợ: {0}")]
    UnsupportedProtocol(u8),
    #[error("thông điệp SPAKE2 không hợp lệ: {0}")]
    InvalidMessage(String),
    #[error("trao đổi khoá SPAKE2 thất bại")]
    Spake2Failed,
    #[error("mã xác nhận SPAKE2 không khớp (sai mã 6 số hoặc lệch vân tay TLS)")]
    ConfirmMismatch,
    #[error("máy chủ từ chối cấp token ghép đôi")]
    ServerRejected,
    #[error("vân tay chứng chỉ máy chủ trả về không khớp phiên TLS hiện tại")]
    FingerprintMismatch,
}

/// Hồ sơ thiết bị đã ghép đôi lưu ở phía LIVA (`token_sha256` + `client_cert_sha256`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairedDeviceRecord {
    pub device_id: String,
    pub device_name: String,
    pub token_sha256: [u8; 32],
    pub client_cert_sha256: CertFingerprint,
}

/// Thông tin đăng nhập thiết bị sau khi cốc ghép đôi thành công (`Debug` che `device_token`).
#[derive(Clone, PartialEq, Eq)]
pub struct PairedCredentials {
    pub device_id: String,
    pub device_token: String,
    pub pinned_server_cert_sha256: CertFingerprint,
}

impl fmt::Debug for PairedCredentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PairedCredentials")
            .field("device_id", &self.device_id)
            .field("device_token", &"[REDACTED]")
            .field(
                "pinned_server_cert_sha256",
                &fingerprint_to_hex(&self.pinned_server_cert_sha256),
            )
            .finish()
    }
}

/// Sinh mã ghép đôi 6 chữ số ngẫu nhiên bằng CSPRNG (`"XXX-XXX"`).
pub fn generate_pairing_code() -> Zeroizing<String> {
    let n: u32 = OsRng.gen_range(0..1_000_000);
    Zeroizing::new(format!("{:03}-{:03}", n / 1000, n % 1000))
}

/// Chuẩn hoá mã ghép đôi `"XXX-XXX"` hoặc `"XXXXXX"` về chuỗi 6 chữ số ASCII `"XXXXXX"`.
pub fn normalize_pairing_code(input: &str) -> Result<Zeroizing<String>, PairingError> {
    if input.len() == 6 && input.bytes().all(|b| b.is_ascii_digit()) {
        Ok(Zeroizing::new(input.to_string()))
    } else if input.len() == 7 && input.as_bytes()[3] == b'-' {
        let mut s = Zeroizing::new(String::with_capacity(6));
        s.push_str(&input[..3]);
        s.push_str(&input[4..]);
        if !s.bytes().all(|b| b.is_ascii_digit()) {
            return Err(PairingError::InvalidCode);
        }
        Ok(s)
    } else {
        Err(PairingError::InvalidCode)
    }
}

/// Dựng URI mã QR theo đúng `10-body-link-spec.md §6.3`.
pub fn format_pairing_qr_uri(
    host: &str,
    port: u16,
    fp_liva: &CertFingerprint,
    code: &str,
) -> Result<String, PairingError> {
    let normalized = normalize_pairing_code(code)?;
    Ok(format!(
        "liva-pair://v1?host={host}&port={port}&fp={}&code={}",
        fingerprint_to_hex(fp_liva),
        normalized.as_str()
    ))
}

/// Sinh `device_token` ngẫu nhiên 256-bit (64 ký tự hex) bằng CSPRNG.
pub fn generate_device_token() -> Zeroizing<String> {
    let mut raw = Zeroizing::new([0u8; 32]);
    OsRng.fill_bytes(&mut *raw);
    Zeroizing::new(hex::encode(*raw))
}

/// Băm `auth_token` bằng SHA-256 để cất vào `KeyStore` thay vì lưu plaintext.
pub fn hash_auth_token(token: &str) -> [u8; 32] {
    let digest = Sha256::digest(token.as_bytes());
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

/// Kiểm tra `auth_token` theo thời gian hằng với bản băm đã lưu.
pub fn verify_auth_token(token: &str, expected_sha256: &[u8; 32]) -> bool {
    let actual = hash_auth_token(token);
    ct_eq_32(&actual, expected_sha256)
}

enum PairingWindowState {
    Disabled,
    Open {
        code_digits: Zeroizing<String>,
        expires_at: Instant,
    },
    Locked,
}

/// Cửa sổ ghép đôi phía máy chủ LIVA: tắt mặc định, TTL 120 s, chỉ cho 1 lần thử (`Debug` che mã).
pub struct PairingWindow {
    state: PairingWindowState,
}

impl fmt::Debug for PairingWindow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.state {
            PairingWindowState::Disabled => f.write_str("PairingWindow(Disabled)"),
            PairingWindowState::Locked => f.write_str("PairingWindow(Locked)"),
            PairingWindowState::Open { expires_at, .. } => f
                .debug_struct("PairingWindow::Open")
                .field("code", &"[REDACTED]")
                .field("expires_at", expires_at)
                .finish(),
        }
    }
}

impl Default for PairingWindow {
    fn default() -> Self {
        Self::new()
    }
}

impl PairingWindow {
    pub fn new() -> Self {
        Self {
            state: PairingWindowState::Disabled,
        }
    }

    /// Mở cửa sổ ghép đôi với mã ngẫu nhiên mới và thời hạn `ttl`, trả về `"XXX-XXX"`.
    pub fn open(&mut self, ttl: Duration) -> Zeroizing<String> {
        let formatted = generate_pairing_code();
        let digits = normalize_pairing_code(&formatted).expect("mã tự sinh hợp lệ");
        self.state = PairingWindowState::Open {
            code_digits: digits,
            expires_at: Instant::now() + ttl,
        };
        formatted
    }

    /// Mở cửa sổ ghép đôi với mã chỉ định trước (chỉ dành cho unit test), trả về `"XXX-XXX"`.
    #[cfg(test)]
    fn open_with_code(
        &mut self,
        code: &str,
        ttl: Duration,
    ) -> Result<Zeroizing<String>, PairingError> {
        let digits = normalize_pairing_code(code)?;
        let formatted = Zeroizing::new(format!("{}-{}", &digits[..3], &digits[3..]));
        self.state = PairingWindowState::Open {
            code_digits: digits,
            expires_at: Instant::now() + ttl,
        };
        Ok(formatted)
    }

    /// Đóng hoàn toàn cửa sổ ghép đôi (về `ERR_PAIR_DISABLED`).
    pub fn close(&mut self) {
        self.state = PairingWindowState::Disabled;
    }

    /// Rút nguyên tử lượt thử duy nhất (`MAX_PAIR_ATTEMPTS = 1`): gọi lần 2 trở đi trả `ErrPairLocked`.
    pub fn claim_attempt(&mut self, now: Instant) -> Result<Zeroizing<String>, ErrorCode> {
        let prev = std::mem::replace(&mut self.state, PairingWindowState::Locked);
        match prev {
            PairingWindowState::Disabled => {
                self.state = PairingWindowState::Disabled;
                Err(ErrorCode::ErrPairDisabled)
            }
            PairingWindowState::Locked => Err(ErrorCode::ErrPairLocked),
            PairingWindowState::Open {
                code_digits,
                expires_at,
            } => {
                if now > expires_at {
                    Err(ErrorCode::ErrPairLocked)
                } else {
                    Ok(code_digits)
                }
            }
        }
    }
}

fn spake_identities(fp_cup: &CertFingerprint, fp_liva: &CertFingerprint) -> (Identity, Identity) {
    let mut id_a = Vec::with_capacity(9 + 32);
    id_a.extend_from_slice(b"liva-cup:");
    id_a.extend_from_slice(fp_cup);

    let mut id_b = Vec::with_capacity(11 + 32);
    id_b.extend_from_slice(b"liva-brain:");
    id_b.extend_from_slice(fp_liva);

    (Identity::new(&id_a), Identity::new(&id_b))
}

fn compute_confirm_tags(
    k_pake: &[u8],
    fp_cup: &CertFingerprint,
    fp_liva: &CertFingerprint,
    msg_a: &[u8],
    msg_b: &[u8],
    device_id: &str,
) -> ([u8; 32], [u8; 32]) {
    let mut transcript =
        Vec::with_capacity(23 + 32 + 32 + msg_a.len() + msg_b.len() + device_id.len());
    transcript.extend_from_slice(b"liva-body-link-pake-v1\0");
    transcript.extend_from_slice(fp_cup);
    transcript.extend_from_slice(fp_liva);
    transcript.extend_from_slice(msg_a);
    transcript.extend_from_slice(msg_b);
    transcript.extend_from_slice(device_id.as_bytes());

    let client_tag = hmac_tag(k_pake, b"client-confirm\0", &transcript);
    let server_tag = hmac_tag(k_pake, b"server-confirm\0", &transcript);
    (client_tag, server_tag)
}

fn hmac_tag(key: &[u8], label: &[u8], transcript: &[u8]) -> [u8; 32] {
    let mut mac = <HmacSha256 as KeyInit>::new_from_slice(key)
        .expect("HMAC-SHA256 chấp nhận mọi độ dài khoá");
    mac.update(label);
    mac.update(transcript);
    let bytes = mac.finalize().into_bytes();
    let mut out = [0u8; 32];
    out.copy_from_slice(&bytes);
    out
}

fn decode_hex_bytes(s: &str) -> Result<Vec<u8>, PairingError> {
    if s.is_empty() || !s.len().is_multiple_of(2) || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(PairingError::InvalidMessage(
            "chuỗi hex SPAKE2 không hợp lệ".to_string(),
        ));
    }
    hex::decode(s).map_err(|e| PairingError::InvalidMessage(e.to_string()))
}

fn decode_hex_32(s: &str) -> Result<[u8; 32], PairingError> {
    let bytes = decode_hex_bytes(s)?;
    if bytes.len() != 32 {
        return Err(PairingError::InvalidMessage(
            "tag HMAC phải dài đúng 32 byte".to_string(),
        ));
    }
    let mut out = [0u8; 32];
    out.copy_from_slice(&bytes);
    Ok(out)
}

/// Máy trạng thái ghép đôi SPAKE2 ở phía cốc (Client).
pub struct ClientPairingSession {
    spake: Option<Spake2<Ed25519Group>>,
    fp_cup: CertFingerprint,
    fp_liva: CertFingerprint,
    device_id: String,
    msg_a: Vec<u8>,
    expected_server_confirm: Option<Zeroizing<[u8; 32]>>,
}

impl ClientPairingSession {
    /// Vòng 1 phía cốc: sinh `PAIR_START` gắn chặt `(fp_cup, fp_liva)`.
    pub fn start(
        code: &str,
        fp_cup: CertFingerprint,
        fp_liva: CertFingerprint,
        device_id: String,
        device_name: String,
    ) -> Result<(Self, PairStart), PairingError> {
        validate_device_id(&device_id)
            .map_err(|reason| PairingError::InvalidMessage(reason.to_string()))?;
        let code_digits = normalize_pairing_code(code)?;
        let (id_a, id_b) = spake_identities(&fp_cup, &fp_liva);
        let password = Password::new(code_digits.as_bytes());
        let (spake, msg_a) = Spake2::<Ed25519Group>::start_a(&password, &id_a, &id_b);

        let start = PairStart {
            protocol_major: PROTOCOL_VERSION_MAJOR,
            device_id: device_id.clone(),
            device_name,
            spake_msg_a: hex::encode(&msg_a),
        };
        Ok((
            Self {
                spake: Some(spake),
                fp_cup,
                fp_liva,
                device_id,
                msg_a,
                expected_server_confirm: None,
            },
            start,
        ))
    }

    /// Vòng 2 phía cốc: xử lý `PAIR_CHALLENGE` và sinh `PAIR_CONFIRM`.
    pub fn handle_challenge(
        &mut self,
        challenge: &PairChallenge,
    ) -> Result<PairConfirm, PairingError> {
        let spake = self.spake.take().ok_or_else(|| {
            PairingError::InvalidMessage("phiên SPAKE2 client đã kết thúc trước đó".to_string())
        })?;
        let msg_b = decode_hex_bytes(&challenge.spake_msg_b)?;
        let k_pake = Zeroizing::new(
            spake
                .finish(&msg_b)
                .map_err(|_| PairingError::Spake2Failed)?,
        );
        let (client_confirm, server_confirm) = compute_confirm_tags(
            &k_pake,
            &self.fp_cup,
            &self.fp_liva,
            &self.msg_a,
            &msg_b,
            &self.device_id,
        );
        self.expected_server_confirm = Some(Zeroizing::new(server_confirm));
        Ok(PairConfirm {
            client_confirm: hex::encode(client_confirm),
        })
    }

    /// Kiểm tra `PAIR_RESULT` ở thời gian hằng (`server_confirm` + `pinned_cert_sha256`).
    pub fn verify_result(self, result: &PairResult) -> Result<PairedCredentials, PairingError> {
        if !result.accepted || result.device_id != self.device_id {
            return Err(PairingError::ServerRejected);
        }
        let expected_server_confirm = self.expected_server_confirm.ok_or_else(|| {
            PairingError::InvalidMessage("chưa hoàn tất bước PAIR_CHALLENGE".to_string())
        })?;
        let actual_fp = parse_fingerprint_hex(&result.pinned_cert_sha256)
            .map_err(|_| PairingError::FingerprintMismatch)?;
        if !ct_eq_32(&actual_fp, &self.fp_liva) {
            return Err(PairingError::FingerprintMismatch);
        }
        let actual_confirm = decode_hex_32(&result.server_confirm)?;
        if !ct_eq_32(&actual_confirm, &expected_server_confirm) {
            return Err(PairingError::ConfirmMismatch);
        }
        Ok(PairedCredentials {
            device_id: result.device_id.clone(),
            device_token: result.device_token.clone(),
            pinned_server_cert_sha256: self.fp_liva,
        })
    }
}

/// Máy trạng thái ghép đôi SPAKE2 ở phía LIVA (Server).
pub struct ServerPairingSession {
    device_id: String,
    device_name: String,
    fp_cup: CertFingerprint,
    fp_liva: CertFingerprint,
    expected_client_confirm: Zeroizing<[u8; 32]>,
    server_confirm: Zeroizing<[u8; 32]>,
}

impl ServerPairingSession {
    /// Vòng 1 phía LIVA: tiếp nhận `PAIR_START` và trả `PAIR_CHALLENGE` (chỉ có `spake_msg_b`).
    pub fn respond(
        code: &str,
        fp_cup: CertFingerprint,
        fp_liva: CertFingerprint,
        start: &PairStart,
    ) -> Result<(Self, PairChallenge), PairingError> {
        if start.protocol_major != PROTOCOL_VERSION_MAJOR {
            return Err(PairingError::UnsupportedProtocol(start.protocol_major));
        }
        validate_device_id(&start.device_id)
            .map_err(|reason| PairingError::InvalidMessage(reason.to_string()))?;
        let code_digits = normalize_pairing_code(code)?;
        let msg_a = decode_hex_bytes(&start.spake_msg_a)?;
        let (id_a, id_b) = spake_identities(&fp_cup, &fp_liva);
        let password = Password::new(code_digits.as_bytes());
        let (spake, msg_b) = Spake2::<Ed25519Group>::start_b(&password, &id_a, &id_b);
        let k_pake = Zeroizing::new(
            spake
                .finish(&msg_a)
                .map_err(|_| PairingError::Spake2Failed)?,
        );
        let (expected_client_confirm, server_confirm) =
            compute_confirm_tags(&k_pake, &fp_cup, &fp_liva, &msg_a, &msg_b, &start.device_id);

        let challenge = PairChallenge {
            spake_msg_b: hex::encode(&msg_b),
        };
        Ok((
            Self {
                device_id: start.device_id.clone(),
                device_name: start.device_name.clone(),
                fp_cup,
                fp_liva,
                expected_client_confirm: Zeroizing::new(expected_client_confirm),
                server_confirm: Zeroizing::new(server_confirm),
            },
            challenge,
        ))
    }

    /// Vòng 2 phía LIVA: so sánh `client_confirm` ở thời gian hằng rồi cấp token 256-bit.
    pub fn verify_confirm(
        self,
        confirm: &PairConfirm,
    ) -> Result<(PairedDeviceRecord, PairResult), PairingError> {
        let actual_confirm = decode_hex_32(&confirm.client_confirm)?;
        if !ct_eq_32(&actual_confirm, &self.expected_client_confirm) {
            return Err(PairingError::ConfirmMismatch);
        }
        let token = generate_device_token();
        let token_sha256 = hash_auth_token(&token);
        let record = PairedDeviceRecord {
            device_id: self.device_id.clone(),
            device_name: self.device_name,
            token_sha256,
            client_cert_sha256: self.fp_cup,
        };
        let result = PairResult {
            accepted: true,
            device_id: self.device_id,
            device_token: token.to_string(),
            pinned_cert_sha256: fingerprint_to_hex(&self.fp_liva),
            server_confirm: hex::encode(*self.server_confirm),
        };
        Ok((record, result))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_fp(byte: u8) -> CertFingerprint {
        [byte; 32]
    }

    #[test]
    fn chuan_hoa_ma_va_tao_qr_uri() {
        let code = generate_pairing_code();
        assert_eq!(code.len(), 7);
        let digits = normalize_pairing_code(&code).unwrap();
        assert_eq!(digits.len(), 6);
        assert_eq!(
            normalize_pairing_code(&digits).unwrap().as_str(),
            digits.as_str()
        );

        assert!(normalize_pairing_code("12345").is_err());
        assert!(normalize_pairing_code("1234567").is_err());
        assert!(normalize_pairing_code("12a-456").is_err());
        assert!(normalize_pairing_code("12-3456").is_err());

        let uri = format_pairing_qr_uri("192.168.1.50", 9443, &fake_fp(0xAB), &code).unwrap();
        assert!(uri.starts_with("liva-pair://v1?host=192.168.1.50&port=9443&fp="));
        assert!(uri.ends_with(&format!("&code={}", digits.as_str())));
    }

    #[test]
    fn cua_so_ghep_doi_chi_cho_mot_luot_va_het_ttl() {
        let mut win = PairingWindow::new();
        let now = Instant::now();
        assert_eq!(
            win.claim_attempt(now).unwrap_err(),
            ErrorCode::ErrPairDisabled
        );

        let code = win
            .open_with_code("482-910", Duration::from_secs(120))
            .unwrap();
        assert_eq!(code.as_str(), "482-910");
        assert_eq!(win.claim_attempt(now).unwrap().as_str(), "482910");
        // Lần rút thứ 2 lập tức bị khoá (MAX_PAIR_ATTEMPTS = 1)
        assert_eq!(
            win.claim_attempt(now).unwrap_err(),
            ErrorCode::ErrPairLocked
        );

        // Hết TTL cũng bị khoá
        win.open_with_code("111-222", Duration::from_secs(120))
            .unwrap();
        let expired = now + Duration::from_secs(121);
        assert_eq!(
            win.claim_attempt(expired).unwrap_err(),
            ErrorCode::ErrPairLocked
        );

        // Đóng cửa sổ trả ErrPairDisabled
        win.close();
        assert_eq!(
            win.claim_attempt(now).unwrap_err(),
            ErrorCode::ErrPairDisabled
        );
    }

    #[test]
    fn spake2_thanh_cong_va_tu_choi_sai_ma_hoac_sai_van_tay() {
        let fp_cup = fake_fp(0x11);
        let fp_liva = fake_fp(0x22);

        // 1. Khớp cả mã và 2 dấu vân tay
        let (mut cli, start) = ClientPairingSession::start(
            "654-321",
            fp_cup,
            fp_liva,
            "cup-01".to_string(),
            "Lyra Cup".to_string(),
        )
        .unwrap();
        let (srv, challenge) =
            ServerPairingSession::respond("654321", fp_cup, fp_liva, &start).unwrap();
        let confirm = cli.handle_challenge(&challenge).unwrap();
        let (record, result) = srv.verify_confirm(&confirm).unwrap();
        let creds = cli.verify_result(&result).unwrap();
        assert_eq!(record.client_cert_sha256, fp_cup);
        assert_eq!(creds.pinned_server_cert_sha256, fp_liva);
        assert!(verify_auth_token(&creds.device_token, &record.token_sha256));
        assert!(!verify_auth_token(&"f".repeat(64), &record.token_sha256));

        // 2. Sai mã 6 chữ số -> ConfirmMismatch
        let (mut cli_bad, start_bad) = ClientPairingSession::start(
            "000-000",
            fp_cup,
            fp_liva,
            "cup-01".to_string(),
            "Lyra Cup".to_string(),
        )
        .unwrap();
        let (srv_ok, ch_bad) =
            ServerPairingSession::respond("654-321", fp_cup, fp_liva, &start_bad).unwrap();
        let confirm_bad = cli_bad.handle_challenge(&ch_bad).unwrap();
        assert!(matches!(
            srv_ok.verify_confirm(&confirm_bad),
            Err(PairingError::ConfirmMismatch)
        ));

        // 3. MiTM thay đổi dấu vân tay phía LIVA (fp_liva) -> ConfirmMismatch
        let (mut cli_mitm, start_mitm) = ClientPairingSession::start(
            "654-321",
            fp_cup,
            fake_fp(0x99),
            "cup-01".to_string(),
            "Lyra Cup".to_string(),
        )
        .unwrap();
        let (srv_real, ch_mitm) =
            ServerPairingSession::respond("654-321", fp_cup, fp_liva, &start_mitm).unwrap();
        let confirm_mitm = cli_mitm.handle_challenge(&ch_mitm).unwrap();
        assert!(matches!(
            srv_real.verify_confirm(&confirm_mitm),
            Err(PairingError::ConfirmMismatch)
        ));
    }

    #[test]
    fn spake2_tu_choi_khi_lech_fp_cup() {
        let fp_cup = fake_fp(0x11);
        let fp_cup_other = fake_fp(0x88);
        let fp_liva = fake_fp(0x22);

        // Cùng mã 6 số, cùng fp_liva, chỉ khác fp_cup -> ConfirmMismatch
        let (mut cli, start) = ClientPairingSession::start(
            "654-321",
            fp_cup,
            fp_liva,
            "cup-01".to_string(),
            "Lyra Cup".to_string(),
        )
        .unwrap();
        let (srv, challenge) =
            ServerPairingSession::respond("654-321", fp_cup_other, fp_liva, &start).unwrap();
        let confirm = cli.handle_challenge(&challenge).unwrap();
        assert!(matches!(
            srv.verify_confirm(&confirm),
            Err(PairingError::ConfirmMismatch)
        ));
    }

    #[test]
    fn pairing_window_and_credentials_debug_redact_secrets() {
        let mut win = PairingWindow::new();
        let code = win
            .open_with_code("739-104", Duration::from_secs(120))
            .unwrap();
        let digits = normalize_pairing_code(&code).unwrap();
        let win_dbg = format!("{win:?}");
        assert!(win_dbg.contains("[REDACTED]"), "{win_dbg}");
        assert!(!win_dbg.contains(digits.as_str()), "{win_dbg}");

        let secret_token = "ef".repeat(32);
        let creds = PairedCredentials {
            device_id: "cup-1".to_string(),
            device_token: secret_token.clone(),
            pinned_server_cert_sha256: fake_fp(0x44),
        };
        let creds_dbg = format!("{creds:?}");
        assert!(creds_dbg.contains("[REDACTED]"), "{creds_dbg}");
        assert!(!creds_dbg.contains(&secret_token), "{creds_dbg}");
    }

    #[test]
    fn pairing_rejects_oversized_device_id() {
        let too_long = "d".repeat(crate::MAX_DEVICE_ID_LEN + 1);
        let err_cli = ClientPairingSession::start(
            "123-456",
            fake_fp(0x11),
            fake_fp(0x22),
            too_long.clone(),
            "Long".to_string(),
        );
        assert!(matches!(err_cli, Err(PairingError::InvalidMessage(_))));

        let bad_start = PairStart {
            protocol_major: PROTOCOL_VERSION_MAJOR,
            device_id: too_long,
            device_name: "Long".to_string(),
            spake_msg_a: "aa".repeat(32),
        };
        let err_srv =
            ServerPairingSession::respond("123-456", fake_fp(0x11), fake_fp(0x22), &bad_start);
        assert!(matches!(err_srv, Err(PairingError::InvalidMessage(_))));
    }
}
