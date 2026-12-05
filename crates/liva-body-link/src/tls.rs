//! Tầng TLS 1.3 mTLS với chứng chỉ tự ký và ghim vân tay SHA-256 (`10-body-link-spec.md §6`).
//!
//! Dùng tường minh provider `ring` của `rustls` (tránh `aws-lc-rs`/CMake trên Windows và Pi 5)
//! và chỉ cho phép `TLS 1.3` với ALPN `"liva-body-link/1"`.

use std::fmt;
use std::sync::Arc;

use rcgen::{
    CertificateParams, ExtendedKeyUsagePurpose, IsCa, KeyPair, KeyUsagePurpose,
    PKCS_ECDSA_P256_SHA256,
};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{WebPkiSupportedAlgorithms, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::{
    CertificateError, ClientConfig, DigitallySignedStruct, DistinguishedName, Error as RustlsError,
    OtherError, PeerIncompatible, ServerConfig, SignatureScheme,
};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

use crate::ALPN_PROTOCOL;

/// Vân tay SHA-256 32 byte của chứng chỉ X.509 dạng DER.
pub type CertFingerprint = [u8; 32];

/// SNI logic cố định dùng trong kết nối TLS 1.3 Body Link (không phụ thuộc IP LAN).
pub const BODY_LINK_SNI: &str = "liva.body-link.local";

/// Lỗi phát sinh khi tạo danh tính tự ký hoặc cấu hình TLS 1.3.
#[derive(Debug, thiserror::Error)]
pub enum TlsError {
    #[error("không sinh được cặp khoá / chứng chỉ tự ký: {0}")]
    KeyGen(String),
    #[error("dữ liệu DER chứng chỉ hoặc khoá riêng trống / không hợp lệ")]
    InvalidDer,
    #[error("chuỗi vân tay chứng chỉ phải gồm đúng 64 ký tự hex: {0}")]
    InvalidFingerprint(String),
    #[error("bên kia không trình chứng chỉ lá TLS trong phiên mTLS")]
    MissingPeerCertificate,
    #[error("không dựng được cấu hình rustls TLS 1.3: {0}")]
    Config(String),
}

/// Vai trò định danh chứng chỉ tự ký (chỉ dùng nội bộ Body Link, không cần CA công cộng).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdentityRole {
    Server,
    Client,
}

/// Cặp chứng chỉ lá X.509 tự ký (ECDSA P-256) kèm khoá riêng PKCS#8 DER và vân tay SHA-256.
#[derive(Clone)]
pub struct SelfSignedIdentity {
    cert_der: CertificateDer<'static>,
    key_pkcs8_der: Zeroizing<Vec<u8>>,
    fingerprint: CertFingerprint,
}

impl fmt::Debug for SelfSignedIdentity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SelfSignedIdentity")
            .field("fingerprint_hex", &self.fingerprint_hex())
            .field("cert_len", &self.cert_der.as_ref().len())
            .finish()
    }
}

