//! Kiểm thử E2E cho TLS 1.3 mTLS, ghim vân tay SHA-256 và ghép đôi SPAKE2 (M15-B5).

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use liva_body_link::{
    AckPlaying, BodyLinkMessage, BrainState, CertFingerprint, ClientCertPolicy, ErrorCode,
    HeartbeatPacket, IdentityRole, MicIn, SelfSignedIdentity, ServerCertPolicy,
    body_link_server_name, build_client_config, build_server_config, ring_crypto_provider,
};
use liva_body_sim::{SimClient, SimConfig, SimServer};
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::rustls;
use tokio_rustls::{TlsAcceptor, TlsConnector};

fn loopback_ephemeral() -> SocketAddr {
    SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0)
}

fn fast_sim_config() -> SimConfig {
    SimConfig {
        mic_trigger_frames: 2,
        chunk_pace: Duration::from_millis(5),
        think_delay: Duration::from_millis(15),
        ..SimConfig::default()
    }
}

fn mic_frame(ts: u64) -> BodyLinkMessage {
    BodyLinkMessage::MicIn(MicIn {
        timestamp_ms: ts,
        samples: vec![100, -100, 200, -200, 300],
    })
}

#[tokio::test]
async fn e2e_tls_spake2_pair_then_connect_and_voice_turn() {
    let srv_id = SelfSignedIdentity::generate("liva-brain-e2e", IdentityRole::Server).unwrap();
    let fp_liva = srv_id.fingerprint();
    let server = SimServer::bind_tls(loopback_ephemeral(), srv_id, fast_sim_config())
        .await
        .expect("bind_tls");

    let cup_id = SelfSignedIdentity::generate("cup-e2e-01", IdentityRole::Client).unwrap();

    // 1. Ghép đôi TOFU thủ công + 2. Ghép đôi ghim QR đều chạy thông
    let code1 = server.open_pairing_window(Duration::from_secs(120));
    let creds1 = SimClient::pair_tls(
        server.local_addr(),
        &cup_id,
        None,
        "cup-01",
        "Lyra Cup",
        &code1,
    )
    .await
    .expect("ghép đôi TOFU");
    assert_eq!(creds1.pinned_server_cert_sha256, fp_liva);

    let code2 = server.open_pairing_window(Duration::from_secs(120));
    let creds = SimClient::pair_tls(
        server.local_addr(),
        &cup_id,
        Some(fp_liva),
        "cup-01",
        "Lyra Cup",
        &code2,
    )
    .await
    .expect("ghép đôi QR pinned");
    assert!(server.is_paired("cup-01"));

    // Kết nối thường với TLS 1.3 + ghim vân tay + auth_token
    let mut client = SimClient::connect_tls_pinned(
        server.local_addr(),
        &cup_id,
        creds.pinned_server_cert_sha256,
    )
    .await
    .expect("connect_tls_pinned");
    let ack = client
        .handshake("cup-01", &creds.device_token)
        .await
        .expect("HELLO_ACK");
    assert_eq!(ack.server_id, "liva-sim");

    // Ping / Pong qua TLS
    client
        .send(&BodyLinkMessage::Ping(HeartbeatPacket {
            nonce: 99,
            timestamp_ms: 1_764_600_000,
        }))
        .await
        .unwrap();
    let mut got_pong = false;
    let mut saw_viseme_before_speaker = false;
    let mut saw_first_speaker = false;

    client.send(&mic_frame(1)).await.unwrap();
    client.send(&mic_frame(2)).await.unwrap();

    let mut last_chunk: Option<(u32, u32)> = None;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while tokio::time::Instant::now() < deadline {
        let Some(env) = client
            .try_recv_timeout(Duration::from_millis(500))
            .await
            .unwrap()
        else {
            break;
        };
        match env.message {
            BodyLinkMessage::Pong(p) if p.nonce == 99 => got_pong = true,
            BodyLinkMessage::Viseme(_) => {
                assert!(
                    !saw_first_speaker,
                    "VISEME bắt buộc phải đến trước SPEAKER_OUT chunk 0"
                );
                saw_viseme_before_speaker = true;
            }
            BodyLinkMessage::SpeakerOut(sp) => {
                saw_first_speaker = true;
                last_chunk = Some((sp.turn_epoch, sp.chunk_seq));
            }
            BodyLinkMessage::State(st) if st.state == BrainState::Idle && st.turn_epoch > 0 => {
                break;
            }
            _ => {}
        }
    }

    assert!(got_pong, "phải nhận PONG trên kênh TLS");
    assert!(saw_viseme_before_speaker && saw_first_speaker);

    if let Some((epoch, seq)) = last_chunk {
        client
            .send(&BodyLinkMessage::AckPlaying(AckPlaying {
                turn_epoch: epoch,
                played_seq_id: seq,
            }))
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(30)).await;
        assert_eq!(server.stats().last_ack_playing, Some((epoch, seq)));
    }
    server.shutdown();
}

