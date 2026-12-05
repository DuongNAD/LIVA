//! Nút tắt mic phần mềm qua GPIO trên đế Cốc Lyra (M34 `CUP-MUTE-BUTTON`).
//!
//! Bối cảnh phần cứng:
//! - Nút nhấn PBS-11B nối **chân 11 (GPIO17)** và **chân 9 (GND)** trên Raspberry Pi 5, bật pull-up trong;
//!   bấm nút sẽ kéo chân về GND (cạnh xuống `Falling` -> [`ButtonEdge::Pressed`]).
//! - Cầu nối thực thi chặn cứng khung `MIC_IN` (`0x01`) trước khi chuyển lên LIVA qua TLS 1.3;
//!   không chỉ trông chờ phía giao diện `cup.html`.
//! - Trên Linux dùng crate thuần Rust `gpiocdev` (`/dev/gpiochip*`, không cần `libgpiod` C).
//!   Trên macOS và Windows mã GPIO không được biên dịch (`#[cfg(target_os = "linux")]`).

use std::path::Path;
#[cfg(target_os = "linux")]
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc as std_mpsc;
use std::time::{Duration, Instant};

use liva_body_link::FrameType;
use tokio::sync::{broadcast, mpsc, watch};
use tracing::{info, warn};

use crate::protocol::BridgeControlEvent;
use crate::store::BridgeStore;
use crate::upstream::DownstreamPacket;
use crate::wled::{WledClient, build_mic_muted_wled_payload};

/// Ngưỡng chống dội mặc định cho nút nhấn PBS-11B (ms, nằm trong khoảng 30–50 ms theo M34).
pub const DEFAULT_MUTE_DEBOUNCE_MS: u64 = 40;

/// Thời khoảng chống dội mặc định cho nút tắt mic.
pub const DEFAULT_MUTE_DEBOUNCE: Duration = Duration::from_millis(DEFAULT_MUTE_DEBOUNCE_MS);

/// Chu kỳ chờ tối đa mỗi lần thăm dò cạnh GPIO để thoát nhanh khi tắt cầu nối.
const GPIO_POLL_INTERVAL: Duration = Duration::from_millis(50);

/// Khoảng nghỉ khi đọc GPIO lỗi liên tiếp để tránh ăn CPU.
const GPIO_ERROR_BACKOFF: Duration = Duration::from_millis(100);

/// Chu kỳ tối thiểu giữa hai dòng log cảnh báo lỗi GPIO.
const GPIO_ERROR_LOG_INTERVAL: Duration = Duration::from_secs(5);

/// Chính sách chặn duy nhất cho chiều `web -> liva`: khi `mic_muted == true`,
/// **chặn toàn bộ khung `FrameType::MicIn` (`0x01`)**, vẫn giữ nguyên `AckPlaying` và `Presence`.
pub fn should_block_relay_frame(frame_type: FrameType, mic_muted: bool) -> bool {
    mic_muted && matches!(frame_type, FrameType::MicIn)
}

/// Cạnh sự kiện vật lý từ nút tắt mic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonEdge {
    /// Nút được bấm (chân kéo về GND với pull-up trong).
    Pressed,
    /// Nút được nhả (chân trở lại mức cao qua pull-up trong).
    Released,
}

/// Một sự kiện cạnh đọc từ nguồn GPIO (hoặc nút giả trong test).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ButtonEvent {
    pub edge: ButtonEdge,
    pub at: Instant,
}

/// Kết quả một lần thăm dò nguồn nút tắt mic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonPoll {
    Event(ButtonEvent),
    Timeout,
    Closed,
}

/// Trait trừu tượng hoá nguồn nút tắt mic để thay bằng bản giả trong kiểm thử trên mọi hệ điều hành.
pub trait MuteButtonReader: Send + 'static {
    /// Chờ tối đa `timeout` để nhận cạnh tiếp theo; trả `Err` khi đọc phần cứng lỗi.
    fn next_event(&mut self, timeout: Duration) -> Result<ButtonPoll, String>;
}

/// Ảnh chụp bất biến trạng thái tắt mic kèm số thứ tự đơn điệu (`seq >= 1`, M38).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MuteSnapshot {
    pub muted: bool,
    pub seq: u64,
}