impl SelfSignedIdentity {
    /// Tạo mới một cặp khoá & chứng chỉ tự ký ECDSA P-256 bằng CSPRNG.
    pub fn generate(common_name: &str, role: IdentityRole) -> Result<Self, TlsError> {
        let key_pair = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256)
            .map_err(|e| TlsError::KeyGen(e.to_string()))?;
        let mut params = CertificateParams::new(vec![common_name.to_string()])
            .map_err(|e| TlsError::KeyGen(e.to_string()))?;
        params.is_ca = IsCa::NoCa;
        params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
        params.extended_key_usages = match role {
            IdentityRole::Server => vec![ExtendedKeyUsagePurpose::ServerAuth],
            IdentityRole::Client => vec![ExtendedKeyUsagePurpose::ClientAuth],
        };
        let cert = params
            .self_signed(&key_pair)
            .map_err(|e| TlsError::KeyGen(e.to_string()))?;
        Self::from_der(cert.der().clone(), key_pair.serialize_der())
    }

    /// Khôi phục danh tính từ cặp `(cert_der, key_pkcs8_der)` đã lưu trước đó.
    pub fn from_der(
        cert_der: CertificateDer<'static>,
        key_pkcs8_der: Vec<u8>,
    ) -> Result<Self, TlsError> {
        let key_pkcs8_der = Zeroizing::new(key_pkcs8_der);
        if cert_der.as_ref().is_empty() || key_pkcs8_der.is_empty() {
            return Err(TlsError::InvalidDer);
        }
        let fingerprint = cert_fingerprint_sha256(cert_der.as_ref());
        Ok(Self {
            cert_der,
            key_pkcs8_der,
            fingerprint,
        })
    }

    pub fn cert_der(&self) -> CertificateDer<'static> {
        self.cert_der.clone()
    }

    /// Trả tham chiếu trực tiếp tới byte PKCS#8 DER đã bọc `Zeroizing` (tránh nhân bản không cần thiết).
    pub fn private_key_pkcs8_der_bytes(&self) -> &[u8] {
        &self.key_pkcs8_der
    }

    pub fn private_key_der(&self) -> PrivateKeyDer<'static> {
        PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(self.key_pkcs8_der.to_vec()))
    }

    pub fn fingerprint(&self) -> CertFingerprint {
        self.fingerprint
    }

    pub fn fingerprint_hex(&self) -> String {
        fingerprint_to_hex(&self.fingerprint)
    }
}

/// Tính vân tay SHA-256 (32 byte) của chứng chỉ lá dạng DER.
pub fn cert_fingerprint_sha256(cert_der: &[u8]) -> CertFingerprint {
    let digest = Sha256::digest(cert_der);
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

/// Định dạng vân tay 32 byte thành 64 ký tự hex chữ thường.
pub fn fingerprint_to_hex(fp: &CertFingerprint) -> String {
    hex::encode(fp)
}

/// Giải mã chuỗi hex 64 ký tự (không phân biệt hoa/thường) thành vân tay 32 byte.
pub fn parse_fingerprint_hex(s: &str) -> Result<CertFingerprint, TlsError> {
    if s.len() != 64 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(TlsError::InvalidFingerprint(s.to_string()));
    }
    let bytes = hex::decode(s).map_err(|e| TlsError::InvalidFingerprint(e.to_string()))?;
    let mut out = [0u8; 32];
    out.copy_from_slice(&bytes);
    Ok(out)
}

/// So sánh hai mảng 32 byte ở thời gian hằng (`subtle::ConstantTimeEq`).
pub fn ct_eq_32(a: &[u8; 32], b: &[u8; 32]) -> bool {
    bool::from(a.ct_eq(b))
}

/// CryptoProvider `ring` tường minh cho toàn bộ kết nối Body Link.
pub fn ring_crypto_provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

/// SNI chuẩn hoá khi client khởi tạo kết nối TLS tới máy LIVA.
pub fn body_link_server_name() -> ServerName<'static> {
    ServerName::try_from(BODY_LINK_SNI).expect("BODY_LINK_SNI hợp lệ")
}

/// Trích vân tay SHA-256 của chứng chỉ lá đầu tiên do peer trình trong TLS handshake.
pub fn extract_peer_fingerprint(
    peer_certs: Option<&[CertificateDer<'_>]>,
) -> Result<CertFingerprint, TlsError> {
    let leaf = peer_certs
        .and_then(|certs| certs.first())
        .ok_or(TlsError::MissingPeerCertificate)?;
    if leaf.as_ref().is_empty() {
        return Err(TlsError::InvalidDer);
    }
    Ok(cert_fingerprint_sha256(leaf.as_ref()))
}

/// Chính sách kiểm tra chứng chỉ máy chủ LIVA ở phía client cốc.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerCertPolicy {
    /// Phiên thường hoặc ghép đôi qua mã QR: bắt buộc khớp đúng vân tay đã ghim.
    Pinned(CertFingerprint),
    /// Ghép đôi thủ công lần đầu khi chưa quét QR: ràng buộc bằng SPAKE2 ngay sau TLS.
    TrustOnFirstUseForPairing,
}