#[tokio::test]
async fn e2e_tls_rejects_wrong_server_fingerprint() {
    let srv_id = SelfSignedIdentity::generate("liva-brain-real", IdentityRole::Server).unwrap();
    let fake_srv_id =
        SelfSignedIdentity::generate("liva-brain-mitm", IdentityRole::Server).unwrap();
    let server = SimServer::bind_tls(loopback_ephemeral(), srv_id, fast_sim_config())
        .await
        .unwrap();
    let cup_id = SelfSignedIdentity::generate("cup-e2e-02", IdentityRole::Client).unwrap();

    let err =
        SimClient::connect_tls_pinned(server.local_addr(), &cup_id, fake_srv_id.fingerprint())
            .await
            .err()
            .expect("vân tay server sai bắt buộc phải bị TLS verifier từ chối");
    assert!(
        err.contains("TLS") || err.contains("vân tay") || err.contains("certificate"),
        "thông báo lỗi TLS không mong đợi: {err}"
    );
    server.shutdown();
}

#[tokio::test]
async fn e2e_tls_rejects_client_without_certificate() {
    let srv_id = SelfSignedIdentity::generate("liva-brain-mtls", IdentityRole::Server).unwrap();
    let server = SimServer::bind_tls(loopback_ephemeral(), srv_id, fast_sim_config())
        .await
        .unwrap();

    let cup_id = SelfSignedIdentity::generate("cup-dummy", IdentityRole::Client).unwrap();
    // Dựng lại ClientConfig không client auth với Custom verifier
    let baseline =
        build_client_config(&cup_id, ServerCertPolicy::TrustOnFirstUseForPairing).unwrap();
    let verifier = Arc::new(DummyAcceptServerVerifier);
    let mut cfg = rustls::ClientConfig::builder_with_provider(ring_crypto_provider())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth();
    cfg.alpn_protocols = baseline.alpn_protocols.clone();

    let connector = TlsConnector::from(Arc::new(cfg));
    let tcp = TcpStream::connect(server.local_addr()).await.unwrap();
    let mut tls = connector
        .connect(body_link_server_name(), tcp)
        .await
        .expect("client TLS 1.3 Finished xong trước khi server kiểm Certificate của client");
    // Trong TLS 1.3, server nhận Certificate của client sau ServerFinished nên lỗi xảy ra khi đọc/ghi đầu tiên
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let _ = tls.write_all(b"ping").await;
    let mut buf = [0u8; 32];
    let read_res = tls.read(&mut buf).await;
    assert!(
        read_res.is_err() || matches!(read_res, Ok(0)),
        "server mTLS bắt buộc từ chối client không trình chứng chỉ, nhưng nhận {read_res:?}"
    );
    server.shutdown();
}

#[derive(Debug)]
struct DummyAcceptServerVerifier;