/// Trạng thái tắt mic dùng chung giữa vòng nút GPIO, WS cục bộ, TLS upstream và MCP server.
#[derive(Debug)]
pub struct MicMuteState {
    muted: AtomicBool,
    snapshot: Mutex<MuteSnapshot>,
    watch_tx: watch::Sender<MuteSnapshot>,
}

impl MicMuteState {
    pub fn new(initial_muted: bool) -> Self {
        let initial = MuteSnapshot {
            muted: initial_muted,
            seq: 1,
        };
        let (watch_tx, _) = watch::channel(initial);
        Self {
            muted: AtomicBool::new(initial_muted),
            snapshot: Mutex::new(initial),
            watch_tx,
        }
    }

    pub fn is_muted(&self) -> bool {
        self.muted.load(Ordering::SeqCst)
    }

    /// Lấy ảnh chụp đồng nhất `(muted, seq)` hiện tại để gửi khung `0x22 MIC_STATUS`.
    pub fn snapshot(&self) -> MuteSnapshot {
        *self
            .snapshot
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Đăng ký nhận thông báo mỗi khi trạng thái tắt mic đổi kèm số thứ tự `seq` tăng đơn điệu.
    pub fn subscribe(&self) -> watch::Receiver<MuteSnapshot> {
        self.watch_tx.subscribe()
    }

    pub fn set_muted(&self, muted: bool) {
        let mut guard = self
            .snapshot
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let next = MuteSnapshot {
            muted,
            seq: guard.seq.saturating_add(1).max(1),
        };
        *guard = next;
        self.muted.store(muted, Ordering::SeqCst);
        let _ = self.watch_tx.send(next);
    }
}

/// Bộ chống dội phần mềm thuần hàm cho nút tắt mic.
///
/// Chỉ cạnh [`ButtonEdge::Pressed`] cách lần bấm hợp lệ trước đó tối thiểu `debounce` mới kích hoạt
/// chuyển trạng thái. Hai lần đổi trạng thái xảy ra trong khoảng ngắn hơn `debounce` (ví dụ `10 ms`)
/// chỉ được tính là một lần bấm.
#[derive(Debug, Clone)]
pub struct MuteDebouncer {
    debounce: Duration,
    last_accepted_press: Option<Instant>,
}

impl MuteDebouncer {
    pub fn new(debounce: Duration) -> Self {
        Self {
            debounce,
            last_accepted_press: None,
        }
    }

    pub fn debounce(&self) -> Duration {
        self.debounce
    }

    /// Trả `true` nếu sự kiện tạo thành một lần bấm hợp lệ (cần đảo trạng thái tắt mic).
    pub fn process(&mut self, event: ButtonEvent) -> bool {
        if event.edge != ButtonEdge::Pressed {
            return false;
        }
        if let Some(prev) = self.last_accepted_press
            && event.at.saturating_duration_since(prev) < self.debounce
        {
            return false;
        }
        self.last_accepted_press = Some(event.at);
        true
    }
}

/// Handle điều khiển nút giả trong unit/integration test.
#[derive(Clone)]
pub struct MockMuteButtonHandle {
    tx: std_mpsc::Sender<Result<ButtonEvent, String>>,
}

impl MockMuteButtonHandle {
    /// Tạo cặp `(reader, handle)` dùng cho test nút tắt mic.
    pub fn channel() -> (MockMuteButtonReader, Self) {
        let (tx, rx) = std_mpsc::channel();
        (MockMuteButtonReader { rx }, Self { tx })
    }

    /// Gửi một lần bấm tại thời điểm hiện tại.
    pub fn press(&self) {
        self.press_at(Instant::now());
    }

    /// Gửi một lần bấm tại mốc thời gian chỉ định (để kiểm thử chống dội tất định).
    pub fn press_at(&self, at: Instant) {
        let _ = self.tx.send(Ok(ButtonEvent {
            edge: ButtonEdge::Pressed,
            at,
        }));
    }

    /// Gửi một lần nhả nút tại mốc thời gian chỉ định.
    pub fn release_at(&self, at: Instant) {
        let _ = self.tx.send(Ok(ButtonEvent {
            edge: ButtonEdge::Released,
            at,
        }));
    }