/// Chính sách kiểm tra chứng chỉ client cốc ở phía máy chủ LIVA.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientCertPolicy {
    /// Chấp nhận chứng chỉ tự ký ở tầng TLS để cho cả luồng ghép đôi `PAIR_START` lẫn `HELLO`;
    /// tầng giao thức sẽ kiểm tra chữ ký `fp_cup` trong `KeyStore` / SPAKE2.
    AnySelfSignedWithKeyProof,
    /// Chỉ cho phép kết nối từ các `fp_cup` đã được ghim sẵn.
    PinnedOnly(Vec<CertFingerprint>),
}

#[derive(Debug)]
struct FingerprintMismatchError {
    detail: &'static str,
}

impl fmt::Display for FingerprintMismatchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.detail)
    }
}

impl std::error::Error for FingerprintMismatchError {}

#[derive(Debug)]
struct BodyLinkServerCertVerifier {
    policy: ServerCertPolicy,
    algs: WebPkiSupportedAlgorithms,
}

impl BodyLinkServerCertVerifier {
    fn new(policy: ServerCertPolicy, algs: WebPkiSupportedAlgorithms) -> Self {
        Self { policy, algs }
    }
}

impl ServerCertVerifier for BodyLinkServerCertVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, RustlsError> {
        if end_entity.as_ref().is_empty() {
            return Err(RustlsError::InvalidCertificate(
                CertificateError::BadEncoding,
            ));
        }
        let actual = cert_fingerprint_sha256(end_entity.as_ref());
        match &self.policy {
            ServerCertPolicy::Pinned(expected) => {
                if ct_eq_32(&actual, expected) {
                    Ok(ServerCertVerified::assertion())
                } else {
                    Err(RustlsError::InvalidCertificate(CertificateError::Other(
                        OtherError(Arc::new(FingerprintMismatchError {
                            detail: "vân tay chứng chỉ máy chủ LIVA không khớp giá trị đã ghim",
                        })),
                    )))
                }
            }
            ServerCertPolicy::TrustOnFirstUseForPairing => Ok(ServerCertVerified::assertion()),
        }
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, RustlsError> {
        Err(RustlsError::PeerIncompatible(
            PeerIncompatible::Tls12NotOfferedOrEnabled,
        ))
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, RustlsError> {
        verify_tls13_signature(message, cert, dss, &self.algs)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algs.supported_schemes()
    }
}

#[derive(Debug)]
struct BodyLinkClientCertVerifier {
    policy: ClientCertPolicy,
    algs: WebPkiSupportedAlgorithms,
}

impl BodyLinkClientCertVerifier {
    fn new(policy: ClientCertPolicy, algs: WebPkiSupportedAlgorithms) -> Self {
        Self { policy, algs }
    }
}

impl ClientCertVerifier for BodyLinkClientCertVerifier {
    fn offer_client_auth(&self) -> bool {
        true
    }

    fn client_auth_mandatory(&self) -> bool {
        true
    }

    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }

    fn verify_client_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _now: UnixTime,
    ) -> Result<ClientCertVerified, RustlsError> {
        if end_entity.as_ref().is_empty() {
            return Err(RustlsError::InvalidCertificate(
                CertificateError::BadEncoding,
            ));
        }
        let actual = cert_fingerprint_sha256(end_entity.as_ref());
        match &self.policy {
            ClientCertPolicy::AnySelfSignedWithKeyProof => Ok(ClientCertVerified::assertion()),
            ClientCertPolicy::PinnedOnly(allowed) => {
                if allowed.iter().any(|fp| ct_eq_32(&actual, fp)) {
                    Ok(ClientCertVerified::assertion())
                } else {
                    Err(RustlsError::InvalidCertificate(CertificateError::Other(
                        OtherError(Arc::new(FingerprintMismatchError {
                            detail: "vân tay chứng chỉ client không nằm trong danh sách được phép",
                        })),
                    )))
                }
            }
        }
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, RustlsError> {
        Err(RustlsError::PeerIncompatible(
            PeerIncompatible::Tls12NotOfferedOrEnabled,
        ))
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, RustlsError> {
        verify_tls13_signature(message, cert, dss, &self.algs)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algs.supported_schemes()
    }
}

/// Dựng `rustls::ServerConfig` chỉ bật TLS 1.3, bắt buộc mTLS và ALPN `"liva-body-link/1"`.
pub fn build_server_config(
    identity: &SelfSignedIdentity,
    client_policy: ClientCertPolicy,
) -> Result<Arc<ServerConfig>, TlsError> {
    let provider = ring_crypto_provider();
    let algs = provider.signature_verification_algorithms;
    let verifier = Arc::new(BodyLinkClientCertVerifier::new(client_policy, algs));
    let mut config = ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|e| TlsError::Config(e.to_string()))?
        .with_client_cert_verifier(verifier)
        .with_single_cert(vec![identity.cert_der()], identity.private_key_der())
        .map_err(|e| TlsError::Config(e.to_string()))?;
    config.alpn_protocols = vec![ALPN_PROTOCOL.to_vec()];
    Ok(Arc::new(config))
}

