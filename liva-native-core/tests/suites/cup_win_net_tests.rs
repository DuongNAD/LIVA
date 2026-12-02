//! Kiểm thử tích hợp, đối chứng âm và kiểm thử Win32 thật cho C22 (`CUP-WIN-NET`).

use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener as StdTcpListener};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use liva_body_link::{
    FirewallGuard, IdentityRole, PlatformError, SelfSignedIdentity, SleepInhibitor,
    UnsupportedPlatform,
};
use liva_body_sim::SimClient;
use liva_native_core::crypto::EncryptionEngine;
use liva_native_core::cup::{
    CupConfig, CupServer, NetInterface, NetworkCategory, NetworkProfileProvider,
    UAC_CANCELLED_MARKER,
};

struct CountingSleepInhibitor {
    acquire_calls: AtomicUsize,
    release_calls: AtomicUsize,
    current_locks: AtomicUsize,
    peak_locks: AtomicUsize,
    history: Mutex<Vec<usize>>,
}

impl CountingSleepInhibitor {
    fn new() -> Self {
        Self {
            acquire_calls: AtomicUsize::new(0),
            release_calls: AtomicUsize::new(0),
            current_locks: AtomicUsize::new(0),
            peak_locks: AtomicUsize::new(0),
            history: Mutex::new(Vec::new()),
        }
    }

    fn current(&self) -> usize {
        self.current_locks.load(Ordering::SeqCst)
    }

    fn peak(&self) -> usize {
        self.peak_locks.load(Ordering::SeqCst)
    }

    fn acquires(&self) -> usize {
        self.acquire_calls.load(Ordering::SeqCst)
    }

    fn releases(&self) -> usize {
        self.release_calls.load(Ordering::SeqCst)
    }
}

impl SleepInhibitor for CountingSleepInhibitor {
    fn acquire_awake_lock(&self) -> Result<(), PlatformError> {
        self.acquire_calls.fetch_add(1, Ordering::SeqCst);
        let now = self.current_locks.fetch_add(1, Ordering::SeqCst) + 1;
        let _ = self.peak_locks.fetch_max(now, Ordering::SeqCst);
        self.history.lock().unwrap().push(now);
        Ok(())
    }

    fn release_awake_lock(&self) -> Result<(), PlatformError> {
        self.release_calls.fetch_add(1, Ordering::SeqCst);
        let prev = self.current_locks.fetch_sub(1, Ordering::SeqCst);
        self.history.lock().unwrap().push(prev.saturating_sub(1));
        Ok(())
    }
}

struct MockFirewallGuard {
    ensure_calls: AtomicUsize,
    ensure_result: Mutex<Result<(), PlatformError>>,
}

impl MockFirewallGuard {
    fn failing(err: PlatformError) -> Self {
        Self {
            ensure_calls: AtomicUsize::new(0),
            ensure_result: Mutex::new(Err(err)),
        }
    }

    fn calls(&self) -> usize {
        self.ensure_calls.load(Ordering::SeqCst)
    }
}

impl FirewallGuard for MockFirewallGuard {
    fn ensure_private_port_allowed(&self, _port: u16) -> Result<(), PlatformError> {
        self.ensure_calls.fetch_add(1, Ordering::SeqCst);
        self.ensure_result.lock().unwrap().clone()
    }

    fn remove_private_port_rule(&self, _port: u16) -> Result<(), PlatformError> {
        Ok(())
    }
}

struct StaticNetProvider(Vec<NetInterface>);

impl NetworkProfileProvider for StaticNetProvider {
    fn list_interfaces(&self) -> Result<Vec<NetInterface>, PlatformError> {
        Ok(self.0.clone())
    }
}

fn free_loopback_port() -> u16 {
    let sock = StdTcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
    sock.local_addr().unwrap().port()
}

fn mock_lan_interfaces() -> Vec<NetInterface> {
    vec![
        NetInterface {
            adapter_guid: "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee".to_string(),
            friendly_name: "Wi-Fi (Public)".to_string(),
            description: "Intel Wi-Fi 6E".to_string(),
            ipv4: Ipv4Addr::new(192, 168, 1, 10),
            is_up: true,
            is_tunnel_or_loopback: false,
            category: NetworkCategory::Public,
        },
        NetInterface {
            adapter_guid: "11111111-2222-3333-4444-555555555555".to_string(),
            friendly_name: "Ethernet (Private)".to_string(),
            description: "Realtek PCIe GbE".to_string(),
            ipv4: Ipv4Addr::new(192, 168, 1, 42),
            is_up: true,
            is_tunnel_or_loopback: false,
            category: NetworkCategory::Private,
        },
    ]
}