    /// Tiêm lỗi đọc GPIO để kiểm chứng cầu nối giữ nguyên trạng thái và không tự bật mic.
    pub fn inject_error(&self, message: impl Into<String>) {
        let _ = self.tx.send(Err(message.into()));
    }
}

/// Nguồn nút giả đọc từ kênh đồng bộ `std::sync::mpsc`.
pub struct MockMuteButtonReader {
    rx: std_mpsc::Receiver<Result<ButtonEvent, String>>,
}

impl MuteButtonReader for MockMuteButtonReader {
    fn next_event(&mut self, timeout: Duration) -> Result<ButtonPoll, String> {
        match self.rx.recv_timeout(timeout) {
            Ok(Ok(ev)) => Ok(ButtonPoll::Event(ev)),
            Ok(Err(err)) => Err(err),
            Err(std_mpsc::RecvTimeoutError::Timeout) => Ok(ButtonPoll::Timeout),
            Err(std_mpsc::RecvTimeoutError::Disconnected) => Ok(ButtonPoll::Closed),
        }
    }
}

/// Đầu đọc giả không làm gì trên nền tảng ngoài Linux (macOS / Windows) để tránh chạm phần cứng GPIO.
#[cfg(not(target_os = "linux"))]
pub struct NoopPlatformButtonReader;

#[cfg(not(target_os = "linux"))]
impl MuteButtonReader for NoopPlatformButtonReader {
    fn next_event(&mut self, timeout: Duration) -> Result<ButtonPoll, String> {
        std::thread::sleep(timeout.min(GPIO_POLL_INTERVAL));
        Ok(ButtonPoll::Timeout)
    }
}

/// Đầu đọc nút vật lý qua Linux GPIO character device (`gpiocdev`, `/dev/gpiochip*`).
#[cfg(target_os = "linux")]
pub struct LinuxGpioButtonReader {
    request: gpiocdev::Request,
}

#[cfg(target_os = "linux")]
impl LinuxGpioButtonReader {
    /// Mở chân GPIO `line` ở chế độ input + pull-up trong + bắt cạnh xuống (`FallingEdge`).
    ///
    /// Nếu `explicit_chip` là `None`, tự dò chip 40 chân trên Raspberry Pi 5 (`GPIO<line>` hoặc
    /// nhãn `pinctrl-rp1` / `pinctrl-bcm*`) trước khi rơi về `/dev/gpiochip0`.
    pub fn open(
        line: u32,
        explicit_chip: Option<&Path>,
        debounce: Duration,
    ) -> Result<Self, String> {
        let chip_path = resolve_linux_gpio_chip_path(line, explicit_chip);

        let build_base = || {
            let mut b = gpiocdev::Request::builder();
            b.on_chip(&chip_path)
                .with_consumer("liva-cup-bridge-mute")
                .with_line(line)
                .as_input()
                .with_bias(gpiocdev::line::Bias::PullUp)
                .with_edge_detection(gpiocdev::line::EdgeDetection::FallingEdge);
            b
        };

        // Ưu tiên chống dội thêm ở nhân Linux (uAPI v2); nếu chip/nhân không hỗ trợ thì vẫn chạy
        // bình thường nhờ bộ chống dội phần mềm `MuteDebouncer`.
        let mut with_hw_debounce = build_base();
        if !debounce.is_zero() {
            with_hw_debounce.with_debounce_period(debounce);
        }
        let request = match with_hw_debounce.request() {
            Ok(req) => req,
            Err(first_err) => {
                warn!(
                    chip = %chip_path.display(),
                    line,
                    error = %first_err,
                    "chip GPIO không nhận debounce phần cứng; chuyển sang chống dội phần mềm"
                );
                build_base().request().map_err(|err| {
                    format!(
                        "không mở được GPIO line {line} trên '{}': {err}",
                        chip_path.display()
                    )
                })?
            }
        };

        info!(
            chip = %chip_path.display(),
            line,
            debounce_ms = debounce.as_millis() as u64,
            "đã mở chân GPIO cho nút tắt mic trên Linux"
        );
        Ok(Self { request })
    }
}

#[cfg(target_os = "linux")]
fn resolve_linux_gpio_chip_path(line: u32, explicit_chip: Option<&Path>) -> PathBuf {
    if let Some(path) = explicit_chip {
        return path.to_path_buf();
    }
    let gpio_name = format!("GPIO{line}");
    if let Some(found) = gpiocdev::find_named_line(&gpio_name) {
        return found.chip;
    }
    if let Ok(chips) = gpiocdev::chip::chips() {
        for chip_path in chips {
            if let Ok(chip) = gpiocdev::Chip::from_path(&chip_path)
                && let Ok(info) = chip.info()
            {
                let label = info.label.to_ascii_lowercase();
                if label.contains("pinctrl-rp1") || label.contains("pinctrl-bcm") {
                    return chip_path;
                }
            }
        }
    }
    PathBuf::from("/dev/gpiochip0")
}

#[cfg(target_os = "linux")]
impl MuteButtonReader for LinuxGpioButtonReader {
    fn next_event(&mut self, timeout: Duration) -> Result<ButtonPoll, String> {
        let ready = self
            .request
            .wait_edge_event(timeout)
            .map_err(|e| format!("lỗi wait_edge_event GPIO: {e}"))?;
        if !ready {
            return Ok(ButtonPoll::Timeout);
        }
        let ev = self
            .request
            .read_edge_event()
            .map_err(|e| format!("lỗi read_edge_event GPIO: {e}"))?;
        let edge = match ev.kind {
            gpiocdev::line::EdgeKind::Falling => ButtonEdge::Pressed,
            gpiocdev::line::EdgeKind::Rising => ButtonEdge::Released,
        };
        Ok(ButtonPoll::Event(ButtonEvent {
            edge,
            at: Instant::now(),
        }))
    }
}

/// Mở nguồn nút GPIO mặc định theo nền tảng khi cờ `--mute-button-gpio` được bật.
///
/// Trên Linux mở character device thật; nếu mở lỗi (thiếu quyền nhóm `gpio` hoặc chưa gắn chip),
/// trả lỗi để ghi log/xử lý rõ ràng thay vì tự bật mic.
/// Trên macOS và Windows trả bản giả `NoopPlatformButtonReader` kèm cảnh báo.
pub fn open_platform_mute_button(
    gpio_line: Option<u32>,
    chip_path: Option<&Path>,
    debounce: Duration,
) -> Result<Option<Box<dyn MuteButtonReader>>, String> {
    let Some(line) = gpio_line else {
        return Ok(None);
    };
    #[cfg(target_os = "linux")]
    {
        let reader = LinuxGpioButtonReader::open(line, chip_path, debounce)?;
        Ok(Some(Box::new(reader)))
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (chip_path, debounce);
        warn!(
            line,
            "cờ --mute-button-gpio chỉ đọc phần cứng GPIO trên Linux; dùng bản giả rỗng trên nền tảng này"
        );
        Ok(Some(Box::new(NoopPlatformButtonReader)))
    }
}

/// Chạy vòng sự kiện nút tắt mic: đọc từ [`MuteButtonReader`], chống dội, lưu đĩa `0600`,
/// cập nhật `status_tx` / WebSocket `cup.html` và đồng bộ trạng thái LED WLED.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn run_mute_controller(
    reader: Option<Box<dyn MuteButtonReader>>,
    debounce: Duration,
    store: BridgeStore,
    mic_mute: Arc<MicMuteState>,
    wled: Option<WledClient>,
    status_tx: watch::Sender<BridgeControlEvent>,
    downstream_tx: broadcast::Sender<DownstreamPacket>,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    // Nếu trạng thái đã lưu từ trước khi khởi động lại là đang tắt mic, đồng bộ đèn LED ngay khi bật.
    if mic_mute.is_muted()
        && let Some(ref client) = wled
    {
        let payload = build_mic_muted_wled_payload(true, client.max_brightness());
        if let Err(err) = client.post_state(&payload).await {
            warn!(error = %err, "không đồng bộ được LED WLED trạng thái mic tắt lúc khởi động");
        }
    }