impl rustls::client::danger::ServerCertVerifier for DummyAcceptServerVerifier {
    fn verify_server_cert(
        &self,
        _end_entity: &rustls::pki_types::CertificateDer<'_>,
        _intermediates: &[rustls::pki_types::CertificateDer<'_>],
        _server_name: &rustls::pki_types::ServerName<'_>,
        _ocsp_response: &[u8],
        _now: rustls::pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &rustls::pki_types::CertificateDer<'_>,
        _dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        Err(rustls::Error::PeerIncompatible(
            rustls::PeerIncompatible::Tls12NotOfferedOrEnabled,
        ))
    }

    fn verify_tls13_signature(
        &self,
        _message: &[u8],
        _cert: &rustls::pki_types::CertificateDer<'_>,
        _dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        Ok(rustls::client::danger::HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        ring_crypto_provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}

#[tokio::test]
async fn e2e_tls_rejects_wrong_alpn() {
    let srv_id = SelfSignedIdentity::generate("liva-brain-alpn", IdentityRole::Server).unwrap();
    let fp_liva = srv_id.fingerprint();
    let server = SimServer::bind_tls(loopback_ephemeral(), srv_id, fast_sim_config())
        .await
        .unwrap();
    let cup_id = SelfSignedIdentity::generate("cup-e2e-alpn", IdentityRole::Client).unwrap();

    let mut cfg =
        (*build_client_config(&cup_id, ServerCertPolicy::Pinned(fp_liva)).unwrap()).clone();
    cfg.alpn_protocols = vec![b"http/1.1".to_vec()];
    let connector = TlsConnector::from(Arc::new(cfg));
    let tcp = TcpStream::connect(server.local_addr()).await.unwrap();
    let res = connector.connect(body_link_server_name(), tcp).await;
    assert!(
        res.is_err(),
        "ALPN sai phải bị từ chối ngay trong bắt tay TLS 1.3"
    );
    server.shutdown();
}

#[tokio::test]
async fn e2e_tls_rejects_unknown_device_and_stolen_token_wrong_cert() {
    let srv_id = SelfSignedIdentity::generate("liva-brain-auth", IdentityRole::Server).unwrap();
    let fp_liva = srv_id.fingerprint();
    let server = SimServer::bind_tls(loopback_ephemeral(), srv_id, fast_sim_config())
        .await
        .unwrap();

    let cup_id = SelfSignedIdentity::generate("cup-owner", IdentityRole::Client).unwrap();
    let attacker_id = SelfSignedIdentity::generate("cup-attacker", IdentityRole::Client).unwrap();

    // 1. Thiết bị lạ chưa ghép đôi -> ErrUnauthorized
    let mut stranger = SimClient::connect_tls_pinned(server.local_addr(), &attacker_id, fp_liva)
        .await
        .unwrap();
    let err1 = stranger
        .handshake("cup-stranger", &"a".repeat(64))
        .await
        .unwrap_err();
    assert!(err1.contains("ErrUnauthorized"), "{err1}");

    // 2. Ghép đôi hợp lệ cho cup-owner
    let code = server.open_pairing_window(Duration::from_secs(120));
    let creds = SimClient::pair_tls(
        server.local_addr(),
        &cup_id,
        Some(fp_liva),
        "cup-owner",
        "Cup Owner",
        &code,
    )
    .await
    .unwrap();

    // 3. Kẻ tấn công dùng đúng device_id & auth_token bị lộ nhưng chứng chỉ TLS khác -> VẪN từ chối!
    let mut attacker = SimClient::connect_tls_pinned(server.local_addr(), &attacker_id, fp_liva)
        .await
        .unwrap();
    let err2 = attacker
        .handshake("cup-owner", &creds.device_token)
        .await
        .unwrap_err();
    assert!(err2.contains("ErrUnauthorized"), "{err2}");
    server.shutdown();
}

#[tokio::test]
async fn e2e_spake2_wrong_code_cancels_window_immediately() {
    let srv_id = SelfSignedIdentity::generate("liva-brain-lock", IdentityRole::Server).unwrap();
    let fp_liva = srv_id.fingerprint();
    let server = SimServer::bind_tls(loopback_ephemeral(), srv_id, fast_sim_config())
        .await
        .unwrap();
    let cup_id = SelfSignedIdentity::generate("cup-e2e-lock", IdentityRole::Client).unwrap();

    let real_code = server.open_pairing_window(Duration::from_secs(120));
    let wrong_code = if real_code == "000-000" {
        "999-999"
    } else {
        "000-000"
    };

    // Lần 1 đoán sai -> ErrPairLocked ngay lập tức
    let err1 = SimClient::pair_tls(
        server.local_addr(),
        &cup_id,
        Some(fp_liva),
        "cup-lock",
        "Lock Cup",
        wrong_code,
    )
    .await
    .unwrap_err();
    assert!(err1.contains("ErrPairLocked"), "{err1}");

    // Lần 2 nhập ĐÚNG mã cũ cũng phải bị từ chối ErrPairLocked (không thể đoán tiếp!)
    let err2 = SimClient::pair_tls(
        server.local_addr(),
        &cup_id,
        Some(fp_liva),
        "cup-lock",
        "Lock Cup",
        &real_code,
    )
    .await
    .unwrap_err();
    assert!(err2.contains("ErrPairLocked"), "{err2}");
    assert!(!server.is_paired("cup-lock"));

    // Mở cửa sổ mới cấp mã mới -> ghép đôi thành công
    let fresh = server.open_pairing_window(Duration::from_secs(120));
    let creds = SimClient::pair_tls(
        server.local_addr(),
        &cup_id,
        Some(fp_liva),
        "cup-lock",
        "Lock Cup",
        &fresh,
    )
    .await
    .unwrap();
    assert_eq!(creds.device_id, "cup-lock");
    server.shutdown();
}

#[tokio::test]
async fn e2e_spake2_disabled_and_expired_window_rejected() {
    let srv_id = SelfSignedIdentity::generate("liva-brain-ttl", IdentityRole::Server).unwrap();
    let fp_liva = srv_id.fingerprint();
    let server = SimServer::bind_tls(loopback_ephemeral(), srv_id, fast_sim_config())
        .await
        .unwrap();
    let cup_id = SelfSignedIdentity::generate("cup-e2e-ttl", IdentityRole::Client).unwrap();

    // Mặc định tắt -> ErrPairDisabled
    let err_disabled = SimClient::pair_tls(
        server.local_addr(),
        &cup_id,
        Some(fp_liva),
        "cup-ttl",
        "TTL Cup",
        "111-222",
    )
    .await
    .unwrap_err();
    assert!(err_disabled.contains("ErrPairDisabled"), "{err_disabled}");

    // Mở với TTL ngắn 25 ms rồi chờ hết hạn -> ErrPairLocked
    let code = server.open_pairing_window(Duration::from_millis(25));
    tokio::time::sleep(Duration::from_millis(60)).await;
    let err_expired = SimClient::pair_tls(
        server.local_addr(),
        &cup_id,
        Some(fp_liva),
        "cup-ttl",
        "TTL Cup",
        &code,
    )
    .await
    .unwrap_err();
    assert!(err_expired.contains("ErrPairLocked"), "{err_expired}");
    server.shutdown();
}

#[tokio::test]
async fn e2e_spake2_parallel_race_only_allows_one_attempt() {
    let srv_id = SelfSignedIdentity::generate("liva-brain-race", IdentityRole::Server).unwrap();
    let fp_liva = srv_id.fingerprint();
    let server = SimServer::bind_tls(loopback_ephemeral(), srv_id, fast_sim_config())
        .await
        .unwrap();

    let cup_a = SelfSignedIdentity::generate("cup-a", IdentityRole::Client).unwrap();
    let cup_b = SelfSignedIdentity::generate("cup-b", IdentityRole::Client).unwrap();
    let code = server.open_pairing_window(Duration::from_secs(120));
    let addr = server.local_addr();

    let (res_a, res_b) = tokio::join!(
        SimClient::pair_tls(addr, &cup_a, Some(fp_liva), "cup-a", "Cup A", &code),
        SimClient::pair_tls(addr, &cup_b, Some(fp_liva), "cup-b", "Cup B", &code),
    );

    match (res_a, res_b) {
        (Ok(_), Err(err)) | (Err(err), Ok(_)) => {
            assert!(err.contains("ErrPairLocked"), "{err}");
        }
        other => panic!("đúng 1 bên thắng và 1 bên bị ErrPairLocked, nhưng nhận: {other:?}"),
    }
    server.shutdown();
}

#[tokio::test]
async fn e2e_unpair_revokes_active_session_and_blocks_reconnect() {
    let srv_id = SelfSignedIdentity::generate("liva-brain-unpair", IdentityRole::Server).unwrap();
    let fp_liva = srv_id.fingerprint();
    let server = SimServer::bind_tls(loopback_ephemeral(), srv_id, fast_sim_config())
        .await
        .unwrap();
    let cup_id = SelfSignedIdentity::generate("cup-unpair", IdentityRole::Client).unwrap();

    let code = server.open_pairing_window(Duration::from_secs(120));
    let creds = SimClient::pair_tls(
        server.local_addr(),
        &cup_id,
        Some(fp_liva),
        "cup-unpair",
        "Cup Unpair",
        &code,
    )
    .await
    .unwrap();

    let mut client = SimClient::connect_tls_pinned(server.local_addr(), &cup_id, fp_liva)
        .await
        .unwrap();
    client
        .handshake("cup-unpair", &creds.device_token)
        .await
        .unwrap();

    // Thu hồi cốc -> phiên đang chạy nhận ngay ErrUnauthorized và bị cắt
    assert!(server.unpair_device("cup-unpair"));
    assert!(!server.is_paired("cup-unpair"));

    let mut saw_unauth = false;
    for _ in 0..5 {
        match client.try_recv_timeout(Duration::from_secs(2)).await {
            Ok(Some(env)) => {
                if let BodyLinkMessage::Error(err) = env.message
                    && err.code == ErrorCode::ErrUnauthorized
                {
                    saw_unauth = true;
                    break;
                }
            }
            Ok(None) | Err(_) => break,
        }
    }
    assert!(
        saw_unauth,
        "phiên đang chạy phải nhận ERROR(ErrUnauthorized)"
    );

    // Nối lại bằng token cũ bị từ chối
    let mut reconnect = SimClient::connect_tls_pinned(server.local_addr(), &cup_id, fp_liva)
        .await
        .unwrap();
    let err = reconnect
        .handshake("cup-unpair", &creds.device_token)
        .await
        .unwrap_err();
    assert!(err.contains("ErrUnauthorized"), "{err}");
    server.shutdown();
}

async fn spawn_mitm_tls_proxy(
    proxy_server_id: SelfSignedIdentity,
    proxy_client_id: SelfSignedIdentity,
    upstream_addr: SocketAddr,
    upstream_server_fp: CertFingerprint,
) -> (SocketAddr, tokio::task::JoinHandle<()>) {
    let srv_cfg = build_server_config(
        &proxy_server_id,
        ClientCertPolicy::AnySelfSignedWithKeyProof,
    )
    .unwrap();
    let cli_cfg = build_client_config(
        &proxy_client_id,
        ServerCertPolicy::Pinned(upstream_server_fp),
    )
    .unwrap();
    let acceptor = TlsAcceptor::from(srv_cfg);
    let connector = TlsConnector::from(cli_cfg);

    let listener = TcpListener::bind(loopback_ephemeral()).await.unwrap();
    let proxy_addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        if let Ok((down_tcp, _)) = listener.accept().await
            && let Ok(mut down_tls) = acceptor.accept(down_tcp).await
            && let Ok(up_tcp) = TcpStream::connect(upstream_addr).await
            && let Ok(mut up_tls) = connector.connect(body_link_server_name(), up_tcp).await
        {
            let _ = tokio::io::copy_bidirectional(&mut down_tls, &mut up_tls).await;
        }
    });
    (proxy_addr, handle)
}

#[tokio::test]
async fn e2e_spake2_rejects_mitm_tls_terminating_proxy() {
    let srv_id = SelfSignedIdentity::generate("liva-brain-real", IdentityRole::Server).unwrap();
    let fp_liva = srv_id.fingerprint();
    let server = SimServer::bind_tls(loopback_ephemeral(), srv_id, fast_sim_config())
        .await
        .unwrap();

    let mitm_srv_id =
        SelfSignedIdentity::generate("liva-brain-mitm", IdentityRole::Server).unwrap();
    let mitm_cli_id = SelfSignedIdentity::generate("cup-mitm-proxy", IdentityRole::Client).unwrap();
    let (proxy_addr, proxy_handle) =
        spawn_mitm_tls_proxy(mitm_srv_id, mitm_cli_id, server.local_addr(), fp_liva).await;

    let cup_id = SelfSignedIdentity::generate("cup-legit", IdentityRole::Client).unwrap();
    let code = server.open_pairing_window(Duration::from_secs(120));

    // Cốc nối qua proxy MITM cắt đôi TLS (dù biết đúng mã 6 số ở chế độ TOFU) -> phải bị từ chối ErrPairLocked
    let err = SimClient::pair_tls(proxy_addr, &cup_id, None, "cup-mitm", "MITM Cup", &code)
        .await
        .unwrap_err();
    assert!(err.contains("ErrPairLocked"), "{err}");
    assert!(!server.is_paired("cup-mitm"));

    proxy_handle.abort();
    server.shutdown();
}

#[tokio::test]
async fn e2e_spake2_rejects_fp_cup_substitution_proxy() {
    let srv_id = SelfSignedIdentity::generate("liva-brain-fp-cup", IdentityRole::Server).unwrap();
    let fp_liva = srv_id.fingerprint();
    let server = SimServer::bind_tls(loopback_ephemeral(), srv_id.clone(), fast_sim_config())
        .await
        .unwrap();

    // Cô lập ràng buộc fp_cup: proxy trình ĐÚNG chứng chỉ srv_id cho cốc (fp_liva giống hệt hai đầu),
    // nhưng nối lên SimServer bằng chứng chỉ client riêng của proxy (fp_mitm_cli != fp_cup).
    let mitm_cli_id =
        SelfSignedIdentity::generate("cup-mitm-upstream", IdentityRole::Client).unwrap();
    let (proxy_addr, proxy_handle) =
        spawn_mitm_tls_proxy(srv_id, mitm_cli_id, server.local_addr(), fp_liva).await;

    let cup_id = SelfSignedIdentity::generate("cup-legit-fp", IdentityRole::Client).unwrap();
    let code = server.open_pairing_window(Duration::from_secs(120));

    let err = SimClient::pair_tls(
        proxy_addr,
        &cup_id,
        Some(fp_liva),
        "cup-mitm-fp",
        "MITM fp_cup",
        &code,
    )
    .await
    .unwrap_err();
    assert!(err.contains("ErrPairLocked"), "{err}");
    assert!(!server.is_paired("cup-mitm-fp"));

    proxy_handle.abort();
    server.shutdown();
}