async fn wait_until(timeout: Duration, mut pred: impl FnMut() -> bool) -> bool {
    let deadline = tokio::time::Instant::now() + timeout;
    while tokio::time::Instant::now() < deadline {
        if pred() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    pred()
}

#[tokio::test]
async fn cup_server_acquires_holds_across_reconnect_and_releases_sleep_inhibitor() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut cfg = CupConfig::for_bind(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0));
    cfg.trust_store_path = dir.path().join("cup_trust.enc");
    cfg.enforce_private_lan_guard = false;

    let crypto = EncryptionEngine::new_rescue("c22-sleep-inhibitor-test-key-0123456789");
    let sleep_mock = Arc::new(CountingSleepInhibitor::new());
    let fw_mock: Arc<dyn FirewallGuard> = Arc::new(UnsupportedPlatform);
    let net_mock: Arc<dyn NetworkProfileProvider> = Arc::new(StaticNetProvider(Vec::new()));

    let server = CupServer::start_with_platform(
        cfg,
        crypto,
        fw_mock,
        Arc::clone(&sleep_mock) as Arc<dyn SleepInhibitor>,
        net_mock,
    )
    .await
    .expect("start loopback CupServer");

    let handle = server.handle();
    let addr = handle.local_addr();
    let server_fp = handle.server_fingerprint();
    assert_eq!(sleep_mock.current(), 0);

    // 1. Ghép đôi một Cốc giả lập
    let ticket = handle.pair_start(None).expect("open pairing window");
    let cup_id = SelfSignedIdentity::generate("cup-c22", IdentityRole::Client).unwrap();
    let creds = SimClient::pair_tls(
        addr,
        &cup_id,
        Some(server_fp),
        "cup-c22",
        "Lyra Cup C22",
        &ticket.code,
    )
    .await
    .expect("pair client1");

    // 2. Kết nối phiên 1 -> awake lock tăng lên 1
    let mut sess1 = SimClient::connect_tls_pinned(addr, &cup_id, server_fp)
        .await
        .expect("connect TLS session 1");
    sess1
        .handshake(&creds.device_id, &creds.device_token)
        .await
        .expect("handshake session 1");
    assert!(
        wait_until(Duration::from_secs(2), || sleep_mock.current() == 1).await,
        "awake lock phải được giữ sau khi HELLO thành công"
    );
    assert_eq!(sleep_mock.acquires(), 1);

    // 3. Kết nối lại cùng device_id (thay thế phiên 1) -> peak >= 2 rồi ổn định về 1 (không hở về 0)
    let mut sess2 = SimClient::connect_tls_pinned(addr, &cup_id, server_fp)
        .await
        .expect("connect TLS session 2");
    sess2
        .handshake(&creds.device_id, &creds.device_token)
        .await
        .expect("handshake session 2");
    assert!(
        wait_until(Duration::from_secs(2), || {
            sleep_mock.acquires() == 2 && sleep_mock.releases() == 1 && sleep_mock.current() == 1
        })
        .await,
        "kết nối thay thế cùng device_id phải đi 1 -> 2 -> 1 (acquires={}, releases={}, current={}, history={:?})",
        sleep_mock.acquires(),
        sleep_mock.releases(),
        sleep_mock.current(),
        sleep_mock.history.lock().unwrap()
    );
    assert!(
        sleep_mock.peak() >= 2,
        "refcount phải chạm 2 trước khi phiên cũ nhả khoá để không có khoảng trống ngủ máy"
    );
    drop(sess1);

    // 4. Gỡ ghép đôi (unpair) -> ngắt phiên 2 và giải phóng awake lock về 0
    let outcome = handle.unpair(Some("cup-c22")).expect("unpair cup-c22");
    assert!(outcome.disconnected_active);
    assert!(
        wait_until(Duration::from_secs(2), || sleep_mock.current() == 0).await,
        "awake lock phải về 0 sau khi unpair"
    );
    assert_eq!(sleep_mock.releases(), 2);

    drop(sess2);
    server.shutdown().await;
}