    let Some(mut button_reader) = reader else {
        return;
    };

    let (ev_tx, mut ev_rx) = mpsc::channel::<Result<ButtonEvent, String>>(32);
    let stop_flag = Arc::new(AtomicBool::new(false));
    let reader_stop = Arc::clone(&stop_flag);

    let reader_handle = tokio::task::spawn_blocking(move || {
        while !reader_stop.load(Ordering::Relaxed) {
            match button_reader.next_event(GPIO_POLL_INTERVAL) {
                Ok(ButtonPoll::Event(ev)) => {
                    if ev_tx.blocking_send(Ok(ev)).is_err() {
                        break;
                    }
                }
                Ok(ButtonPoll::Timeout) => {}
                Ok(ButtonPoll::Closed) => break,
                Err(err) => {
                    if ev_tx.blocking_send(Err(err)).is_err() {
                        break;
                    }
                    std::thread::sleep(GPIO_ERROR_BACKOFF);
                }
            }
        }
    });

    let mut debouncer = MuteDebouncer::new(debounce);
    let mut last_err_log: Option<Instant> = None;

    loop {
        tokio::select! {
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    break;
                }
            }
            maybe_item = ev_rx.recv() => {
                let Some(item) = maybe_item else {
                    break;
                };
                match item {
                    Ok(ev) => {
                        if !debouncer.process(ev) {
                            continue;
                        }
                        let next_muted = !mic_mute.is_muted();
                        mic_mute.set_muted(next_muted);
                        if let Err(err) = store.save_mic_muted(next_muted) {
                            warn!(
                                mic_muted = next_muted,
                                error = %err,
                                "không lưu được mic_mute_state.json xuống đĩa (vẫn giữ trạng thái trong RAM)"
                            );
                        }
                        info!(mic_muted = next_muted, "nút vật lý đã đổi trạng thái tắt mic");

                        let mut updated_ev: Option<BridgeControlEvent> = None;
                        status_tx.send_modify(|current| {
                            if let BridgeControlEvent::Status { mic_muted, .. } = current {
                                *mic_muted = next_muted;
                            }
                            updated_ev = Some(current.clone());
                        });
                        if let Some(ev) = updated_ev {
                            let _ = downstream_tx.send(DownstreamPacket::Control(ev));
                        }

                        if let Some(ref client) = wled {
                            let payload = build_mic_muted_wled_payload(
                                next_muted,
                                client.max_brightness(),
                            );
                            if let Err(err) = client.post_state(&payload).await {
                                warn!(
                                    mic_muted = next_muted,
                                    error = %err,
                                    "không cập nhật được LED WLED sau khi đổi trạng thái mic"
                                );
                            }
                        }
                    }
                    Err(err) => {
                        // Đọc GPIO lỗi: giữ nguyên trạng thái tắt mic hiện hành, tuyệt đối không tự bật mic.
                        let now = Instant::now();
                        let should_log = last_err_log
                            .is_none_or(|prev| now.saturating_duration_since(prev) >= GPIO_ERROR_LOG_INTERVAL);
                        if should_log {
                            last_err_log = Some(now);
                            warn!(
                                mic_muted = mic_mute.is_muted(),
                                error = %err,
                                "lỗi đọc nút GPIO tắt mic; giữ nguyên trạng thái mic hiện hành"
                            );
                        }
                    }
                }
            }
        }
    }

    stop_flag.store(true, Ordering::Relaxed);
    let _ = reader_handle.await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debounce_counts_two_changes_within_10ms_as_one() {
        let mut debouncer = MuteDebouncer::new(DEFAULT_MUTE_DEBOUNCE);
        assert!(
            (30..=50).contains(&DEFAULT_MUTE_DEBOUNCE_MS),
            "hằng chống dội phải nằm trong khoảng 30..=50 ms"
        );
        let t0 = Instant::now();

        assert!(debouncer.process(ButtonEvent {
            edge: ButtonEdge::Pressed,
            at: t0,
        }));
        // Nhả và bấm lại trong 10 ms (< 40 ms): bị lọc dội
        assert!(!debouncer.process(ButtonEvent {
            edge: ButtonEdge::Released,
            at: t0 + Duration::from_millis(5),
        }));
        assert!(!debouncer.process(ButtonEvent {
            edge: ButtonEdge::Pressed,
            at: t0 + Duration::from_millis(10),
        }));
        // Sau khi qua ngưỡng chống dội (>= 40 ms): tính là lần bấm thứ 2
        assert!(debouncer.process(ButtonEvent {
            edge: ButtonEdge::Pressed,
            at: t0 + DEFAULT_MUTE_DEBOUNCE,
        }));
    }

    #[test]
    fn relay_block_policy_only_blocks_mic_in_when_muted() {
        assert!(should_block_relay_frame(FrameType::MicIn, true));
        assert!(!should_block_relay_frame(FrameType::MicIn, false));
        assert!(!should_block_relay_frame(FrameType::AckPlaying, true));
        assert!(!should_block_relay_frame(FrameType::Presence, true));
    }
}