/// Dựng `rustls::ClientConfig` chỉ bật TLS 1.3, trình chứng chỉ client tự ký và kiểm pin máy chủ.
pub fn build_client_config(
    identity: &SelfSignedIdentity,
    server_policy: ServerCertPolicy,
) -> Result<Arc<ClientConfig>, TlsError> {
    let provider = ring_crypto_provider();
    let algs = provider.signature_verification_algorithms;
    let verifier = Arc::new(BodyLinkServerCertVerifier::new(server_policy, algs));
    let mut config = ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|e| TlsError::Config(e.to_string()))?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_client_auth_cert(vec![identity.cert_der()], identity.private_key_der())
        .map_err(|e| TlsError::Config(e.to_string()))?;
    config.alpn_protocols = vec![ALPN_PROTOCOL.to_vec()];
    Ok(Arc::new(config))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sinh_danh_tinh_va_kiem_van_tay_hex() {
        let server = SelfSignedIdentity::generate("liva-brain-test", IdentityRole::Server)
            .expect("sinh chứng chỉ server");
        let client = SelfSignedIdentity::generate("liva-cup-test", IdentityRole::Client)
            .expect("sinh chứng chỉ client");
        assert_ne!(server.fingerprint(), client.fingerprint());

        let hex_fp = server.fingerprint_hex();
        assert_eq!(hex_fp.len(), 64);
        assert_eq!(
            parse_fingerprint_hex(&hex_fp).unwrap(),
            server.fingerprint()
        );
        assert_eq!(
            parse_fingerprint_hex(&hex_fp.to_uppercase()).unwrap(),
            server.fingerprint()
        );
        assert!(parse_fingerprint_hex("abc").is_err());
        assert!(parse_fingerprint_hex(&"z".repeat(64)).is_err());

        let restored = SelfSignedIdentity::from_der(
            server.cert_der(),
            match server.private_key_der() {
                PrivateKeyDer::Pkcs8(k) => k.secret_pkcs8_der().to_vec(),
                _ => unreachable!("luôn là PKCS#8"),
            },
        )
        .expect("khôi phục DER hợp lệ");
        assert_eq!(restored.fingerprint(), server.fingerprint());

        assert!(extract_peer_fingerprint(None).is_err());
        let peer_certs = [client.cert_der()];
        assert_eq!(
            extract_peer_fingerprint(Some(&peer_certs)).unwrap(),
            client.fingerprint()
        );
    }

    #[test]
    fn dung_server_va_client_config_tls13() {
        let server = SelfSignedIdentity::generate("liva-brain-test", IdentityRole::Server).unwrap();
        let client = SelfSignedIdentity::generate("liva-cup-test", IdentityRole::Client).unwrap();

        let srv_cfg =
            build_server_config(&server, ClientCertPolicy::AnySelfSignedWithKeyProof).unwrap();
        assert_eq!(srv_cfg.alpn_protocols, vec![ALPN_PROTOCOL]);

        let cli_cfg =
            build_client_config(&client, ServerCertPolicy::Pinned(server.fingerprint())).unwrap();
        assert_eq!(cli_cfg.alpn_protocols, vec![ALPN_PROTOCOL]);
    }
}