#[tokio::test]
async fn cup_server_falls_back_to_loopback_with_clear_reason_when_uac_cancelled() {
    let dir = tempfile::tempdir().expect("tempdir");
    let port = free_loopback_port();
    let requested = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 42)), port);
    let mut cfg = CupConfig::for_bind(requested);
    cfg.trust_store_path = dir.path().join("cup_trust.enc");
    cfg.enforce_private_lan_guard = true;
    cfg.fallback_loopback_on_uac_cancel = true;

    let crypto = EncryptionEngine::new_rescue("c22-uac-cancel-test-key-012345678901");
    let fw_mock = Arc::new(MockFirewallGuard::failing(PlatformError::Failed(format!(
        "người dùng bấm Cancel ở UAC ({UAC_CANCELLED_MARKER}, mã 1223)"
    ))));
    let sleep_mock: Arc<dyn SleepInhibitor> = Arc::new(UnsupportedPlatform);
    let net_mock: Arc<dyn NetworkProfileProvider> =
        Arc::new(StaticNetProvider(mock_lan_interfaces()));

    let server = CupServer::start_with_platform(
        cfg,
        crypto,
        Arc::clone(&fw_mock) as Arc<dyn FirewallGuard>,
        sleep_mock,
        net_mock,
    )
    .await
    .expect("UAC Cancel phải hạ về loopback thay vì làm sập tính năng Cốc");

    assert_eq!(fw_mock.calls(), 1);
    let handle = server.handle();
    assert_eq!(
        handle.local_addr(),
        SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port)
    );
    let status = handle.status();
    assert!(status.running);
    assert_eq!(
        status.bind_addr.as_deref(),
        Some(format!("127.0.0.1:{port}").as_str())
    );
    let reason = status
        .lan_fallback_reason
        .as_deref()
        .expect("cup:status phải báo rõ lý do hạ về loopback");
    assert!(reason.contains(UAC_CANCELLED_MARKER));

    server.shutdown().await;
}

#[tokio::test]
async fn cup_server_fails_closed_on_unspecified_public_ip_or_non_cancel_firewall_error() {
    let dir = tempfile::tempdir().expect("tempdir");
    let crypto = EncryptionEngine::new_rescue("c22-fail-closed-test-key-01234567890");
    let net_mock: Arc<dyn NetworkProfileProvider> =
        Arc::new(StaticNetProvider(mock_lan_interfaces()));

    // 1. 0.0.0.0 bị từ chối TRƯỚC khi gọi FirewallGuard (0 lần UAC)
    let fw_unspec = Arc::new(MockFirewallGuard::failing(PlatformError::Failed(
        "should not be called".to_string(),
    )));
    let mut cfg_unspec = CupConfig::for_bind("0.0.0.0:19443".parse().unwrap());
    cfg_unspec.trust_store_path = dir.path().join("t1.enc");
    cfg_unspec.enforce_private_lan_guard = true;
    let err1 = CupServer::start_with_platform(
        cfg_unspec,
        crypto.clone(),
        Arc::clone(&fw_unspec) as Arc<dyn FirewallGuard>,
        Arc::new(UnsupportedPlatform),
        Arc::clone(&net_mock),
    )
    .await
    .err()
    .expect("0.0.0.0 phải bị từ chối ở chế độ Private-only");
    assert!(err1.contains("0.0.0.0"));
    assert_eq!(fw_unspec.calls(), 0);

    // 2. IP thuộc card Public (192.168.1.10) bị từ chối TRƯỚC khi gọi FirewallGuard
    let fw_pub = Arc::new(MockFirewallGuard::failing(PlatformError::Failed(
        "should not be called".to_string(),
    )));
    let mut cfg_pub = CupConfig::for_bind("192.168.1.10:19443".parse().unwrap());
    cfg_pub.trust_store_path = dir.path().join("t2.enc");
    cfg_pub.enforce_private_lan_guard = true;
    let err2 = CupServer::start_with_platform(
        cfg_pub,
        crypto.clone(),
        Arc::clone(&fw_pub) as Arc<dyn FirewallGuard>,
        Arc::new(UnsupportedPlatform),
        Arc::clone(&net_mock),
    )
    .await
    .err()
    .expect("IP mạng Public phải bị từ chối");
    assert!(err2.contains("Public"));
    assert_eq!(fw_pub.calls(), 0);

    // 3. Lỗi tường lửa không phải UAC Cancel -> fail-closed, 0 socket LAN được mở
    let fw_err = Arc::new(MockFirewallGuard::failing(PlatformError::Failed(
        "netsh.exe thoát với mã lỗi 5".to_string(),
    )));
    let mut cfg_err = CupConfig::for_bind("192.168.1.42:19443".parse().unwrap());
    cfg_err.trust_store_path = dir.path().join("t3.enc");
    cfg_err.enforce_private_lan_guard = true;
    let err3 = CupServer::start_with_platform(
        cfg_err,
        crypto,
        Arc::clone(&fw_err) as Arc<dyn FirewallGuard>,
        Arc::new(UnsupportedPlatform),
        net_mock,
    )
    .await
    .err()
    .expect("lỗi tường lửa khác UAC Cancel phải fail-closed");
    assert!(err3.contains("tường lửa"));
    assert_eq!(fw_err.calls(), 1);
}

#[test]
fn unsupported_platform_returns_explicit_unsupported_error() {
    let p = UnsupportedPlatform;
    assert!(matches!(
        p.ensure_private_port_allowed(9443),
        Err(PlatformError::Unsupported { .. })
    ));
    assert!(matches!(
        p.remove_private_port_rule(9443),
        Err(PlatformError::Unsupported { .. })
    ));
    assert!(matches!(
        p.acquire_awake_lock(),
        Err(PlatformError::Unsupported { .. })
    ));
    assert!(matches!(
        p.release_awake_lock(),
        Err(PlatformError::Unsupported { .. })
    ));
}

#[cfg(windows)]
#[test]
fn win_sleep_inhibitor_runs_on_single_dedicated_os_thread_across_callers() {
    use liva_native_core::cup::WinSleepInhibitor;

    let inhibitor = Arc::new(WinSleepInhibitor::new().expect("spawn WinSleepInhibitor"));
    let (worker_tid, initial_locks) = inhibitor.inspect_state().expect("inspect initial");
    assert_ne!(worker_tid, 0);
    assert_eq!(initial_locks, 0);

    // Luồng A acquire 2 lần
    let inh_a = Arc::clone(&inhibitor);
    let (tid_a, locks_after_a) = std::thread::spawn(move || {
        inh_a.acquire_awake_lock().expect("acquire 1");
        inh_a.acquire_awake_lock().expect("acquire 2");
        inh_a.inspect_state().expect("inspect after A")
    })
    .join()
    .expect("join thread A");
    assert_eq!(tid_a, worker_tid);
    assert_eq!(locks_after_a, 2);

    // Luồng B khác hẳn luồng A release 2 lần -> vẫn chạy trên ĐÚNG worker_tid
    let inh_b = Arc::clone(&inhibitor);
    let (tid_b1, locks_b1, tid_b2, locks_b2) = std::thread::spawn(move || {
        inh_b.release_awake_lock().expect("release 1");
        let (t1, l1) = inh_b.inspect_state().expect("inspect mid B");
        inh_b.release_awake_lock().expect("release 2");
        let (t2, l2) = inh_b.inspect_state().expect("inspect end B");
        (t1, l1, t2, l2)
    })
    .join()
    .expect("join thread B");
    assert_eq!(tid_b1, worker_tid);
    assert_eq!(locks_b1, 1);
    assert_eq!(tid_b2, worker_tid);
    assert_eq!(locks_b2, 0);

    // Acquire lần nữa rồi Drop -> phải giải phóng và join luồng sạch sẽ, không treo
    inhibitor.acquire_awake_lock().expect("acquire before drop");
    assert_eq!(inhibitor.inspect_state().unwrap().1, 1);
    drop(inhibitor);
}

#[cfg(windows)]
#[test]
fn win_network_profile_provider_and_netsh_readonly_work_without_admin() {
    use liva_native_core::cup::win_net::SystemNetshRunner;
    use liva_native_core::cup::{
        FirewallCommandRunner, FirewallRuleSpec, WinNetworkProfileProvider,
        parse_netsh_show_rule_output,
    };

    let provider = WinNetworkProfileProvider;
    let ifaces = provider
        .list_interfaces()
        .expect("WinNetworkProfileProvider phải chạy chỉ đọc không cần admin");
    for iface in &ifaces {
        assert!(
            !iface.adapter_guid.contains('{') && !iface.adapter_guid.contains('}'),
            "adapter_guid phải đã chuẩn hoá bỏ ngoặc nhọn: {}",
            iface.adapter_guid
        );
    }

    let exe = std::env::current_exe().expect("current_exe");
    let spec = FirewallRuleSpec::new(9443, &exe).expect("valid current_exe spec");
    let out = SystemNetshRunner
        .run_show_rule(&FirewallRuleSpec::show_rule_args())
        .expect("netsh show rule chỉ đọc phải chạy không cần UAC");
    let _check = parse_netsh_show_rule_output(&out.stdout, &spec);
}

#[cfg(windows)]
#[test]
#[ignore = "cần quyền Admin UAC và máy Windows thật — chủ dự án chạy tay"]
fn manual_win_firewall_guard_roundtrip_with_uac() {
    use liva_native_core::cup::WinFirewallGuard;

    let guard = WinFirewallGuard::for_current_exe().expect("WinFirewallGuard::for_current_exe");
    guard
        .ensure_private_port_allowed(19443)
        .expect("tạo rule Private LAN");
    // Lần hai phải trả Ok ngay bằng kiểm tra chỉ đọc (0 UAC)
    guard
        .ensure_private_port_allowed(19443)
        .expect("idempotent ensure không cần UAC lần 2");
    guard
        .remove_private_port_rule(19443)
        .expect("gỡ rule Private LAN");
}
